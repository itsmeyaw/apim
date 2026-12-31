//! The certificate for an Environment that names none. Each installation makes its own, keeps it
//! where only its user can read the key, and uses it again, so that it can be trusted once.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::Path;

use rcgen::{
    CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair,
    KeyUsagePurpose,
};
use rustls::sign::CertifiedKey;
use time::{Duration, OffsetDateTime};
use x509_parser::prelude::{FromDer as _, X509Certificate};

/// The longest that Apple's systems accept, also from a certificate the user trusts.
const LIFETIME: Duration = Duration::days(825);
const NAMES: [&str; 3] = ["localhost", "127.0.0.1", "::1"];
/// The key and the certificate, in one file so that they are replaced together.
const IDENTITY: &str = "identity.pem";
/// The certificate alone, for the user to add to what they trust.
pub(crate) const CERTIFICATE: &str = "certificate.pem";

/// The certificate kept in `folder`, made first if there is none or it is out of date. When it
/// cannot be kept, one that lasts as long as the Mock Server, and why.
pub(super) fn load(folder: Option<&Path>) -> Result<(CertifiedKey, Option<String>), String> {
    let problem = match folder.map(|folder| (folder, kept(folder))) {
        Some((_, Ok(certified))) => return Ok((certified, None)),
        Some((folder, Err(error))) => format!("in {}: {error}", folder.display()),
        None => "there is no home folder".to_owned(),
    };
    let (key, certificate) = generate().map_err(|error| failure(&error))?;
    let certified = usable(&(key + &certificate)).ok_or_else(|| failure(&"it is not valid"))?;
    let warning = format!(
        "Cannot keep the self-signed certificate ({problem}). This one lasts until the server stops."
    );
    Ok((certified, Some(warning)))
}

fn failure(reason: &dyn std::fmt::Display) -> String {
    format!("Cannot make a self-signed certificate: {reason}")
}

fn kept(folder: &Path) -> io::Result<CertifiedKey> {
    let identity = folder.join(IDENTITY);
    let found = || {
        fs::read_to_string(&identity)
            .ok()
            .and_then(|text| usable(&text))
    };
    if let Some(certified) = found() {
        return Ok(certified);
    }
    create_private_folder(folder)?;
    // One process at a time makes it, so that all of them use the same one.
    let lock = File::create(folder.join("lock"))?;
    lock.lock()?;
    if let Some(certified) = found() {
        return Ok(certified);
    }
    let (key, certificate) = generate().map_err(io::Error::other)?;
    let text = key + &certificate;
    write_private(&identity, &text)?;
    fs::write(folder.join(CERTIFICATE), certificate)?;
    usable(&text).ok_or_else(|| io::Error::other("the new certificate is not valid"))
}

/// The certificate and key in `text`, if they belong together and are not out of date.
fn usable(text: &str) -> Option<CertifiedKey> {
    let chain = super::certificates_in(text.as_bytes()).ok()?;
    let key = super::key::parse(text.as_bytes(), "").ok()?;
    let (_, certificate) = X509Certificate::from_der(chain.first()?).ok()?;
    if !certificate.validity().is_valid() {
        return None;
    }
    super::certify(chain, key).ok()
}

/// A new key and a certificate for this machine's own names, both in PEM form.
fn generate() -> Result<(String, String), rcgen::Error> {
    let key = KeyPair::generate()?;
    let mut params = CertificateParams::new(NAMES.map(str::to_owned).to_vec())?;
    params.distinguished_name = DistinguishedName::new();
    params
        .distinguished_name
        .push(DnType::CommonName, "Mockaw on this computer");
    // Trusting it must not let its key vouch for anything else.
    params.is_ca = IsCa::ExplicitNoCa;
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    // A day early, for a client whose clock is behind.
    params.not_before = OffsetDateTime::now_utc() - Duration::DAY;
    params.not_after = params.not_before + LIFETIME;
    let certificate = params.self_signed(&key)?;
    Ok((key.serialize_pem(), certificate.pem()))
}

fn create_private_folder(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    // Windows keeps a user's home folder to that user already.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Writes a file that only its owner can read, complete or not at all.
fn write_private(file: &Path, content: &str) -> io::Result<()> {
    let partial = file.with_extension("part");
    // A leftover would keep its old permissions.
    match fs::remove_file(&partial) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&partial)?.write_all(content.as_bytes())?;
    fs::rename(partial, file)
}
