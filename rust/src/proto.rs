#[derive(Debug, PartialEq, Eq)]
pub enum ProtoError {
    UnexpectedEof,
    MalformedVarint,
    InvalidLength,
    UnsupportedWireType(u8),
    MissingKey,
}

pub struct ProtoReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ProtoReader<'a> {
    #[inline]
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    #[inline]
    pub fn has_next(&self) -> bool {
        self.pos < self.data.len()
    }

    pub fn read_varint(&mut self) -> Result<u64, ProtoError> {
        let mut result: u64 = 0;
        let mut shift: u32 = 0;
        loop {
            if self.pos >= self.data.len() {
                return Err(ProtoError::UnexpectedEof);
            }
            let b = self.data[self.pos];
            self.pos += 1;
            result |= ((b & 0x7F) as u64) << shift;
            if (b & 0x80) == 0 {
                return Ok(result);
            }
            shift += 7;
            if shift >= 64 {
                return Err(ProtoError::MalformedVarint);
            }
        }
    }

    #[inline]
    pub fn read_tag(&mut self) -> Result<(u32, u8), ProtoError> {
        let tag = self.read_varint()? as u32;
        Ok((tag >> 3, (tag & 0x07) as u8))
    }

    pub fn read_bytes(&mut self) -> Result<&'a [u8], ProtoError> {
        let len = self.read_varint()? as usize;
        let end = self.pos.checked_add(len).ok_or(ProtoError::InvalidLength)?;
        if end > self.data.len() {
            return Err(ProtoError::InvalidLength);
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    pub fn skip_field(&mut self, wire_type: u8) -> Result<(), ProtoError> {
        match wire_type {
            0 => {
                self.read_varint()?;
                Ok(())
            }
            1 => self.skip_bytes(8),
            2 => {
                let len = self.read_varint()? as usize;
                self.skip_bytes(len)
            }
            5 => self.skip_bytes(4),
            other => Err(ProtoError::UnsupportedWireType(other)),
        }
    }

    #[inline]
    fn skip_bytes(&mut self, n: usize) -> Result<(), ProtoError> {
        let end = self.pos.checked_add(n).ok_or(ProtoError::InvalidLength)?;
        if end > self.data.len() {
            return Err(ProtoError::InvalidLength);
        }
        self.pos = end;
        Ok(())
    }
}

pub struct ExtractedKey<'a> {
    pub key_id: Option<i32>,
    pub key_bytes: &'a [u8],
}

/// Wire layout identical to the Java classes in PotHelper-main:
/// KeySet { 2: repeated Key }
/// Key { 1: KeyData, 3: int32 keyId }
/// KeyData { 2: CipherKey }
/// CipherKey { 1: int32 key, 3: bytes value }
pub fn parse_first_key_from_keyset(raw_keyset: &[u8]) -> Result<ExtractedKey<'_>, ProtoError> {
    let mut r = ProtoReader::new(raw_keyset);
    while r.has_next() {
        let (field, wire) = r.read_tag()?;
        if field == 2 && wire == 2 {
            let key_buf = r.read_bytes()?;
            return parse_key(key_buf);
        } else {
            r.skip_field(wire)?;
        }
    }
    Err(ProtoError::MissingKey)
}

fn parse_key(buf: &[u8]) -> Result<ExtractedKey<'_>, ProtoError> {
    let mut r = ProtoReader::new(buf);
    let mut key_id: Option<i32> = None;
    let mut key_bytes: Option<&[u8]> = None;

    while r.has_next() {
        let (field, wire) = r.read_tag()?;
        match (field, wire) {
            (1, 2) => key_bytes = parse_key_data(r.read_bytes()?)?,
            (3, 0) => key_id = Some(r.read_varint()? as i32),
            _ => r.skip_field(wire)?,
        }
    }

    Ok(ExtractedKey {
        key_id,
        key_bytes: key_bytes.ok_or(ProtoError::MissingKey)?,
    })
}

fn parse_key_data(buf: &[u8]) -> Result<Option<&[u8]>, ProtoError> {
    let mut r = ProtoReader::new(buf);
    while r.has_next() {
        let (field, wire) = r.read_tag()?;
        if field == 2 && wire == 2 {
            return parse_cipher_key(r.read_bytes()?);
        } else {
            r.skip_field(wire)?;
        }
    }
    Ok(None)
}

fn parse_cipher_key(buf: &[u8]) -> Result<Option<&[u8]>, ProtoError> {
    let mut r = ProtoReader::new(buf);
    while r.has_next() {
        let (field, wire) = r.read_tag()?;
        if field == 3 && wire == 2 {
            return Ok(Some(r.read_bytes()?));
        } else {
            r.skip_field(wire)?;
        }
    }
    Ok(None)
}

#[inline]
fn write_varint(out: &mut Vec<u8>, mut val: u64) {
    loop {
        if (val & !0x7F) == 0 {
            out.push(val as u8);
            return;
        }
        out.push(((val & 0x7F) | 0x80) as u8);
        val >>= 7;
    }
}

#[inline]
fn varint_len(mut val: u64) -> usize {
    let mut len = 1;
    while (val & !0x7F) != 0 {
        val >>= 7;
        len += 1;
    }
    len
}

/// PoTokenResult { 1: IntegrityToken { 1: encrypt_data, 2: token_data } }
pub fn encode_potoken_result(encrypt_data: &[u8], token_data: &[u8]) -> Vec<u8> {
    let inner_len = 1
        + varint_len(encrypt_data.len() as u64)
        + encrypt_data.len()
        + 1
        + varint_len(token_data.len() as u64)
        + token_data.len();
    let total_len = 1 + varint_len(inner_len as u64) + inner_len;

    let mut out = Vec::with_capacity(total_len);
    out.push(0x0A); // PoTokenResult.integrityToken (field 1, wire 2)
    write_varint(&mut out, inner_len as u64);
    out.push(0x0A); // IntegrityToken.encryptData (field 1, wire 2)
    write_varint(&mut out, encrypt_data.len() as u64);
    out.extend_from_slice(encrypt_data);
    out.push(0x12); // IntegrityToken.tokenData (field 2, wire 2)
    write_varint(&mut out, token_data.len() as u64);
    out.extend_from_slice(token_data);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tink_keyset_and_encodes_potoken_result() {
        // CipherKey { key: 0, value: [0x11; 16] }
        let mut cipher_key = vec![0x08, 0x00, 0x1A, 16];
        cipher_key.extend_from_slice(&[0x11; 16]);
        // KeyData { value: cipher_key }
        let mut key_data = vec![0x12, cipher_key.len() as u8];
        key_data.extend_from_slice(&cipher_key);
        // Key { data: key_data, keyId: 42 }
        let mut key = vec![0x0A, key_data.len() as u8];
        key.extend_from_slice(&key_data);
        key.extend_from_slice(&[0x18, 42]);
        // KeySet { keyList: [key] }
        let mut keyset = vec![0x12, key.len() as u8];
        keyset.extend_from_slice(&key);

        let parsed = parse_first_key_from_keyset(&keyset).unwrap();
        assert_eq!(parsed.key_id, Some(42));
        assert_eq!(parsed.key_bytes, &[0x11; 16]);

        let encoded = encode_potoken_result(&[1, 2, 3], &[4, 5]);
        // PoTokenResult: 0A 09 (IntegrityToken: 0A 03 01 02 03 | 12 02 04 05)
        assert_eq!(encoded, vec![0x0A, 0x09, 0x0A, 0x03, 1, 2, 3, 0x12, 0x02, 4, 5]);
    }
}