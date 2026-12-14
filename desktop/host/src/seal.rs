use chacha20poly1305::aead::{AeadInOut, KeyInit};
use chacha20poly1305::{Tag, XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

// Opens what the computer kept beside the meetings before the core held it (import.rs), as the core seals its own files
// (core/src/secret.rs): XChaCha20-Poly1305 under a key drawn from the key of the app by HKDF-SHA256, one key per file.
// Only the tests seal any more, as the computer did then.

pub const KEY_BYTES: usize = 32;
pub const SALT_BYTES: usize = 32;
const NONCE_BYTES: usize = 24;
const TAG_BYTES: usize = 16;

#[derive(Debug, PartialEq)]
pub enum SealError {
    // Not sealed with this key, not about this, or changed since. A seal cannot tell which.
    Forged,
}

pub struct Seal(XChaCha20Poly1305);

impl Seal {
    pub fn derive(app_key: &[u8; KEY_BYTES], purpose: &str, salt: &[u8; SALT_BYTES]) -> Result<Self, SealError> {
        let mut key = Zeroizing::new([0_u8; KEY_BYTES]);
        Hkdf::<Sha256>::new(Some(salt), app_key)
            .expand(purpose.as_bytes(), key.as_mut_slice())
            .map_err(|_| SealError::Forged)?;
        XChaCha20Poly1305::new_from_slice(key.as_slice()).map(Seal).map_err(|_| SealError::Forged)
    }

    // The nonce, the bytes made unreadable, then the tag. `about` is not kept: the same must be given to open them.
    #[cfg(test)]
    pub fn seal(&self, about: &[u8], clear: &[u8]) -> Result<Vec<u8>, SealError> {
        let mut nonce = [0_u8; NONCE_BYTES];
        getrandom::fill(&mut nonce).unwrap();
        let mut sealed = [nonce.as_slice(), clear].concat();
        let hidden = &mut sealed[NONCE_BYTES..];
        let tag = self.0.encrypt_inout_detached(&XNonce::from(nonce), about, hidden.into());
        sealed.extend(tag.map_err(|_| SealError::Forged)?);
        Ok(sealed)
    }

    pub fn open(&self, about: &[u8], sealed: &[u8]) -> Result<Vec<u8>, SealError> {
        let hidden = sealed.len().checked_sub(NONCE_BYTES + TAG_BYTES).ok_or(SealError::Forged)?;
        let (nonce, rest) = sealed.split_at(NONCE_BYTES);
        let (hidden, tag) = rest.split_at(hidden);
        let nonce = XNonce::try_from(nonce).map_err(|_| SealError::Forged)?;
        let tag = Tag::try_from(tag).map_err(|_| SealError::Forged)?;
        let mut clear = hidden.to_vec();
        let opened = self.0.decrypt_inout_detached(&nonce, about, clear.as_mut_slice().into(), &tag);
        opened.map(|()| clear).map_err(|_| SealError::Forged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seal(byte: u8) -> Seal {
        Seal::derive(&[byte; KEY_BYTES], "test", &[9; SALT_BYTES]).unwrap()
    }

    #[test]
    fn what_is_sealed_opens_with_the_same_key_and_the_same_purpose() {
        let sealed = seal(1).seal(b"about", b"a folder called Budget").unwrap();
        assert!(!sealed.windows(6).any(|window| window == b"Budget"));
        assert_eq!(seal(1).open(b"about", &sealed).unwrap(), b"a folder called Budget");
    }

    #[test]
    fn another_key_another_purpose_or_a_changed_byte_is_refused() {
        let sealed = seal(1).seal(b"about", b"clear").unwrap();
        assert_eq!(seal(2).open(b"about", &sealed), Err(SealError::Forged));
        assert_eq!(seal(1).open(b"elsewhere", &sealed), Err(SealError::Forged));
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert_eq!(seal(1).open(b"about", &changed), Err(SealError::Forged));
        assert_eq!(seal(1).open(b"about", &sealed[..10]), Err(SealError::Forged));
    }

    #[test]
    fn two_seals_of_the_same_bytes_differ() {
        assert_ne!(seal(1).seal(b"a", b"same").unwrap(), seal(1).seal(b"a", b"same").unwrap());
    }
}
