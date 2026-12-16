//! The self-signed certificate the host program serves HTTPS with.
//!
//! Browsers only allow the microphone on HTTPS pages (or on localhost), so
//! friends joining by IP address need HTTPS. The certificate is made once and
//! kept, so friends who clicked through the browser's warning are not asked
//! again next time.

use std::path::Path;

use anyhow::{Context, Result};

pub struct CertFiles {
    pub cert: std::path::PathBuf,
    pub key: std::path::PathBuf,
}

pub fn load_or_create(dir: &Path) -> Result<CertFiles> {
    let files = CertFiles { cert: dir.join("cert.pem"), key: dir.join("key.pem") };
    if files.cert.exists() && files.key.exists() {
        return Ok(files);
    }
    std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let names = vec!["localhost".to_string(), "opendub.local".to_string()];
    let certified = rcgen::generate_simple_self_signed(names).context("make a certificate")?;
    std::fs::write(&files.cert, certified.cert.pem())?;
    std::fs::write(&files.key, certified.signing_key.serialize_pem())?;
    tracing::info!("made a new certificate in {}", dir.display());
    Ok(files)
}
