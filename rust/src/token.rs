//! PoToken minting.
//!
//! This module replaces two things of the original PotHelper at once:
//!
//! * `libpot.so` (`mintMorpheIntegrityTokens`), a nanopb based native library. All it does is
//!   serialise a fixed-layout `Descriptor` message and hand back constant blobs, so it is
//!   re-implemented here byte for byte (see `tools/` for the emulator based proof).
//! * `PoTokenServiceImpl` (Java), which encrypts the descriptor with AES-128-GCM and wraps the
//!   result in the `PoTokenResult` protobuf.

use alloc::vec::Vec;
use aes_gcm::aead::{AeadInOut, KeyInit};
use aes_gcm::{Aes128Gcm, Key, Nonce};

use crate::once::Once;
use crate::consts::{DESCRIPTOR_F4, DESCRIPTOR_F5, KEY, KEY_ID, PACKAGE, TOKEN_DATA};
use crate::proto::put_len_field;

/// The native library copies at most this many bytes of the request into the descriptor.
pub const MAX_INPUT: usize = 768;

/// Serialises the `Descriptor` message exactly like the original native code:
///
/// ```text
/// 2: bytes   request from the client (at most 768 bytes, omitted when empty)
/// 3: string  "com.google.android.youtube"
/// 4: bytes   fixed 32 byte constant
/// 5: bytes   fixed 85 byte blob
/// ```
pub fn encode_descriptor(request: &[u8]) -> Vec<u8> {
    let request = &request[..request.len().min(MAX_INPUT)];
    let mut out = Vec::with_capacity(request.len() + 160);
    // Proto3 singular semantics of nanopb: an empty bytes field is not written.
    if !request.is_empty() {
        put_len_field(&mut out, 2, request);
    }
    put_len_field(&mut out, 3, PACKAGE.as_bytes());
    put_len_field(&mut out, 4, &DESCRIPTOR_F4);
    put_len_field(&mut out, 5, &DESCRIPTOR_F5);
    out
}

fn cipher() -> &'static Aes128Gcm {
    // Key schedule and GHASH table are computed once per process.
    static CIPHER: Once<Aes128Gcm> = Once::new();
    CIPHER.get_or_init(|| Aes128Gcm::new(&Key::<Aes128Gcm>::from(KEY)))
}

/// Tink style `[0x01][key id, big endian][iv][ciphertext][tag]`, with a caller supplied IV.
pub fn encrypt_with_iv(data: &[u8], iv: &[u8; 12]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(5 + 12 + data.len() + 16);
    out.push(1);
    out.extend_from_slice(&KEY_ID.to_be_bytes());
    out.extend_from_slice(iv);
    let start = out.len();
    out.extend_from_slice(data);
    let tag = cipher()
        .encrypt_inout_detached(&Nonce::from(*iv), b"", (&mut out[start..]).into())
        .ok()?;
    out.extend_from_slice(&tag);
    Some(out)
}

/// `PoTokenResult { 1: IntegrityToken { 1: encrypted descriptor, 2: token data } }`
pub fn build_po_token_result_with_iv(request: &[u8], iv: &[u8; 12]) -> Vec<u8> {
    let encrypted = match encrypt_with_iv(&encode_descriptor(request), iv) {
        Some(e) => e,
        None => return Vec::new(),
    };
    let mut integrity_token = Vec::with_capacity(encrypted.len() + TOKEN_DATA.len() + 8);
    put_len_field(&mut integrity_token, 1, &encrypted);
    put_len_field(&mut integrity_token, 2, &TOKEN_DATA);

    let mut out = Vec::with_capacity(integrity_token.len() + 4);
    put_len_field(&mut out, 1, &integrity_token);
    out
}

/// Builds the serialized `PoTokenResult` for a client request.
///
/// Like the original it returns an empty array when something goes wrong.
pub fn build_po_token_result(request: &[u8]) -> Vec<u8> {
    let mut iv = [0u8; 12];
    if getrandom::fill(&mut iv).is_err() {
        crate::log::error("no random bytes available");
        return Vec::new();
    }
    build_po_token_result_with_iv(request, &iv)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::consts::KEYSET;

    /// Reads the single varint-or-length-delimited layout of the embedded Tink keyset.
    fn varint(buf: &[u8], pos: &mut usize) -> u64 {
        let (mut v, mut s) = (0u64, 0);
        loop {
            let b = buf[*pos];
            *pos += 1;
            v |= u64::from(b & 0x7f) << s;
            if b & 0x80 == 0 {
                return v;
            }
            s += 7;
        }
    }

    /// Returns (varint fields, length-delimited fields) of one message level.
    fn fields(buf: &[u8]) -> Vec<(u64, Result<u64, Vec<u8>>)> {
        let mut pos = 0;
        let mut out = Vec::new();
        while pos < buf.len() {
            let tag = varint(buf, &mut pos);
            match tag & 7 {
                0 => out.push((tag >> 3, Ok(varint(buf, &mut pos)))),
                2 => {
                    let len = varint(buf, &mut pos) as usize;
                    out.push((tag >> 3, Err(buf[pos..pos + len].to_vec())));
                    pos += len;
                }
                w => panic!("unexpected wire type {w}"),
            }
        }
        out
    }

    #[test]
    fn embedded_key_matches_embedded_keyset() {
        // KeySet.key(2) -> Key.data(1) -> KeyData.value(2) -> CipherKey.value(3) is the AES key,
        // Key.keyId(3) is the key id: the same walk the Java KeySet parser did.
        let key_msg = fields(&KEYSET).into_iter().find(|f| f.0 == 2).unwrap().1.unwrap_err();
        let key_fields = fields(&key_msg);
        let key_id = key_fields.iter().find(|f| f.0 == 3).unwrap().1.clone().unwrap();
        let key_data = key_fields.iter().find(|f| f.0 == 1).unwrap().1.clone().unwrap_err();
        let cipher_key = fields(&key_data).into_iter().find(|f| f.0 == 2).unwrap().1.unwrap_err();
        let aes = fields(&cipher_key).into_iter().find(|f| f.0 == 3).unwrap().1.unwrap_err();
        assert_eq!(key_id, u64::from(KEY_ID));
        assert_eq!(aes, KEY);
    }

    #[test]
    fn descriptor_truncates_and_omits_empty() {
        assert_eq!(encode_descriptor(&[]).len(), 149);
        assert_eq!(encode_descriptor(&[7]).len(), 152);
        assert_eq!(encode_descriptor(&[7; 768]).len(), 920);
        assert_eq!(encode_descriptor(&[7; 5000]), encode_descriptor(&[7; 768]));
    }

    #[test]
    fn result_has_expected_shape() {
        let r = build_po_token_result(&[1, 2, 3]);
        // PoTokenResult.1 = IntegrityToken
        let outer = fields(&r);
        assert_eq!(outer.len(), 1);
        let token = fields(outer[0].1.as_ref().unwrap_err());
        assert_eq!(token.len(), 2);
        let encrypted = token[0].1.as_ref().unwrap_err();
        assert_eq!(token[1].1.as_ref().unwrap_err(), &TOKEN_DATA);
        // 1 + 4 + 12 + descriptor + 16
        assert_eq!(encrypted.len(), 33 + encode_descriptor(&[1, 2, 3]).len());
        assert_eq!(&encrypted[..5], &[1, 0x7a, 0x64, 0xe6, 0xed][..]);
    }

    #[test]
    fn ivs_are_random() {
        assert_ne!(build_po_token_result(b"x"), build_po_token_result(b"x"));
    }
}
