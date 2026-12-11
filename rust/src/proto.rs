//! Minimal protobuf wire-format writer: varints and length-delimited fields.
//!
//! That is all the PoToken result needs, so no protobuf runtime is linked in.

use alloc::vec::Vec;

/// Appends `v` as a base-128 varint.
pub fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// Appends `data` as length-delimited field number `field` (wire type 2).
pub fn put_len_field(out: &mut Vec<u8>, field: u32, data: &[u8]) {
    put_varint(out, u64::from(field) << 3 | 2);
    put_varint(out, data.len() as u64);
    out.extend_from_slice(data);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varints() {
        let enc = |v| {
            let mut o = Vec::new();
            put_varint(&mut o, v);
            o
        };
        assert_eq!(enc(0), [0x00]);
        assert_eq!(enc(127), [0x7f]);
        assert_eq!(enc(128), [0x80, 0x01]);
        assert_eq!(enc(768), [0x80, 0x06]);
        assert_eq!(enc(300), [0xac, 0x02]);
    }

    #[test]
    fn len_field() {
        let mut o = Vec::new();
        put_len_field(&mut o, 2, b"ab");
        assert_eq!(o, [0x12, 0x02, b'a', b'b']);
    }
}
