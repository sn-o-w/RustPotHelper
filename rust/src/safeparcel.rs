//! SafeParcel encoders for the few parcelables that cross the binder, written the way microG
//! (and Google Play services) write them, plus the small reader that is needed to find
//! `GetServiceRequest.serviceId`.
//!
//! Wire format recap (all values are 32-bit parcel words):
//!
//! * object:    `0xFFFF4F45`, byte length, fields
//! * scalar:    `size << 16 | field id`, value
//! * variable:  `0xFFFF0000 | field id`, byte length, payload

use alloc::vec::Vec;

const OBJECT_MAGIC: i32 = 20293; // 0x4F45
const LONG_HEADER: u32 = 0xFFFF_0000;

#[derive(Default)]
struct Words(Vec<i32>);

impl Words {
    fn int(&mut self, v: i32) {
        self.0.push(v);
    }

    /// `Parcel.writeLong`: two words, least significant first.
    fn long(&mut self, v: i64) {
        self.0.push(v as i32);
        self.0.push((v >> 32) as i32);
    }

    fn padded_bytes(&mut self, b: &[u8]) {
        for chunk in b.chunks(4) {
            let mut w = [0u8; 4];
            w[..chunk.len()].copy_from_slice(chunk);
            self.0.push(i32::from_le_bytes(w));
        }
    }

    /// `Parcel.writeString`: UTF-16 code unit count, the units and a NUL, padded to 4 bytes.
    fn string(&mut self, s: &str) {
        let mut raw = Vec::with_capacity(s.len() * 2 + 2);
        let mut count = 0;
        for unit in s.encode_utf16() {
            raw.extend_from_slice(&unit.to_le_bytes());
            count += 1;
        }
        raw.extend_from_slice(&[0, 0]);
        self.int(count);
        self.padded_bytes(&raw);
    }

    /// `Parcel.writeByteArray`: length, then the bytes padded to 4.
    fn byte_array(&mut self, b: &[u8]) {
        self.int(b.len() as i32);
        self.padded_bytes(b);
    }

    fn byte_len(&self) -> i32 {
        (self.0.len() * 4) as i32
    }
}

fn scalar_int(out: &mut Words, id: i32, v: i32) {
    out.int(4 << 16 | id);
    out.int(v);
}

fn scalar_long(out: &mut Words, id: i32, v: i64) {
    out.int(8 << 16 | id);
    out.long(v);
}

fn variable(out: &mut Words, id: i32, payload: &Words) {
    out.int((LONG_HEADER | id as u32) as i32);
    out.int(payload.byte_len());
    out.0.extend_from_slice(&payload.0);
}

fn object(content: &Words) -> Words {
    let mut out = Words::default();
    variable(&mut out, OBJECT_MAGIC, content);
    out
}

/// `Status.SUCCESS`: a SafeParcelable without any field.
pub fn status_success() -> Vec<i32> {
    object(&Words::default()).0
}

/// `ConnectionInfo` advertising the single feature `PO_TOKENS` (version 1).
pub fn connection_info_po_tokens() -> Vec<i32> {
    // Feature { 1: name, 2: oldVersion = -1, 3: version = 1, 4: fullyRolledOut = false }
    let mut name = Words::default();
    name.string("PO_TOKENS");
    let mut feature_fields = Words::default();
    variable(&mut feature_fields, 1, &name);
    scalar_int(&mut feature_fields, 2, -1);
    scalar_long(&mut feature_fields, 3, 1);
    scalar_int(&mut feature_fields, 4, 0);
    let feature = object(&feature_fields);

    // Feature[]: element count, then per element its byte size followed by the element.
    let mut features = Words::default();
    features.int(1);
    features.int(feature.byte_len());
    features.0.extend_from_slice(&feature.0);

    // ConnectionInfo { 2: features, 3: unknown3 = 0 }; the null `params` bundle is not written.
    let mut fields = Words::default();
    variable(&mut fields, 2, &features);
    scalar_int(&mut fields, 3, 0);
    object(&fields).0
}

/// `PoToken { 1: data }`
pub fn po_token(data: &[u8]) -> Vec<i32> {
    let mut payload = Words::default();
    payload.byte_array(data);
    let mut fields = Words::default();
    variable(&mut fields, 1, &payload);
    object(&fields).0
}

/// Minimal view of a Java `Parcel` that is needed to read a SafeParcel header.
pub trait ParcelReader {
    type Error;
    fn data_position(&mut self) -> Result<i32, Self::Error>;
    fn data_size(&mut self) -> Result<i32, Self::Error>;
    fn set_data_position(&mut self, pos: i32) -> Result<(), Self::Error>;
    fn read_int(&mut self) -> Result<i32, Self::Error>;
}

fn read_header<R: ParcelReader>(r: &mut R) -> Result<(i32, i32), R::Error> {
    let header = r.read_int()? as u32;
    let id = (header & 0xFFFF) as i32;
    let size = if header >> 16 == 0xFFFF {
        r.read_int()?
    } else {
        (header >> 16) as i32
    };
    Ok((id, size))
}

/// Reads `GetServiceRequest.serviceId` (field 2) and leaves the parcel right after the object.
///
/// Returns `Ok(None)` when the data is not a well formed SafeParcel object and `Ok(Some(-1))`
/// (the default of the original class) when the field is absent.
pub fn read_service_id<R: ParcelReader>(r: &mut R) -> Result<Option<i32>, R::Error> {
    let (magic, length) = read_header(r)?;
    if magic != OBJECT_MAGIC || length < 0 {
        return Ok(None);
    }
    let start = r.data_position()?;
    // A length that points past the parcel would otherwise make the loop below spin.
    let end = match start.checked_add(length) {
        Some(end) if end <= r.data_size()? => end,
        _ => return Ok(None),
    };
    let mut service_id = -1;
    let mut pos = start;
    while pos < end {
        let (id, size) = read_header(r)?;
        let body = r.data_position()?;
        if size < 0 {
            return Ok(None);
        }
        if id == 2 {
            if size != 4 {
                return Ok(None);
            }
            service_id = r.read_int()?;
        }
        pos = match body.checked_add(size) {
            Some(p) if p <= end => p,
            _ => return Ok(None),
        };
        r.set_data_position(pos)?;
    }
    r.set_data_position(end)?;
    Ok(Some(service_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mock {
        words: Vec<i32>,
        pos: usize, // in bytes
    }

    impl ParcelReader for Mock {
        type Error = ();
        fn data_position(&mut self) -> Result<i32, ()> {
            Ok(self.pos as i32)
        }
        fn data_size(&mut self) -> Result<i32, ()> {
            Ok((self.words.len() * 4) as i32)
        }
        fn set_data_position(&mut self, pos: i32) -> Result<(), ()> {
            self.pos = pos as usize;
            Ok(())
        }
        fn read_int(&mut self) -> Result<i32, ()> {
            let w = *self.words.get(self.pos / 4).ok_or(())?;
            self.pos += 4;
            Ok(w)
        }
    }

    #[test]
    fn status_is_an_empty_object() {
        assert_eq!(status_success(), [0xFFFF_4F45u32 as i32, 0]);
    }

    #[test]
    fn po_token_layout() {
        // payload: len(1 word) + 5 bytes padded to 2 words = 3 words, field = 2 + 3 words
        let w = po_token(&[1, 2, 3, 4, 5]);
        assert_eq!(w[0] as u32, 0xFFFF_4F45);
        assert_eq!(w[1], 20); // 5 words after the object header
        assert_eq!(w[2] as u32, 0xFFFF_0001);
        assert_eq!(w[3], 12);
        assert_eq!(w[4], 5);
        assert_eq!(w[5], 0x0403_0201);
        assert_eq!(w[6], 0x0000_0005);
        assert_eq!(w.len(), 7);
    }

    #[test]
    fn connection_info_layout() {
        let w = connection_info_po_tokens();
        // Walk it with the same reader logic the client uses.
        assert_eq!(w[0] as u32, 0xFFFF_4F45);
        assert_eq!(w[1] as usize, (w.len() - 2) * 4);
        assert_eq!(w[2] as u32, 0xFFFF_0002); // features
        let features_len = w[3] as usize;
        assert_eq!(w[4], 1); // one element
        let feature_len = w[5] as usize;
        assert_eq!(features_len, 4 + 4 + feature_len);
        // Feature object
        assert_eq!(w[6] as u32, 0xFFFF_4F45);
        assert_eq!(w[7] as usize, feature_len - 8);
        assert_eq!(w[8] as u32, 0xFFFF_0001); // name
        assert_eq!(w[9], 24); // len word + (9 + 1) UTF-16 units = 4 + 20 bytes
        assert_eq!(w[10], 9);
        let name: Vec<u16> = (0..9)
            .map(|i| {
                let word = w[11 + i / 2] as u32;
                (word >> (16 * (i % 2))) as u16
            })
            .collect();
        assert_eq!(String::from_utf16(&name).unwrap(), "PO_TOKENS");
        assert_eq!((w[11 + 4] as u32) >> 16, 0); // NUL terminator in the upper half
        // after the name field: oldVersion, version, fullyRolledOut
        let after = 8 + 2 + 6; // header words + name field words
        assert_eq!(w[after] as u32, 4 << 16 | 2);
        assert_eq!(w[after + 1], -1);
        assert_eq!(w[after + 2] as u32, 8 << 16 | 3);
        assert_eq!((w[after + 3], w[after + 4]), (1, 0));
        assert_eq!(w[after + 5] as u32, 4 << 16 | 4);
        assert_eq!(w[after + 6], 0);
        // unknown3 follows the features field
        let tail = 4 + features_len / 4;
        assert_eq!(w[tail] as u32, 4 << 16 | 3);
        assert_eq!(w[tail + 1], 0);
        assert_eq!(w.len(), tail + 2);
    }

    fn request(service_id: Option<i32>, extra: bool) -> Vec<i32> {
        let mut f = Words::default();
        scalar_int(&mut f, 1, 6);
        if let Some(id) = service_id {
            scalar_int(&mut f, 2, id);
        }
        scalar_int(&mut f, 3, 240959000);
        let mut pkg = Words::default();
        pkg.string("com.google.android.youtube");
        variable(&mut f, 4, &pkg);
        if extra {
            scalar_long(&mut f, 9, 7);
            scalar_int(&mut f, 12, 1);
        }
        object(&f).0
    }

    #[test]
    fn reads_service_id() {
        for (id, extra) in [(Some(285), false), (Some(285), true), (Some(-1), true), (None, true)] {
            let mut words = request(id, extra);
            let total = words.len();
            words.push(0x1234); // data that follows the object in the parcel
            let mut m = Mock { words, pos: 0 };
            let got = read_service_id(&mut m).unwrap();
            assert_eq!(got, Some(id.unwrap_or(-1)));
            assert_eq!(m.pos, total * 4, "parcel must end up after the object");
        }
    }

    #[test]
    fn rejects_garbage() {
        let mut m = Mock { words: vec![1234, 0], pos: 0 };
        assert_eq!(read_service_id(&mut m).unwrap(), None);
        // length that runs past the end
        let mut w = request(Some(285), false);
        w[1] += 400;
        let mut m = Mock { words: w, pos: 0 };
        assert_eq!(read_service_id(&mut m).unwrap(), None);
    }
}
