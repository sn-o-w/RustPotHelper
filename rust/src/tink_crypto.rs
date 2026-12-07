use crate::proto::{parse_first_key_from_keyset, ProtoError};
use aes_gcm::{
    aead::{AeadInPlace, KeyInit, OsRng},
    AeadCore, Aes128Gcm, Aes256Gcm, Nonce,
};

#[derive(Debug)]
pub enum CryptoError {
    Proto(ProtoError),
    UnsupportedKeySize(usize),
    EncryptFailed,
}

impl From<ProtoError> for CryptoError {
    fn from(value: ProtoError) -> Self {
        Self::Proto(value)
    }
}

/// Identical to PoTokenServiceImpl.encrypt() in PotHelper-main:
/// [0x01, key_id_be (4B)] (if key_id != null) || iv (12B) || ciphertext || tag (16B)
pub fn encrypt_tink_gcm(raw_keyset: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let extracted = parse_first_key_from_keyset(raw_keyset)?;
    let prefix_len = if extracted.key_id.is_some() { 5 } else { 0 };
    let total_len = prefix_len + 12 + plaintext.len() + 16;

    let mut out = Vec::with_capacity(total_len);
    if let Some(key_id) = extracted.key_id {
        out.push(0x01);
        out.extend_from_slice(&key_id.to_be_bytes());
    }

    let iv = Aes128Gcm::generate_nonce(&mut OsRng);
    out.extend_from_slice(iv.as_slice());

    let ct_start = out.len();
    out.extend_from_slice(plaintext);

    let nonce = Nonce::from_slice(iv.as_slice());
    let tag = match extracted.key_bytes.len() {
        16 => {
            let cipher = Aes128Gcm::new_from_slice(extracted.key_bytes)
                .map_err(|_| CryptoError::UnsupportedKeySize(16))?;
            cipher
                .encrypt_in_place_detached(nonce, b"", &mut out[ct_start..])
                .map_err(|_| CryptoError::EncryptFailed)?
        }
        32 => {
            let cipher = Aes256Gcm::new_from_slice(extracted.key_bytes)
                .map_err(|_| CryptoError::UnsupportedKeySize(32))?;
            cipher
                .encrypt_in_place_detached(nonce, b"", &mut out[ct_start..])
                .map_err(|_| CryptoError::EncryptFailed)?
        }
        len => return Err(CryptoError::UnsupportedKeySize(len)),
    };

    out.extend_from_slice(tag.as_slice());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes_gcm::aead::Aead;

    #[test]
    fn roundtrip_aes_128_gcm_tink_envelope() {
        let key_bytes = [0x42u8; 16];
        let mut cipher_key = vec![0x08, 0x00, 0x1A, 16];
        cipher_key.extend_from_slice(&key_bytes);
        let mut key_data = vec![0x12, cipher_key.len() as u8];
        key_data.extend_from_slice(&cipher_key);
        let mut key = vec![0x0A, key_data.len() as u8];
        key.extend_from_slice(&key_data);
        key.extend_from_slice(&[0x18, 0x07]); // keyId = 7
        let mut keyset = vec![0x12, key.len() as u8];
        keyset.extend_from_slice(&key);

        let plaintext = b"morphe-pot-payload";
        let encrypted = encrypt_tink_gcm(&keyset, plaintext).unwrap();

        assert_eq!(encrypted.len(), 5 + 12 + plaintext.len() + 16);
        assert_eq!(&encrypted[0..5], &[0x01, 0, 0, 0, 7]);

        let cipher = Aes128Gcm::new_from_slice(&key_bytes).unwrap();
        let decrypted = cipher
            .decrypt(Nonce::from_slice(&encrypted[5..17]), &encrypted[17..])
            .unwrap();
        assert_eq!(decrypted, plaintext);
    }
}