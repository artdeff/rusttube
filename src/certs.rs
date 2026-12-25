use std::path::PathBuf;

/// Exporte les certificats racines natifs Windows au format PEM pour les sous-processus
/// (`yt-dlp`, `libmpv`/FFmpeg) lorsque l'utilisateur est derrière un proxy/antivirus
/// inspectant le TLS dont la CA est installée uniquement dans le magasin Windows.
#[cfg(target_os = "windows")]
pub fn ensure_system_ca_bundle() -> Option<PathBuf> {
    use base64::Engine;
    use std::sync::OnceLock;

    static BUNDLE: OnceLock<Option<PathBuf>> = OnceLock::new();
    BUNDLE
        .get_or_init(|| {
            let result = rustls_native_certs::load_native_certs();
            if result.certs.is_empty() {
                return None;
            }
            let b64 = base64::engine::general_purpose::STANDARD;
            let mut pem = String::new();
            for cert in result.certs {
                let encoded = b64.encode(cert.as_ref());
                pem.push_str("-----BEGIN CERTIFICATE-----\n");
                for chunk in encoded.as_bytes().chunks(64) {
                    if let Ok(line) = std::str::from_utf8(chunk) {
                        pem.push_str(line);
                        pem.push('\n');
                    }
                }
                pem.push_str("-----END CERTIFICATE-----\n");
            }
            let path = std::env::temp_dir().join("rusttube-windows-ca-bundle.pem");
            if std::fs::write(&path, pem).is_ok() {
                Some(path)
            } else {
                None
            }
        })
        .clone()
}

#[cfg(not(target_os = "windows"))]
pub fn ensure_system_ca_bundle() -> Option<PathBuf> {
    None
}
