//! The TLS settings of an Environment, turned into what accepts its connections. Errors are whole
//! messages that name the file at fault.

mod key;
mod self_signed;

pub(crate) use self_signed::CERTIFICATE;

use std::fmt::Display;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;

use mockaw_core::{TlsOptions, TlsType};
use p12_keystore::error::Error as PfxError;
use p12_keystore::{KeyStore, Pkcs12ImportPolicy};
use rustls::ServerConfig;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::sign::{CertifiedKey, SingleCertAndKey};
use tokio_rustls::TlsAcceptor;
use x509_parser::prelude::{FromDer as _, X509Certificate};

pub(crate) struct Tls {
    pub(crate) acceptor: TlsAcceptor,
    /// Why the self-signed certificate will not be there at the next start.
    pub(crate) warning: Option<String>,
}

/// A certificate chain and its key, with the files they came from.
struct Given {
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
    certificate_file: std::path::PathBuf,
    key_file: std::path::PathBuf,
}

/// Why a chain and a key cannot be served together.
enum Unusable {
    Certificate,
    Key(rustls::Error),
    Mismatch,
}

/// Relative paths in `options` start at `folder`. Without a certificate of its own, the Environment
/// gets the self-signed one kept in `certificate_folder`.
pub(crate) fn load(
    options: &TlsOptions,
    folder: &Path,
    certificate_folder: Option<&Path>,
) -> Result<Tls, String> {
    let (certified, warning) = match given(options, folder)? {
        Some(given) => (certified(given, options, folder)?, None),
        None => self_signed::load(certificate_folder)?,
    };
    Ok(Tls {
        acceptor: acceptor(certified)?,
        warning,
    })
}

/// The files the Environment names, chosen as Mockoon chooses them.
fn given(options: &TlsOptions, folder: &Path) -> Result<Option<Given>, String> {
    Ok(match options.kind {
        TlsType::Pfx if !options.pfx_path.is_empty() => {
            Some(pfx(folder.join(&options.pfx_path), &options.passphrase)?)
        }
        TlsType::Cert if !options.cert_path.is_empty() && !options.key_path.is_empty() => {
            let certificate_file = folder.join(&options.cert_path);
            let key_file = folder.join(&options.key_path);
            let chain = certificates(&certificate_file)?;
            let key = key::parse(&read(&key_file)?, &options.passphrase)
                .map_err(|reason| failure(&key_file, reason))?;
            Some(Given {
                chain,
                key,
                certificate_file,
                key_file,
            })
        }
        _ => None,
    })
}

fn certified(
    mut given: Given,
    options: &TlsOptions,
    folder: &Path,
) -> Result<CertifiedKey, String> {
    if !options.ca_path.is_empty() {
        let authorities = certificates(&folder.join(&options.ca_path))?;
        complete(&mut given.chain, authorities);
    }
    certify(given.chain, given.key).map_err(|unusable| match unusable {
        Unusable::Certificate => failure(&given.certificate_file, "not a valid certificate"),
        Unusable::Key(error) => failure(
            &given.key_file,
            format!(
                "cannot use the private key: it must be RSA of 2048 to 4096 bits, ECDSA P-256 or \
                 P-384, or Ed25519, and an encrypted one needs the right passphrase ({error})"
            ),
        ),
        Unusable::Mismatch => failure(
            &given.key_file,
            format!(
                "the private key does not belong to the certificate in {}",
                given.certificate_file.display()
            ),
        ),
    })
}

fn failure(file: &Path, reason: impl Display) -> String {
    format!("Cannot serve over TLS with {}: {reason}", file.display())
}

fn read(file: &Path) -> Result<Vec<u8>, String> {
    fs::read(file).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => failure(file, "file not found"),
        _ => failure(file, error),
    })
}

/// Every certificate in the PEM `text`.
fn certificates_in(text: &[u8]) -> Result<Vec<CertificateDer<'static>>, String> {
    let blocks = pem::parse_many(text).map_err(|error| error.to_string())?;
    let chain: Vec<_> = blocks
        .into_iter()
        .filter(|block| block.tag() == "CERTIFICATE")
        .map(|block| CertificateDer::from(block.into_contents()))
        .collect();
    if chain.is_empty() {
        return Err("no certificate in PEM form".to_owned());
    }
    Ok(chain)
}

fn certificates(file: &Path) -> Result<Vec<CertificateDer<'static>>, String> {
    certificates_in(&read(file)?).map_err(|reason| failure(file, reason))
}

fn pfx(file: std::path::PathBuf, passphrase: &str) -> Result<Given, String> {
    let data = read(&file)?;
    let store = KeyStore::from_pkcs12(&data, passphrase, Pkcs12ImportPolicy::Relaxed)
        .map_err(|error| failure(&file, pfx_problem(&error)))?;
    let (_, entry) = store
        .private_key_chain()
        .ok_or_else(|| failure(&file, "it holds no private key"))?;
    let chain = entry
        .certs()
        .iter()
        .map(|certificate| CertificateDer::from(certificate.as_der().to_vec()))
        .collect();
    let key = PrivateKeyDer::Pkcs8(entry.key().as_der().to_vec().into());
    Ok(Given {
        chain,
        key,
        certificate_file: file.clone(),
        key_file: file,
    })
}

fn pfx_problem(error: &PfxError) -> String {
    match error {
        PfxError::DerError(_) | PfxError::InvalidVersion => format!("not a PFX file: {error}"),
        PfxError::MacError(_) | PfxError::UnpadError | PfxError::Pkcs5Error(_) => {
            format!("wrong passphrase, or a damaged file: {error}")
        }
        PfxError::UnsupportedEncryptionScheme
        | PfxError::UnsupportedMacAlgorithm
        | PfxError::UnsupportedContentType => format!(
            "{error}. Export it again with OpenSSL 3, which uses AES-256 and SHA-256 by default"
        ),
        _ => error.to_string(),
    }
}

/// Adds the issuers of a lone certificate from a CA file, as OpenSSL does under Mockoon.
fn complete(
    chain: &mut Vec<CertificateDer<'static>>,
    mut authorities: Vec<CertificateDer<'static>>,
) {
    if chain.len() > 1 {
        return;
    }
    while let Some(found) = chain.last().and_then(|last| issuer(last, &authorities)) {
        chain.push(authorities.swap_remove(found));
    }
}

/// Where in `candidates` the issuer of `certificate` is, unless it signed itself.
fn issuer(certificate: &[u8], candidates: &[CertificateDer<'_>]) -> Option<usize> {
    let (_, certificate) = X509Certificate::from_der(certificate).ok()?;
    let wanted = certificate.issuer().as_raw();
    if wanted == certificate.subject().as_raw() {
        return None;
    }
    candidates.iter().position(|candidate| {
        X509Certificate::from_der(candidate)
            .is_ok_and(|(_, candidate)| candidate.subject().as_raw() == wanted)
    })
}

#[expect(
    deprecated,
    reason = "ring keeps the binary small; its lack of post-quantum keys is accepted"
)]
fn provider() -> CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// Checks that the key fits the certificate. Unlike rustls, this also takes X.509 version 1
/// certificates, which `openssl x509 -req` writes and Mockoon serves.
fn certify(
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
) -> Result<CertifiedKey, Unusable> {
    let key = provider()
        .key_provider
        .load_private_key(key)
        .map_err(Unusable::Key)?;
    let (_, leaf) = chain
        .first()
        .and_then(|leaf| X509Certificate::from_der(leaf).ok())
        .ok_or(Unusable::Certificate)?;
    if key
        .public_key()
        .is_some_and(|public| public.as_ref() != leaf.public_key().raw)
    {
        return Err(Unusable::Mismatch);
    }
    Ok(CertifiedKey::new(chain, key))
}

/// TLS 1.2 and 1.3, HTTP/1.1 only, and no client certificate, as Mockoon's server.
fn acceptor(certified: CertifiedKey) -> Result<TlsAcceptor, String> {
    let mut config = ServerConfig::builder_with_provider(Arc::new(provider()))
        .with_safe_default_protocol_versions()
        .map_err(|error| format!("Cannot serve over TLS: {error}"))?
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(SingleCertAndKey::from(certified)));
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(config)))
}
