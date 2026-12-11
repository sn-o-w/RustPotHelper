//! The GMS binder protocol of PotHelper, independent of JNI.
//!
//! [`dispatch`] implements what the Java `IGmsServiceBroker.Stub` and `IPoTokensService.Stub` of
//! the original did, on top of a [`Host`]: the few parcel and binder operations that are needed.
//! `android.rs` implements `Host` with JNI, the tests below with an in-memory parcel.
//!
//! Transaction codes are `IBinder.FIRST_CALL_TRANSACTION` (1) plus the AIDL ids of the original
//! interfaces; the callbacks to the client are two-way, exactly like the generated AIDL proxies.

use alloc::vec::Vec;

use crate::safeparcel::{self, ParcelReader};
use crate::token;

/// Which of the two Java `NativeBinder` instances received the transaction.
pub const KIND_BROKER: i32 = 0;
pub const KIND_PO_TOKENS: i32 = 1;

// IGmsServiceBroker
const BROKER_GET_SERVICE: i32 = 46;
const BROKER_VALIDATE_ACCOUNT: i32 = 47;
// IPoTokensService
const PO_TOKENS_RESPONSE_STATUS: i32 = 2;
const PO_TOKENS_RESPONSE_STATUS_TOKEN: i32 = 3;
// Callbacks implemented by the client
const CALLBACKS_POST_INIT_WITH_CONNECTION_INFO: i32 = 3;
const TOKEN_CALLBACKS_RESPONSE_TOKEN: i32 = 2;
const STATUS_CALLBACK_ON_RESULT: i32 = 1;

/// Service ids that the original accepted (285 is PoTokens, -1 is "not set").
const SERVICE_PO_TOKENS: i32 = 285;
const SERVICE_UNSET: i32 = -1;

/// Interface descriptors, in the order of [`Descriptor`].
pub const DESCRIPTORS: [&str; 5] = [
    "com.google.android.gms.common.internal.IGmsServiceBroker",
    "com.google.android.gms.potokens.internal.IPoTokensService",
    "com.google.android.gms.common.internal.IGmsCallbacks",
    "com.google.android.gms.potokens.internal.ITokenCallbacks",
    "com.google.android.gms.common.api.internal.IStatusCallback",
];

#[derive(Clone, Copy)]
pub enum Descriptor {
    Broker,
    PoTokens,
    Callbacks,
    TokenCallbacks,
    StatusCallback,
}

/// Exceptions that are thrown back to the caller, like the original did.
#[derive(Clone, Copy)]
pub enum Exc {
    NullPointer,
    IllegalArgument,
}

/// One value written into a callback parcel.
#[derive(Clone, Copy)]
pub enum Arg<'a> {
    Int(i32),
    /// Raw parcel words (a SafeParcel object).
    Words(&'a [i32]),
    /// The `IPoTokensService` binder that is handed to the client.
    PoTokensBinder,
}

/// The parcel and binder operations the protocol needs.
pub trait Host {
    /// A `Parcel` (cheap to copy: a JNI reference or a test index).
    type Parcel: Copy;
    /// An `IBinder` received from the client.
    type Binder: Copy;
    type Error;

    fn enforce_interface(&mut self, parcel: Self::Parcel, descriptor: Descriptor) -> Result<(), Self::Error>;
    fn read_strong_binder(&mut self, parcel: Self::Parcel) -> Result<Option<Self::Binder>, Self::Error>;
    fn read_int(&mut self, parcel: Self::Parcel) -> Result<i32, Self::Error>;
    fn data_position(&mut self, parcel: Self::Parcel) -> Result<i32, Self::Error>;
    fn data_size(&mut self, parcel: Self::Parcel) -> Result<i32, Self::Error>;
    fn set_data_position(&mut self, parcel: Self::Parcel, pos: i32) -> Result<(), Self::Error>;
    fn create_byte_array(&mut self, parcel: Self::Parcel) -> Result<Option<Vec<u8>>, Self::Error>;
    fn write_no_exception(&mut self, parcel: Self::Parcel) -> Result<(), Self::Error>;
    /// Calls `code` on the client binder: new parcel with the interface token and `args`,
    /// two-way transact, then `readException` on the reply.
    fn transact_remote(
        &mut self,
        remote: Self::Binder,
        code: i32,
        descriptor: Descriptor,
        args: &[Arg],
    ) -> Result<(), Self::Error>;
    /// Makes the transaction fail with an exception `text` (followed by `number` when given).
    fn throw(&mut self, exc: Exc, text: &str, number: Option<i32>) -> Result<(), Self::Error>;
}

/// Constant parcel contents, built once.
pub struct Constants {
    pub status: Vec<i32>,
    pub connection_info: Vec<i32>,
}

impl Constants {
    pub fn new() -> Self {
        Constants {
            status: safeparcel::status_success(),
            connection_info: safeparcel::connection_info_po_tokens(),
        }
    }
}

impl Default for Constants {
    fn default() -> Self {
        Self::new()
    }
}

/// Handles one transaction. `Ok(false)` means "not mine", so that `Binder.onTransact` can handle
/// generic codes (interface descriptor query and so on).
pub fn dispatch<H: Host>(
    host: &mut H,
    constants: &Constants,
    kind: i32,
    code: i32,
    data: H::Parcel,
    reply: H::Parcel,
) -> Result<bool, H::Error> {
    match (kind, code) {
        (KIND_BROKER, BROKER_GET_SERVICE) => get_service(host, constants, data, reply),
        (KIND_BROKER, BROKER_VALIDATE_ACCOUNT) => {
            host.enforce_interface(data, Descriptor::Broker)?;
            host.throw(Exc::IllegalArgument, "ValidateAccountRequest not supported", None)?;
            Ok(true)
        }
        (KIND_PO_TOKENS, PO_TOKENS_RESPONSE_STATUS) => response_status(host, constants, data, reply),
        (KIND_PO_TOKENS, PO_TOKENS_RESPONSE_STATUS_TOKEN) => response_status_token(host, constants, data, reply),
        _ => Ok(false),
    }
}

/// Lets `safeparcel::read_service_id` read from a host parcel.
struct Cursor<'a, H: Host> {
    host: &'a mut H,
    parcel: H::Parcel,
}

impl<H: Host> ParcelReader for Cursor<'_, H> {
    type Error = H::Error;

    fn data_position(&mut self) -> Result<i32, H::Error> {
        self.host.data_position(self.parcel)
    }

    fn data_size(&mut self) -> Result<i32, H::Error> {
        self.host.data_size(self.parcel)
    }

    fn set_data_position(&mut self, pos: i32) -> Result<(), H::Error> {
        self.host.set_data_position(self.parcel, pos)
    }

    fn read_int(&mut self) -> Result<i32, H::Error> {
        self.host.read_int(self.parcel)
    }
}

/// `IGmsServiceBroker.getService(IGmsCallbacks callback, GetServiceRequest request)`
fn get_service<H: Host>(host: &mut H, constants: &Constants, data: H::Parcel, reply: H::Parcel) -> Result<bool, H::Error> {
    host.enforce_interface(data, Descriptor::Broker)?;
    let callback = host.read_strong_binder(data)?;
    if host.read_int(data)? == 0 {
        host.throw(Exc::NullPointer, "GetServiceRequest is null", None)?;
        return Ok(true);
    }
    let service_id = safeparcel::read_service_id(&mut Cursor { host: &mut *host, parcel: data })?;
    let service_id = match service_id {
        Some(id) => id,
        None => {
            host.throw(Exc::IllegalArgument, "Malformed GetServiceRequest", None)?;
            return Ok(true);
        }
    };
    if service_id != SERVICE_PO_TOKENS && service_id != SERVICE_UNSET {
        host.throw(Exc::IllegalArgument, "Service not supported: ", Some(service_id))?;
        return Ok(true);
    }
    let callback = match callback {
        Some(c) => c,
        None => {
            host.throw(Exc::NullPointer, "IGmsCallbacks is null", None)?;
            return Ok(true);
        }
    };

    host.transact_remote(
        callback,
        CALLBACKS_POST_INIT_WITH_CONNECTION_INFO,
        Descriptor::Callbacks,
        &[
            Arg::Int(0), // statusCode
            Arg::PoTokensBinder,
            Arg::Int(1), // non-null ConnectionInfo
            Arg::Words(&constants.connection_info),
        ],
    )?;
    host.write_no_exception(reply)?;
    Ok(true)
}

/// `IPoTokensService.responseStatus(IStatusCallback callback, int code)`
fn response_status<H: Host>(host: &mut H, constants: &Constants, data: H::Parcel, reply: H::Parcel) -> Result<bool, H::Error> {
    host.enforce_interface(data, Descriptor::PoTokens)?;
    let callback = host.read_strong_binder(data)?;
    let _code = host.read_int(data)?;
    let callback = match callback {
        Some(c) => c,
        None => {
            host.throw(Exc::NullPointer, "IStatusCallback is null", None)?;
            return Ok(true);
        }
    };
    host.transact_remote(
        callback,
        STATUS_CALLBACK_ON_RESULT,
        Descriptor::StatusCallback,
        &[Arg::Int(1), Arg::Words(&constants.status)],
    )?;
    host.write_no_exception(reply)?;
    Ok(true)
}

/// `IPoTokensService.responseStatusToken(ITokenCallbacks callback, int i, byte[] request)`
fn response_status_token<H: Host>(host: &mut H, constants: &Constants, data: H::Parcel, reply: H::Parcel) -> Result<bool, H::Error> {
    host.enforce_interface(data, Descriptor::PoTokens)?;
    let callback = host.read_strong_binder(data)?;
    let _i = host.read_int(data)?;
    let request = host.create_byte_array(data)?;
    let callback = match callback {
        Some(c) => c,
        None => {
            host.throw(Exc::NullPointer, "ITokenCallbacks is null", None)?;
            return Ok(true);
        }
    };
    let result = safeparcel::po_token(&token::build_po_token_result(request.as_deref().unwrap_or(&[])));
    host.transact_remote(
        callback,
        TOKEN_CALLBACKS_RESPONSE_TOKEN,
        Descriptor::TokenCallbacks,
        &[
            Arg::Int(1),
            Arg::Words(&constants.status),
            Arg::Int(1),
            Arg::Words(&result),
        ],
    )?;
    host.write_no_exception(reply)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::consts::{KEY, TOKEN_DATA};
    use aes_gcm::aead::{AeadInOut, KeyInit};
    use aes_gcm::{Aes128Gcm, Key, Nonce, Tag};

    /// An in-memory parcel: raw words (read with a byte position, like Parcel), plus queues for
    /// the binder and byte array that the Java Parcel would deliver in order.
    #[derive(Default, Clone)]
    struct MockParcel {
        words: Vec<i32>,
        pos: usize,
        binders: Vec<Option<usize>>,
        byte_arrays: Vec<Option<Vec<u8>>>,
        no_exception: bool,
        interface: Option<usize>, // index of the descriptor that was enforced
    }

    #[derive(Debug, PartialEq, Clone)]
    enum Rec {
        Int(i32),
        Words(Vec<i32>),
        PoTokensBinder,
    }

    #[derive(Debug, PartialEq)]
    struct Call {
        remote: usize,
        code: i32,
        descriptor: usize,
        args: Vec<Rec>,
    }

    #[derive(Default)]
    struct Mock {
        parcels: Vec<MockParcel>,
        calls: Vec<Call>,
        thrown: Vec<(usize, String)>,
        fail_remote: bool,
    }

    impl Mock {
        fn parcel(&mut self, p: MockParcel) -> usize {
            self.parcels.push(p);
            self.parcels.len() - 1
        }
    }

    impl Host for Mock {
        type Parcel = usize;
        type Binder = usize;
        type Error = &'static str;

        fn enforce_interface(&mut self, p: usize, d: Descriptor) -> Result<(), &'static str> {
            self.parcels[p].interface = Some(d as usize);
            Ok(())
        }
        fn read_strong_binder(&mut self, p: usize) -> Result<Option<usize>, &'static str> {
            let q = &mut self.parcels[p].binders;
            Ok(if q.is_empty() { None } else { q.remove(0) })
        }
        fn read_int(&mut self, p: usize) -> Result<i32, &'static str> {
            let pc = &mut self.parcels[p];
            let w = pc.words.get(pc.pos / 4).copied().unwrap_or(0); // like Parcel: 0 past the end
            pc.pos += 4;
            Ok(w)
        }
        fn data_position(&mut self, p: usize) -> Result<i32, &'static str> {
            Ok(self.parcels[p].pos as i32)
        }
        fn data_size(&mut self, p: usize) -> Result<i32, &'static str> {
            Ok((self.parcels[p].words.len() * 4) as i32)
        }
        fn set_data_position(&mut self, p: usize, pos: i32) -> Result<(), &'static str> {
            self.parcels[p].pos = pos as usize;
            Ok(())
        }
        fn create_byte_array(&mut self, p: usize) -> Result<Option<Vec<u8>>, &'static str> {
            let q = &mut self.parcels[p].byte_arrays;
            Ok(if q.is_empty() { None } else { q.remove(0) })
        }
        fn write_no_exception(&mut self, p: usize) -> Result<(), &'static str> {
            self.parcels[p].no_exception = true;
            Ok(())
        }
        fn transact_remote(&mut self, remote: usize, code: i32, d: Descriptor, args: &[Arg]) -> Result<(), &'static str> {
            if self.fail_remote {
                return Err("remote failed");
            }
            self.calls.push(Call {
                remote,
                code,
                descriptor: d as usize,
                args: args
                    .iter()
                    .map(|a| match a {
                        Arg::Int(i) => Rec::Int(*i),
                        Arg::Words(w) => Rec::Words(w.to_vec()),
                        Arg::PoTokensBinder => Rec::PoTokensBinder,
                    })
                    .collect(),
            });
            Ok(())
        }
        fn throw(&mut self, exc: Exc, text: &str, number: Option<i32>) -> Result<(), &'static str> {
            let mut s = String::from(text);
            if let Some(n) = number {
                s.push_str(&n.to_string());
            }
            self.thrown.push((exc as usize, s));
            Ok(())
        }
    }

    // --- helpers that build what a real client would send ---------------------------------

    fn request_words(service_id: Option<i32>) -> Vec<i32> {
        // GetServiceRequest as a client writes it: version, serviceId, gmsVersion, package name.
        let mut body: Vec<i32> = vec![4 << 16 | 1, 6];
        if let Some(id) = service_id {
            body.extend([4 << 16 | 2, id]);
        }
        body.extend([4 << 16 | 3, 240_959_000]);
        let name = "com.google.android.youtube";
        let mut text: Vec<i32> = vec![name.len() as i32];
        let mut bytes: Vec<u8> = name.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        bytes.extend([0, 0]);
        while !bytes.len().is_multiple_of(4) {
            bytes.push(0);
        }
        text.extend(bytes.chunks(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]])));
        body.extend([0xFFFF_0004u32 as i32, (text.len() * 4) as i32]);
        body.extend(text);
        // The Parcel `readTypedObject` flag (read separately) is not part of the words.
        let mut obj = vec![0xFFFF_4F45u32 as i32, (body.len() * 4) as i32];
        obj.extend(body);
        obj
    }

    fn get_service_parcel(mock: &mut Mock, service_id: Option<i32>, callback: Option<usize>) -> usize {
        let mut words = vec![1]; // non-null request flag, read with read_int
        words.extend(request_words(service_id));
        mock.parcel(MockParcel { words, binders: vec![callback], ..Default::default() })
    }

    const CALLBACK: usize = 77;

    #[test]
    fn get_service_hands_out_the_po_tokens_binder() {
        for id in [Some(285), Some(-1), None] {
            let mut mock = Mock::default();
            let data = get_service_parcel(&mut mock, id, Some(CALLBACK));
            let reply = mock.parcel(MockParcel::default());
            let c = Constants::new();
            assert_eq!(dispatch(&mut mock, &c, KIND_BROKER, 46, data, reply), Ok(true));
            assert_eq!(mock.parcels[data].interface, Some(Descriptor::Broker as usize));
            assert!(mock.thrown.is_empty());
            assert!(mock.parcels[reply].no_exception);
            assert_eq!(
                mock.calls,
                vec![Call {
                    remote: CALLBACK,
                    code: 3,
                    descriptor: Descriptor::Callbacks as usize,
                    args: vec![
                        Rec::Int(0),
                        Rec::PoTokensBinder,
                        Rec::Int(1),
                        Rec::Words(c.connection_info.clone()),
                    ],
                }]
            );
        }
    }

    #[test]
    fn get_service_rejects_other_services_like_the_original() {
        let mut mock = Mock::default();
        let data = get_service_parcel(&mut mock, Some(113), Some(CALLBACK));
        let reply = mock.parcel(MockParcel::default());
        assert_eq!(dispatch(&mut mock, &Constants::new(), KIND_BROKER, 46, data, reply), Ok(true));
        assert_eq!(mock.thrown, vec![(Exc::IllegalArgument as usize, "Service not supported: 113".to_string())]);
        assert!(mock.calls.is_empty());
        assert!(!mock.parcels[reply].no_exception);
    }

    #[test]
    fn get_service_handles_bad_input() {
        // null request
        let mut mock = Mock::default();
        let data = mock.parcel(MockParcel { words: vec![0], binders: vec![Some(CALLBACK)], ..Default::default() });
        let reply = mock.parcel(MockParcel::default());
        assert_eq!(dispatch(&mut mock, &Constants::new(), KIND_BROKER, 46, data, reply), Ok(true));
        assert_eq!(mock.thrown[0].0, Exc::NullPointer as usize);

        // garbage instead of a SafeParcel
        let mut mock = Mock::default();
        let data = mock.parcel(MockParcel { words: vec![1, 1234, 0], binders: vec![Some(CALLBACK)], ..Default::default() });
        let reply = mock.parcel(MockParcel::default());
        assert_eq!(dispatch(&mut mock, &Constants::new(), KIND_BROKER, 46, data, reply), Ok(true));
        assert_eq!(mock.thrown, vec![(Exc::IllegalArgument as usize, "Malformed GetServiceRequest".to_string())]);

        // missing callback
        let mut mock = Mock::default();
        let data = get_service_parcel(&mut mock, Some(285), None);
        let reply = mock.parcel(MockParcel::default());
        assert_eq!(dispatch(&mut mock, &Constants::new(), KIND_BROKER, 46, data, reply), Ok(true));
        assert_eq!(mock.thrown[0].0, Exc::NullPointer as usize);
        assert!(mock.calls.is_empty());
    }

    #[test]
    fn remote_failures_propagate() {
        let mut mock = Mock { fail_remote: true, ..Default::default() };
        let data = get_service_parcel(&mut mock, Some(285), Some(CALLBACK));
        let reply = mock.parcel(MockParcel::default());
        assert_eq!(dispatch(&mut mock, &Constants::new(), KIND_BROKER, 46, data, reply), Err("remote failed"));
        assert!(!mock.parcels[reply].no_exception);
    }

    #[test]
    fn validate_account_is_not_supported() {
        let mut mock = Mock::default();
        let data = mock.parcel(MockParcel::default());
        let reply = mock.parcel(MockParcel::default());
        assert_eq!(dispatch(&mut mock, &Constants::new(), KIND_BROKER, 47, data, reply), Ok(true));
        assert_eq!(mock.thrown[0].1, "ValidateAccountRequest not supported");
    }

    #[test]
    fn response_status_answers_success() {
        let mut mock = Mock::default();
        let data = mock.parcel(MockParcel { words: vec![5], binders: vec![Some(CALLBACK)], ..Default::default() });
        let reply = mock.parcel(MockParcel::default());
        let c = Constants::new();
        assert_eq!(dispatch(&mut mock, &c, KIND_PO_TOKENS, 2, data, reply), Ok(true));
        assert_eq!(mock.parcels[data].interface, Some(Descriptor::PoTokens as usize));
        assert!(mock.parcels[reply].no_exception);
        assert_eq!(
            mock.calls,
            vec![Call {
                remote: CALLBACK,
                code: 1,
                descriptor: Descriptor::StatusCallback as usize,
                args: vec![Rec::Int(1), Rec::Words(c.status.clone())],
            }]
        );
    }

    /// Reads the byte array out of a `PoToken` SafeParcel.
    fn po_token_bytes(words: &[i32]) -> Vec<u8> {
        assert_eq!(words[0] as u32, 0xFFFF_4F45);
        assert_eq!(words[2] as u32, 0xFFFF_0001);
        let len = words[4] as usize;
        let raw: Vec<u8> = words[5..].iter().flat_map(|w| w.to_le_bytes()).collect();
        raw[..len].to_vec()
    }

    fn field(buf: &[u8], number: u8) -> Vec<u8> {
        // single-byte tags and one or two byte lengths are enough for these messages
        let mut pos = 0;
        while pos < buf.len() {
            let tag = buf[pos];
            let (len, hdr) = if buf[pos + 1] & 0x80 != 0 {
                ((buf[pos + 1] & 0x7f) as usize | (buf[pos + 2] as usize) << 7, 3)
            } else {
                (buf[pos + 1] as usize, 2)
            };
            if tag >> 3 == number {
                return buf[pos + hdr..pos + hdr + len].to_vec();
            }
            pos += hdr + len;
        }
        panic!("field {number} not found");
    }

    #[test]
    fn response_status_token_returns_a_token_the_client_can_decrypt() {
        let request: Vec<u8> = (0..200).map(|i| (i * 3 + 1) as u8).collect();
        let mut mock = Mock::default();
        let data = mock.parcel(MockParcel {
            words: vec![9],
            binders: vec![Some(CALLBACK)],
            byte_arrays: vec![Some(request.clone())],
            ..Default::default()
        });
        let reply = mock.parcel(MockParcel::default());
        let c = Constants::new();
        assert_eq!(dispatch(&mut mock, &c, KIND_PO_TOKENS, 3, data, reply), Ok(true));
        assert!(mock.parcels[reply].no_exception);

        let call = &mock.calls[0];
        assert_eq!((call.remote, call.code, call.descriptor), (CALLBACK, 2, Descriptor::TokenCallbacks as usize));
        assert_eq!(call.args.len(), 4);
        assert_eq!(call.args[0], Rec::Int(1));
        assert_eq!(call.args[1], Rec::Words(c.status.clone()));
        assert_eq!(call.args[2], Rec::Int(1));
        let words = match &call.args[3] {
            Rec::Words(w) => w.clone(),
            other => panic!("unexpected {other:?}"),
        };

        // PoToken.data -> PoTokenResult{1: IntegrityToken{1: encrypted, 2: token data}}
        let result = po_token_bytes(&words);
        let integrity = field(&result, 1);
        assert_eq!(field(&integrity, 2), TOKEN_DATA);
        let encrypted = field(&integrity, 1);
        assert_eq!(encrypted[0], 1);
        assert_eq!(&encrypted[1..5], &crate::consts::KEY_ID.to_be_bytes());
        let (iv, rest) = encrypted[5..].split_at(12);
        let (cipher_text, tag) = rest.split_at(rest.len() - 16);
        let mut plain = cipher_text.to_vec();
        Aes128Gcm::new(&Key::<Aes128Gcm>::from(KEY))
            .decrypt_inout_detached(
                &Nonce::try_from(iv).unwrap(),
                b"",
                plain.as_mut_slice().into(),
                &Tag::try_from(tag).unwrap(),
            )
            .expect("the token must decrypt with the embedded key");
        assert_eq!(plain, crate::token::encode_descriptor(&request));
    }

    #[test]
    fn missing_request_bytes_still_produce_a_token() {
        let mut mock = Mock::default();
        let data = mock.parcel(MockParcel { words: vec![9], binders: vec![Some(CALLBACK)], ..Default::default() });
        let reply = mock.parcel(MockParcel::default());
        assert_eq!(dispatch(&mut mock, &Constants::new(), KIND_PO_TOKENS, 3, data, reply), Ok(true));
        assert!(mock.parcels[reply].no_exception);
        assert_eq!(mock.calls.len(), 1);
    }

    #[test]
    fn unknown_transactions_are_left_to_binder() {
        let mut mock = Mock::default();
        let data = mock.parcel(MockParcel::default());
        let reply = mock.parcel(MockParcel::default());
        let c = Constants::new();
        for (kind, code) in [(KIND_BROKER, 1), (KIND_BROKER, 0x5f4e5446), (KIND_PO_TOKENS, 46), (7, 46)] {
            assert_eq!(dispatch(&mut mock, &c, kind, code, data, reply), Ok(false));
        }
        assert!(mock.calls.is_empty() && mock.thrown.is_empty());
    }
}
