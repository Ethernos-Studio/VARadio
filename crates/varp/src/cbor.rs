//! CBOR helpers.
//!
//! Every VARP payload is a CBOR **map with integer keys**, exactly as declared
//! in `proto/varp.cddl`. Using integer keys keeps the wire compact and lets a
//! kernel-seized packet be diagnosed against a static table.
//!
//! These two types exist so that message codecs read like a schema:

//! ```ignore
//! let mut w = MapWriter::new();
//! w.put_u32(1, self.proto_major);
//! w.put_text(3, &self.client_name);
//! w.build()
//! ```

use ciborium::Value;

use crate::{Result, VarpError};

/// Serialise a CBOR value to bytes (deterministic, definite-length).
pub fn to_vec(value: &Value) -> Result<Vec<u8>> {
    let mut buf = Vec::with_capacity(64);
    ciborium::ser::into_writer(value, &mut buf).map_err(|e| VarpError::Cbor(e.to_string()))?;
    Ok(buf)
}

/// Parse a complete CBOR item; trailing bytes are a protocol violation.
pub fn from_slice(bytes: &[u8]) -> Result<Value> {
    let mut cursor = std::io::Cursor::new(bytes);

    let value: Value =
        ciborium::de::from_reader(&mut cursor).map_err(|e| VarpError::Cbor(e.to_string()))?;

    let consumed = cursor.position() as usize;
    if consumed != bytes.len() {
        return Err(VarpError::Cbor(format!(
            "trailing bytes after cbor item: consumed {consumed} of {}",
            bytes.len()
        )));
    }
    Ok(value)
}

/// Builder for the integer-keyed CBOR maps used by every message payload.
#[derive(Debug, Default, Clone)]
pub struct MapWriter {
    entries: Vec<(i64, Value)>,
}

impl MapWriter {
    /// Start an empty map.
    pub fn new() -> Self {
        Self::default()
    }

    /// Reserve capacity for `n` fields.
    pub fn with_capacity(n: usize) -> Self {
        Self {
            entries: Vec::with_capacity(n),
        }
    }

    /// Unsigned integer field.
    pub fn put_u64(&mut self, key: i64, value: u64) {
        self.entries.push((key, Value::Integer(value.into())));
    }

    /// Signed integer field.
    pub fn put_i64(&mut self, key: i64, value: i64) {
        self.entries.push((key, Value::Integer(value.into())));
    }

    /// `u32` field, widened on the wire (CBOR has no width).
    pub fn put_u32(&mut self, key: i64, value: u32) {
        self.put_u64(key, u64::from(value));
    }

    /// Boolean field.
    pub fn put_bool(&mut self, key: i64, value: bool) {
        self.entries.push((key, Value::Bool(value)));
    }

    /// UTF-8 text field.
    pub fn put_text(&mut self, key: i64, value: &str) {
        self.entries.push((key, Value::Text(value.to_owned())));
    }

    /// Array-of-text field.
    pub fn put_text_array(&mut self, key: i64, values: &[String]) {
        let arr = values.iter().map(|s| Value::Text(s.clone())).collect();
        self.entries.push((key, Value::Array(arr)));
    }

    /// Byte-string field (audio payloads).
    pub fn put_bytes(&mut self, key: i64, value: &[u8]) {
        self.entries.push((key, Value::Bytes(value.to_vec())));
    }

    /// Array-of-signed-integer field (notch frequencies, for example).
    pub fn put_i64_array(&mut self, key: i64, values: &[i64]) {
        let arr = values.iter().map(|v| Value::Integer((*v).into())).collect();
        self.entries.push((key, Value::Array(arr)));
    }

    /// A pre-built nested value (used for `WELCOME.limits`).
    pub fn put_value(&mut self, key: i64, value: Value) {
        self.entries.push((key, value));
    }

    /// A field that is omitted entirely when `None` — the CDDL `?` marker.
    pub fn put_optional_text(&mut self, key: i64, value: Option<&str>) {
        if let Some(v) = value {
            self.put_text(key, v);
        }
    }

    /// Number of fields written.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether nothing has been written.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Finish as a CBOR map value.
    pub fn build(self) -> Value {
        let entries = self
            .entries
            .into_iter()
            .map(|(k, v)| (Value::Integer(k.into()), v))
            .collect();
        Value::Map(entries)
    }
}

/// Reader for the integer-keyed CBOR maps used by every message payload.
#[derive(Debug, Clone)]
pub struct MapReader {
    entries: Vec<(Value, Value)>,
}

impl MapReader {
    /// Wrap a CBOR value, requiring it to be a map.
    pub fn new(value: Value) -> Result<Self> {
        match value {
            Value::Map(entries) => Ok(Self { entries }),
            _ => Err(VarpError::NotAMap),
        }
    }

    /// Number of fields present.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the map has no fields.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Keys present, for "did the peer send something we do not know?" checks.
    pub fn keys(&self) -> Vec<i64> {
        self.entries
            .iter()
            .filter_map(|(k, _)| key_as_i64(k))
            .collect()
    }

    fn lookup(&self, key: i64) -> Option<&Value> {
        self.entries
            .iter()
            .find(|(k, _)| key_as_i64(k) == Some(key))
            .map(|(_, v)| v)
    }

    /// Optional unsigned integer.
    pub fn opt_u64(&self, key: i64, field: &'static str) -> Result<Option<u64>> {
        match self.lookup(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => as_u64(v)
                .map(Some)
                .ok_or(VarpError::WrongType { field, key }),
        }
    }

    /// Optional `u32`, range-checked.
    pub fn opt_u32(&self, key: i64, field: &'static str) -> Result<Option<u32>> {
        match self.opt_u64(key, field)? {
            None => Ok(None),
            Some(n) => u32::try_from(n)
                .map(Some)
                .map_err(|_| VarpError::OutOfRange {
                    field,
                    value: n as i64,
                }),
        }
    }

    /// Optional `u8`, range-checked.
    pub fn opt_u8(&self, key: i64, field: &'static str) -> Result<Option<u8>> {
        match self.opt_u64(key, field)? {
            None => Ok(None),
            Some(n) => u8::try_from(n)
                .map(Some)
                .map_err(|_| VarpError::OutOfRange {
                    field,
                    value: n as i64,
                }),
        }
    }

    /// Optional signed integer.
    pub fn opt_i64(&self, key: i64, field: &'static str) -> Result<Option<i64>> {
        match self.lookup(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Integer(i)) => i64::try_from(*i)
                .map(Some)
                .map_err(|_| VarpError::WrongType { field, key }),
            Some(_) => Err(VarpError::WrongType { field, key }),
        }
    }

    /// Optional boolean.
    pub fn opt_bool(&self, key: i64, field: &'static str) -> Result<Option<bool>> {
        match self.lookup(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            Some(_) => Err(VarpError::WrongType { field, key }),
        }
    }

    /// Optional UTF-8 text.
    pub fn opt_text(&self, key: i64, field: &'static str) -> Result<Option<String>> {
        match self.lookup(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Text(s)) => Ok(Some(s.clone())),
            Some(_) => Err(VarpError::WrongType { field, key }),
        }
    }

    /// Optional array of UTF-8 text.
    pub fn opt_text_array(&self, key: i64, field: &'static str) -> Result<Option<Vec<String>>> {
        match self.lookup(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Array(items)) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    match item {
                        Value::Text(s) => out.push(s.clone()),
                        _ => return Err(VarpError::WrongType { field, key }),
                    }
                }
                Ok(Some(out))
            }
            Some(_) => Err(VarpError::WrongType { field, key }),
        }
    }

    /// Optional array of raw values (arrays of maps).
    pub fn opt_values(&self, key: i64, field: &'static str) -> Result<Option<Vec<Value>>> {
        match self.lookup(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Array(items)) => Ok(Some(items.clone())),
            Some(_) => Err(VarpError::WrongType { field, key }),
        }
    }

    /// Optional byte string.
    pub fn opt_bytes(&self, key: i64, field: &'static str) -> Result<Option<Vec<u8>>> {
        match self.lookup(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Bytes(b)) => Ok(Some(b.clone())),
            Some(_) => Err(VarpError::WrongType { field, key }),
        }
    }

    /// Required byte string.
    pub fn req_bytes(&self, key: i64, field: &'static str) -> Result<Vec<u8>> {
        self.opt_bytes(key, field)?
            .ok_or(VarpError::MissingField { field, key })
    }

    /// Optional array of signed integers.
    pub fn opt_i64_array(&self, key: i64, field: &'static str) -> Result<Option<Vec<i64>>> {
        match self.lookup(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Array(items)) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    match item {
                        Value::Integer(i) => out.push(
                            i64::try_from(*i).map_err(|_| VarpError::WrongType { field, key })?,
                        ),
                        _ => return Err(VarpError::WrongType { field, key }),
                    }
                }
                Ok(Some(out))
            }
            Some(_) => Err(VarpError::WrongType { field, key }),
        }
    }

    /// Optional nested map.
    pub fn opt_map(&self, key: i64, field: &'static str) -> Result<Option<MapReader>> {
        match self.lookup(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Map(entries)) => Ok(Some(MapReader {
                entries: entries.clone(),
            })),
            Some(_) => Err(VarpError::WrongType { field, key }),
        }
    }

    /// Required unsigned integer.
    pub fn req_u64(&self, key: i64, field: &'static str) -> Result<u64> {
        self.opt_u64(key, field)?
            .ok_or(VarpError::MissingField { field, key })
    }

    /// Required `u32`.
    pub fn req_u32(&self, key: i64, field: &'static str) -> Result<u32> {
        self.opt_u32(key, field)?
            .ok_or(VarpError::MissingField { field, key })
    }

    /// Required signed integer.
    pub fn req_i64(&self, key: i64, field: &'static str) -> Result<i64> {
        self.opt_i64(key, field)?
            .ok_or(VarpError::MissingField { field, key })
    }

    /// Required boolean.
    pub fn req_bool(&self, key: i64, field: &'static str) -> Result<bool> {
        self.opt_bool(key, field)?
            .ok_or(VarpError::MissingField { field, key })
    }

    /// Required text.
    pub fn req_text(&self, key: i64, field: &'static str) -> Result<String> {
        self.opt_text(key, field)?
            .ok_or(VarpError::MissingField { field, key })
    }

    /// Required text array.
    pub fn req_text_array(&self, key: i64, field: &'static str) -> Result<Vec<String>> {
        self.opt_text_array(key, field)?
            .ok_or(VarpError::MissingField { field, key })
    }

    /// Required nested map.
    pub fn req_map(&self, key: i64, field: &'static str) -> Result<MapReader> {
        self.opt_map(key, field)?
            .ok_or(VarpError::MissingField { field, key })
    }
}

fn key_as_i64(key: &Value) -> Option<i64> {
    match key {
        Value::Integer(i) => i64::try_from(*i).ok(),
        _ => None,
    }
}

fn as_u64(value: &Value) -> Option<u64> {
    match value {
        Value::Integer(i) => u64::try_from(*i).ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_map() {
        let mut w = MapWriter::new();
        w.put_u32(1, 7);
        w.put_i64(2, -42);
        w.put_bool(3, true);
        w.put_text(4, "héllo");
        w.put_text_array(5, &["wss".to_string(), "udp".to_string()]);
        w.put_optional_text(6, None);
        let bytes = to_vec(&w.build()).unwrap();

        let r = MapReader::new(from_slice(&bytes).unwrap()).unwrap();
        assert_eq!(r.req_u32(1, "a").unwrap(), 7);
        assert_eq!(r.req_i64(2, "b").unwrap(), -42);
        assert!(r.req_bool(3, "c").unwrap());
        assert_eq!(r.req_text(4, "d").unwrap(), "héllo");
        assert_eq!(r.req_text_array(5, "e").unwrap().len(), 2);
        assert_eq!(r.opt_text(6, "f").unwrap(), None);
    }

    #[test]
    fn integer_keys_are_two_byte_when_small() {
        // CBOR single-byte key `1` is 0x01 inside the map -> 0xA1 0x01 ...
        let mut w = MapWriter::new();
        w.put_u32(1, 7);
        let bytes = to_vec(&w.build()).unwrap();
        assert_eq!(bytes[0], 0xA1, "map(1)");
        assert_eq!(bytes[1], 0x01, "key 1");
        assert_eq!(bytes[2], 0x07, "value 7");
    }

    #[test]
    fn trailing_bytes_rejected() {
        let bytes = [0xA0, 0x00];
        assert!(from_slice(&bytes).is_err());
    }

    #[test]
    fn non_map_rejected() {
        let bytes = to_vec(&Value::Integer(5.into())).unwrap();
        assert!(matches!(
            MapReader::new(from_slice(&bytes).unwrap()),
            Err(VarpError::NotAMap)
        ));
    }

    #[test]
    fn wrong_type_reports_field_and_key() {
        let mut w = MapWriter::new();
        w.put_text(3, "not a number");
        let r = MapReader::new(w.build()).unwrap();
        match r.opt_u32(3, "proto_major") {
            Err(VarpError::WrongType { field, key }) => {
                assert_eq!(field, "proto_major");
                assert_eq!(key, 3);
            }
            other => panic!("expected WrongType, got {other:?}"),
        }
    }

    #[test]
    fn missing_field_reports_field_and_key() {
        let r = MapReader::new(MapWriter::new().build()).unwrap();
        match r.req_text(9, "server_id") {
            Err(VarpError::MissingField { field, key }) => {
                assert_eq!(field, "server_id");
                assert_eq!(key, 9);
            }
            other => panic!("expected MissingField, got {other:?}"),
        }
    }
}
