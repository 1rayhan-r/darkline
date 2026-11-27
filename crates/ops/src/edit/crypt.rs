//! Encryption with the standard security handler.

use crate::util::invalid;
use lopdf::encryption::crypt_filters::{Aes128CryptFilter, Aes256CryptFilter, CryptFilter};
use lopdf::{Document, EncryptionState, EncryptionVersion, Object, Permissions, StringFormat};
use reader_core::{Error, ErrorKind, Result};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// AES-256 (PDF 2.0, revision 6). The default.
    Aes256,
    /// AES-128 (PDF 1.6).
    Aes128,
    /// RC4 128-bit (PDF 1.4), for very old readers only.
    Rc4,
}

#[derive(Clone, Debug)]
pub struct EncryptOptions {
    pub user_password: String,
    pub owner_password: String,
    pub method: Method,
    pub print: bool,
    pub print_high_quality: bool,
    pub modify: bool,
    pub copy: bool,
    pub annotate: bool,
    pub fill_forms: bool,
    pub accessibility: bool,
    pub assemble: bool,
    pub encrypt_metadata: bool,
}

impl EncryptOptions {
    fn permissions(&self) -> Permissions {
        let mut p = Permissions::empty();
        for (on, flag) in [
            (self.print, Permissions::PRINTABLE),
            (self.print_high_quality, Permissions::PRINTABLE_IN_HIGH_QUALITY),
            (self.modify, Permissions::MODIFIABLE),
            (self.copy, Permissions::COPYABLE),
            (self.annotate, Permissions::ANNOTABLE),
            (self.fill_forms, Permissions::FILLABLE),
            (self.accessibility, Permissions::COPYABLE_FOR_ACCESSIBILITY),
            (self.assemble, Permissions::ASSEMBLABLE),
        ] {
            if on {
                p |= flag;
            }
        }
        p
    }
}

fn random(buf: &mut [u8]) -> Result<()> {
    getrandom::fill(buf).map_err(|e| Error::new(ErrorKind::Io, format!("no random numbers for the key: {e}")))
}

/// Encrypt `doc` in place (it must not be encrypted already).
pub fn encrypt(doc: &mut Document, o: &EncryptOptions) -> Result<()> {
    if o.owner_password.is_empty() && o.user_password.is_empty() {
        return Err(invalid("give a user password, an owner password, or both"));
    }
    // Revisions 2-4 derive the key from the document's ID.
    if doc.trailer.get(b"ID").is_err() {
        let mut id = [0u8; 16];
        random(&mut id)?;
        let s = Object::String(id.to_vec(), StringFormat::Hexadecimal);
        doc.trailer.set("ID", Object::Array(vec![s.clone(), s]));
    }
    let perms = o.permissions();
    let mut key = [0u8; 32];
    random(&mut key)?;
    let version = match o.method {
        Method::Aes256 => {
            let f: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
            EncryptionVersion::V5 {
                encrypt_metadata: o.encrypt_metadata,
                crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), f)]),
                file_encryption_key: &key,
                stream_filter: b"StdCF".to_vec(),
                string_filter: b"StdCF".to_vec(),
                owner_password: &o.owner_password,
                user_password: &o.user_password,
                permissions: perms,
            }
        }
        Method::Aes128 => {
            let f: Arc<dyn CryptFilter> = Arc::new(Aes128CryptFilter);
            EncryptionVersion::V4 {
                document: doc,
                encrypt_metadata: o.encrypt_metadata,
                crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), f)]),
                stream_filter: b"StdCF".to_vec(),
                string_filter: b"StdCF".to_vec(),
                owner_password: &o.owner_password,
                user_password: &o.user_password,
                permissions: perms,
            }
        }
        Method::Rc4 => EncryptionVersion::V2 { document: doc, owner_password: &o.owner_password, user_password: &o.user_password, key_length: 128, permissions: perms },
    };
    let state = EncryptionState::try_from(version).map_err(|e| Error::new(ErrorKind::Unsupported, format!("cannot set up encryption: {e}")))?;
    if o.method == Method::Aes256 && doc.version.as_str() < "2.0" {
        doc.version = "2.0".into();
    } else if o.method == Method::Aes128 && doc.version.as_str() < "1.6" {
        doc.version = "1.6".into();
    }
    doc.encrypt(&state).map_err(|e| Error::new(ErrorKind::Unsupported, format!("encryption failed: {e}")))
}
