//! A private key in PEM form, encrypted or not.

use aes::{Aes128, Aes192, Aes256};
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockCipherDecrypt, BlockModeDecrypt as _, KeyInit, KeyIvInit as _};
use des::TdesEde3;
use md5::{Digest as _, Md5};
use pem::Pem;
use pkcs8::EncryptedPrivateKeyInfoRef;
use rustls::pki_types::PrivateKeyDer;

/// The first private key in `text`.
pub(super) fn parse(text: &[u8], passphrase: &str) -> Result<PrivateKeyDer<'static>, String> {
    let blocks = pem::parse_many(text).map_err(|error| error.to_string())?;
    let block = blocks
        .iter()
        .find(|block| block.tag().ends_with("PRIVATE KEY"))
        .ok_or("no private key in PEM form")?;
    // The older way of encrypting keeps the label and says so in headers.
    let headed = block
        .headers()
        .get("Proc-Type")
        .is_some_and(|kind| kind.ends_with("ENCRYPTED"));
    let wrapped = block.tag() == "ENCRYPTED PRIVATE KEY";
    if (headed || wrapped) && passphrase.is_empty() {
        return Err("the private key is encrypted; set the passphrase".to_owned());
    }
    let der = if headed {
        decrypt_headed(block, passphrase.as_bytes())?
    } else if wrapped {
        decrypt_wrapped(block.contents(), passphrase)?
    } else {
        block.contents().to_vec()
    };
    match block.tag() {
        "PRIVATE KEY" | "ENCRYPTED PRIVATE KEY" => Ok(PrivateKeyDer::Pkcs8(der.into())),
        "RSA PRIVATE KEY" => Ok(PrivateKeyDer::Pkcs1(der.into())),
        "EC PRIVATE KEY" => Ok(PrivateKeyDer::Sec1(der.into())),
        other => Err(format!("a `{other}` cannot be used")),
    }
}

/// An encrypted PKCS #8 key.
fn decrypt_wrapped(der: &[u8], passphrase: &str) -> Result<Vec<u8>, String> {
    EncryptedPrivateKeyInfoRef::try_from(der)
        .map_err(|error| error.to_string())
        .and_then(|key| key.decrypt(passphrase).map_err(|error| error.to_string()))
        .map(|key| key.as_bytes().to_vec())
        .map_err(|error| format!("cannot decrypt the private key, check the passphrase: {error}"))
}

/// A key with `Proc-Type` and `DEK-Info` headers.
fn decrypt_headed(block: &Pem, passphrase: &[u8]) -> Result<Vec<u8>, String> {
    let (cipher, iv) = block
        .headers()
        .get("DEK-Info")
        .and_then(|info| info.split_once(','))
        .ok_or("the DEK-Info header is missing")?;
    let iv = bytes(iv).filter(|iv| iv.len() >= 8);
    let iv = iv.ok_or("the DEK-Info header is damaged")?;
    let data = block.contents();
    let plain = match cipher {
        "DES-EDE3-CBC" => decrypt::<TdesEde3>(&derive::<24>(passphrase, &iv), &iv, data),
        "AES-128-CBC" => decrypt::<Aes128>(&derive::<16>(passphrase, &iv), &iv, data),
        "AES-192-CBC" => decrypt::<Aes192>(&derive::<24>(passphrase, &iv), &iv, data),
        "AES-256-CBC" => decrypt::<Aes256>(&derive::<32>(passphrase, &iv), &iv, data),
        other => {
            return Err(format!(
                "{other} encryption is not supported; convert the key with `openssl pkcs8 -topk8`"
            ));
        }
    };
    plain.ok_or_else(|| "cannot decrypt the private key, check the passphrase".to_owned())
}

/// The bytes written in hexadecimal.
fn bytes(hex: &str) -> Option<Vec<u8>> {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
        .collect()
}

/// OpenSSL's `EVP_BytesToKey` with MD5 and one round, salted with the first 8 bytes of the IV.
fn derive<const LENGTH: usize>(passphrase: &[u8], iv: &[u8]) -> [u8; LENGTH] {
    let mut key = [0; LENGTH];
    let mut previous = Vec::new();
    for part in key.chunks_mut(16) {
        let digest = Md5::new()
            .chain_update(&previous)
            .chain_update(passphrase)
            .chain_update(&iv[..8])
            .finalize();
        part.copy_from_slice(&digest[..part.len()]);
        previous = digest.to_vec();
    }
    key
}

/// `None` when the key or the IV does not fit, or the padding is wrong.
fn decrypt<C: BlockCipherDecrypt + KeyInit>(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    cbc::Decryptor::<C>::new_from_slices(key, iv)
        .ok()?
        .decrypt_padded_vec::<Pkcs7>(data)
        .ok()
}
