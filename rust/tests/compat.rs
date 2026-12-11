//! Compatibility with the original PotHelper, byte for byte.
//!
//! The vectors come from running the original `libpot.so` in an emulator and the original Java
//! classes on a JVM (see tools/gen_test_vectors.py).

mod data;

use pot_helper::token::{build_po_token_result_with_iv, encode_descriptor};

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

#[test]
fn descriptor_matches_original_native_library() {
    for &(n, descriptor, _) in data::VECTORS {
        assert_eq!(encode_descriptor(&data::request(n)), unhex(descriptor), "request of {n} bytes");
    }
}

#[test]
fn po_token_result_matches_original_java() {
    for &(n, _, result) in data::VECTORS {
        let got = build_po_token_result_with_iv(&data::request(n), &data::IV);
        assert_eq!(got, unhex(result), "request of {n} bytes");
    }
}
