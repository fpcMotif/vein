//! What `crypto.subtle` computes, with the library that TLS uses already.
use aws_lc_rs::{aead, digest, hkdf, hmac, pbkdf2};
use std::num::NonZeroU32;

/// The numbers are the ones in crypto.js: SHA-1, SHA-256, SHA-384 and SHA-512.
fn pick<T>(kind: u32, all: [T; 4]) -> T {
    let mut all = all.into_iter();
    all.nth((kind as usize).clamp(1, 4) - 1).unwrap()
}

pub fn hash(kind: u32, data: &[u8]) -> Vec<u8> {
    let how = pick(kind, [&digest::SHA1_FOR_LEGACY_USE_ONLY, &digest::SHA256, &digest::SHA384, &digest::SHA512]);
    digest::digest(how, data).as_ref().to_vec()
}

pub fn sign(kind: u32, key: &[u8], data: &[u8]) -> Vec<u8> {
    let how = pick(kind, [hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, hmac::HMAC_SHA256, hmac::HMAC_SHA384, hmac::HMAC_SHA512]);
    hmac::sign(&hmac::Key::new(how, key), data).as_ref().to_vec()
}

/// AES-GCM with a 12-byte nonce and a 16-byte tag at the end.
pub fn gcm(seal: bool, key: &[u8], nonce: &[u8], more: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let how = if key.len() == 16 { &aead::AES_128_GCM } else { &aead::AES_256_GCM };
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(how, key).ok()?);
    let nonce = aead::Nonce::try_assume_unique_for_key(nonce).ok()?;
    let mut data = data.to_vec();
    if seal {
        key.seal_in_place_append_tag(nonce, aead::Aad::from(more), &mut data).ok()?;
    } else {
        let n = key.open_in_place(nonce, aead::Aad::from(more), &mut data).ok()?.len();
        data.truncate(n);
    }
    Some(data)
}

struct Length(usize);
impl hkdf::KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}

/// PBKDF2 when there are turns, else HKDF.
pub fn derive(kind: u32, key: &[u8], salt: &[u8], info: &[u8], turns: u32, len: usize) -> Option<Vec<u8>> {
    let mut out = vec![0; len];
    match NonZeroU32::new(turns) {
        Some(turns) => {
            let how = pick(kind, [pbkdf2::PBKDF2_HMAC_SHA1, pbkdf2::PBKDF2_HMAC_SHA256, pbkdf2::PBKDF2_HMAC_SHA384, pbkdf2::PBKDF2_HMAC_SHA512]);
            pbkdf2::derive(how, turns, salt, key, &mut out);
        }
        None => {
            let how = pick(kind, [hkdf::HKDF_SHA1_FOR_LEGACY_USE_ONLY, hkdf::HKDF_SHA256, hkdf::HKDF_SHA384, hkdf::HKDF_SHA512]);
            hkdf::Salt::new(how, salt).extract(key).expand(&[info], Length(len)).ok()?.fill(&mut out).ok()?;
        }
    }
    Some(out)
}
