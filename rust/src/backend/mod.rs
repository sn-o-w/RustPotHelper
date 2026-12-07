#[cfg(feature = "morphe-bridge")]
pub mod morphe_ffi;

#[cfg(feature = "botguard-qjs")]
pub mod botguard_qjs;

pub struct MintedMaterial {
    pub raw_keyset: Vec<u8>,
    pub payload: Vec<u8>,
    pub token_data: Vec<u8>,
}