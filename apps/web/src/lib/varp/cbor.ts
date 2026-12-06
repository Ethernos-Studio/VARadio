/**
 * A minimal CBOR codec, sized to exactly what VARP needs.
 *
 * VARP payloads are CBOR maps with integer keys. Writing the ~200 lines here
 * instead of pulling a dependency is deliberate: it is the proof that "VARP is
 * easy to implement" is not a marketing claim. A third-party client in any
 * language needs the same handful of types.
 *
 * Supported: unsigned/negative integers (up to 64-bit), byte strings, text,
 * arrays, maps with integer keys, booleans, null, and float32/float64.
 * Not supported (and never used by VARP): indefinite lengths, tags with
 * meaning, half floats, big numbers.
 */

/** A decoded CBOR value. Maps always have integer keys. */
export type CborValue =
	| number
	| bigint
	| string
	| boolean
	| null
	| Uint8Array
	| CborValue[]
	| Map<number, CborValue>;

const TEXT_ENCODER = new TextEncoder();
const TEXT_DECODER = new TextDecoder('utf-8', { fatal: true });
const MAX_SAFE = BigInt(Number.MAX_SAFE_INTEGER);

/** Serialise a `Map<number, CborValue>` to CBOR bytes. */
export function encodeMap(entries: Map<number, CborValue>): Uint8Array {
	return new CborWriter().writeValue(entries).finish();
}

/** Parse CBOR bytes into a `Map<number, CborValue>`. */
export function decodeMap(bytes: Uint8Array): Map<number, CborValue> {
	const reader = new CborReader(bytes);
	const value = reader.readValue();
	if (!(value instanceof Map)) throw new Error('VARP payload must be a cbor map');
	return value;
}

/**
 * Read a value as a JS number.
 *
 * 64-bit integers beyond `Number.MAX_SAFE_INTEGER` are rejected rather than
 * silently rounded — a protocol decoder that lies about timestamps is worse
 * than one that fails.
 */
export function asNumber(value: CborValue | undefined, field: string): number {
	if (typeof value === 'number') return value;
	if (typeof value === 'bigint' && value <= MAX_SAFE && value >= -MAX_SAFE) return Number(value);
	throw new Error(`field \`${field}\` is not a safe integer`);
}

export function asBigInt(value: CborValue | undefined, field: string): bigint {
	if (typeof value === 'bigint') return value;
	if (typeof value === 'number' && Number.isSafeInteger(value)) return BigInt(value);
	throw new Error(`field \`${field}\` is not an integer`);
}

export function asString(value: CborValue | undefined, field: string): string {
	if (typeof value === 'string') return value;
	throw new Error(`field \`${field}\` is not text`);
}

export function asBool(value: CborValue | undefined, field: string): boolean {
	if (typeof value === 'boolean') return value;
	throw new Error(`field \`${field}\` is not a boolean`);
}

export function asStringArray(value: CborValue | undefined, field: string): string[] {
	if (!Array.isArray(value)) throw new Error(`field \`${field}\` is not an array`);
	return value.map((v, i) => asString(v, `${field}[${i}]`));
}

export function required(map: Map<number, CborValue>, key: number, field: string): CborValue {
	const v = map.get(key);
	if (v === undefined || v === null) throw new Error(`missing field \`${field}\` (key ${key})`);
	return v;
}

export function optional<T>(
	map: Map<number, CborValue>,
	key: number,
	read: (v: CborValue) => T
): T | undefined {
	const v = map.get(key);
	if (v === undefined || v === null) return undefined;
	return read(v);
}

class CborWriter {
	private readonly out: number[] = [];

	writeValue(value: CborValue): this {
		if (value === null) {
			this.out.push(0xf6);
			return this;
		}
		if (value === true) {
			this.out.push(0xf5);
			return this;
		}
		if (value === false) {
			this.out.push(0xf4);
			return this;
		}
		if (typeof value === 'number') {
			if (!Number.isFinite(value)) throw new Error('cannot encode a non-finite number');
			if (Number.isInteger(value)) {
				if (value >= 0) this.head(0, value);
				else this.head(1, -1 - value);
				return this;
			}
			this.out.push(0xfb);
			const view = new DataView(new ArrayBuffer(8));
			view.setFloat64(0, value);
			for (let i = 0; i < 8; i += 1) this.out.push(view.getUint8(i));
			return this;
		}
		if (typeof value === 'bigint') {
			if (value >= 0n) this.head(0, value);
			else this.head(1, -1n - value);
			return this;
		}
		if (typeof value === 'string') {
			const bytes = TEXT_ENCODER.encode(value);
			this.head(3, bytes.length);
			for (const b of bytes) this.out.push(b);
			return this;
		}
		if (value instanceof Uint8Array) {
			this.head(2, value.length);
			for (const b of value) this.out.push(b);
			return this;
		}
		if (Array.isArray(value)) {
			this.head(4, value.length);
			for (const item of value) this.writeValue(item);
			return this;
		}
		if (value instanceof Map) {
			this.head(5, value.size);
			for (const [k, v] of value) {
				this.head(0, k);
				this.writeValue(v);
			}
			return this;
		}
		throw new Error(`cannot encode ${typeof value}`);
	}

	/**
	 * Write a CBOR head: major type + argument, using the shortest form.
	 *
	 * This "shortest form" rule is what makes our encoding deterministic, which
	 * in turn is what lets two implementations hash the same bytes.
	 */
	private head(major: number, value: number | bigint): void {
		const m = major << 5;
		const v = typeof value === 'bigint' ? value : BigInt(Math.trunc(value));
		if (v < 0n) throw new Error('head value must be non-negative');
		if (v < 24n) {
			this.out.push(m | Number(v));
		} else if (v <= 0xffn) {
			this.out.push(m | 24, Number(v));
		} else if (v <= 0xffffn) {
			this.out.push(m | 25);
			this.pushBig(v, 2);
		} else if (v <= 0xffffffffn) {
			this.out.push(m | 26);
			this.pushBig(v, 4);
		} else {
			this.out.push(m | 27);
			this.pushBig(v, 8);
		}
	}

	private pushBig(v: bigint, width: number): void {
		for (let i = width - 1; i >= 0; i -= 1) {
			this.out.push(Number((v >> BigInt(i * 8)) & 0xffn));
		}
	}

	finish(): Uint8Array {
		return Uint8Array.from(this.out);
	}
}

class CborReader {
	private pos = 0;

	constructor(private readonly buf: Uint8Array) {}

	readValue(): CborValue {
		const initial = this.u8();
		const major = initial >> 5;
		const ai = initial & 0x1f;

		switch (major) {
			case 0:
				return this.readArg(ai);
			case 1: {
				const n = this.readArg(ai);
				return typeof n === 'bigint' ? -1n - n : -1 - n;
			}
			case 2: {
				const len = Number(this.readArg(ai));
				const bytes = this.buf.subarray(this.pos, this.pos + len);
				this.pos += len;
				return bytes.slice();
			}
			case 3: {
				const len = Number(this.readArg(ai));
				const bytes = this.buf.subarray(this.pos, this.pos + len);
				this.pos += len;
				return TEXT_DECODER.decode(bytes);
			}
			case 4: {
				const len = Number(this.readArg(ai));
				const out: CborValue[] = [];
				for (let i = 0; i < len; i += 1) out.push(this.readValue());
				return out;
			}
			case 5: {
				const len = Number(this.readArg(ai));
				const out = new Map<number, CborValue>();
				for (let i = 0; i < len; i += 1) {
					const key = this.readValue();
					if (typeof key !== 'number' || !Number.isInteger(key)) {
						throw new Error('VARP maps must use integer keys');
					}
					out.set(key, this.readValue());
				}
				return out;
			}
			case 6:
				this.readArg(ai);
				return this.readValue();
			case 7:
				return this.readSimple(ai);
			default:
				throw new Error(`unsupported major type ${major}`);
		}
	}

	private readArg(ai: number): number | bigint {
		if (ai < 24) return ai;
		if (ai === 24) return this.u8();
		if (ai === 25) return (this.u8() << 8) | this.u8();
		if (ai === 26) {
			let v = 0;
			for (let i = 0; i < 4; i += 1) v = v * 256 + this.u8();
			return v;
		}
		if (ai === 27) {
			let v = 0n;
			for (let i = 0; i < 8; i += 1) v = (v << 8n) | BigInt(this.u8());
			return v <= MAX_SAFE ? Number(v) : v;
		}
		if (ai === 31) throw new Error('indefinite lengths are not used by VARP');
		throw new Error(`invalid additional information ${ai}`);
	}

	private readSimple(ai: number): CborValue {
		if (ai === 20) return false;
		if (ai === 21) return true;
		if (ai === 22 || ai === 23) return null;
		if (ai === 26) {
			let bits = 0;
			for (let i = 0; i < 4; i += 1) bits = bits * 256 + this.u8();
			const view = new DataView(new ArrayBuffer(4));
			view.setUint32(0, bits);
			return view.getFloat32(0);
		}
		if (ai === 27) {
			const view = new DataView(new ArrayBuffer(8));
			for (let i = 0; i < 8; i += 1) view.setUint8(i, this.u8());
			return view.getFloat64(0);
		}
		throw new Error(`unsupported simple value ${ai}`);
	}

	private u8(): number {
		if (this.pos >= this.buf.length) throw new Error('unexpected end of cbor input');
		const b = this.buf[this.pos];
		this.pos += 1;
		return b;
	}
}
