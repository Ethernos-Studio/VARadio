//! TLS, for one reason only: a phone browser will not open a microphone over
//! plain HTTP.
//!
//! `getUserMedia` requires a *secure context*. `http://127.0.0.1` counts as one,
//! which is why the desktop works, but `http://192.168.1.20` does not — so the
//! same page that transmits fine on the laptop cannot transmit at all on the
//! phone. The fix is not a permission prompt; it is a certificate.
//!
//! A self-signed certificate is generated on first use and cached under
//! `data/tls/`, so its fingerprint is stable and can be installed on a phone
//! once. Passing `--tls-cert/--tls-key` replaces it with a real one.

use std::path::{Path, PathBuf};

use anyhow::Context;

/// Where the generated certificate lives.
pub struct TlsMaterial {
    /// PEM-encoded certificate chain.
    pub cert_pem: String,
    /// PEM-encoded private key.
    pub key_pem: String,
    /// Whether this run generated it rather than loading it.
    pub generated: bool,
    /// Path the certificate was written to, when generated.
    pub cert_path: Option<PathBuf>,
}

/// Load the certificate, generating a self-signed one if there is none.
///
/// `hosts` becomes the subject alternative names; a certificate that does not
/// name the address the phone typed is rejected before any prompt appears.
pub fn load_or_generate(
    directory: &Path,
    hosts: &[String],
    explicit_cert: Option<&Path>,
    explicit_key: Option<&Path>,
) -> anyhow::Result<TlsMaterial> {
    if let (Some(cert), Some(key)) = (explicit_cert, explicit_key) {
        return Ok(TlsMaterial {
            cert_pem: std::fs::read_to_string(cert)
                .with_context(|| format!("failed to read {}", cert.display()))?,
            key_pem: std::fs::read_to_string(key)
                .with_context(|| format!("failed to read {}", key.display()))?,
            generated: false,
            cert_path: None,
        });
    }

    let cert_path = directory.join("cert.pem");
    let key_path = directory.join("key.pem");
    if cert_path.exists() && key_path.exists() {
        return Ok(TlsMaterial {
            cert_pem: std::fs::read_to_string(&cert_path)
                .with_context(|| format!("failed to read {}", cert_path.display()))?,
            key_pem: std::fs::read_to_string(&key_path)
                .with_context(|| format!("failed to read {}", key_path.display()))?,
            generated: false,
            cert_path: None,
        });
    }

    std::fs::create_dir_all(directory)
        .with_context(|| format!("failed to create {}", directory.display()))?;

    let mut names: Vec<String> = hosts.to_vec();
    if !names.iter().any(|n| n == "localhost") {
        names.push("localhost".to_string());
    }
    let certified = rcgen::generate_simple_self_signed(names.clone())
        .map_err(|err| anyhow::anyhow!("failed to generate a certificate: {err}"))?;

    let cert_pem = certified.cert.pem();
    let key_pem = certified.signing_key.serialize_pem();
    std::fs::write(&cert_path, &cert_pem)?;
    std::fs::write(&key_path, &key_pem)?;

    Ok(TlsMaterial {
        cert_pem,
        key_pem,
        generated: true,
        cert_path: Some(cert_path),
    })
}

/// Addresses a phone might reasonably type to reach this machine.
pub fn local_names() -> Vec<String> {
    let mut names = vec!["localhost".to_string(), "127.0.0.1".to_string()];
    if let Ok(hostname) = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")) {
        let hostname = hostname.to_lowercase();
        if !hostname.is_empty() {
            names.push(hostname);
        }
    }
    if let Some(address) = primary_ipv4() {
        names.push(address);
    }
    names.sort();
    names.dedup();
    names
}

/// The address the default route would use.
///
/// A connected UDP socket performs no traffic but does make the kernel pick the
/// outgoing interface, which is exactly the address the phone has to type. It
/// has to be in the certificate's subject alternative names, or the browser
/// refuses the connection before it ever reaches the "proceed anyway" button.
fn primary_ipv4() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("10.255.255.255:9").ok()?;
    let address = socket.local_addr().ok()?.ip();
    if address.is_loopback() || address.is_unspecified() {
        return None;
    }
    Some(address.to_string())
}
