//! RustPotHelper: a Rust port of Morphe's PotHelper.
//!
//! * [`token`]: PoToken minting (replaces `libpot.so` and `PoTokenServiceImpl`)
//! * [`safeparcel`]: the parcelables of the GMS client protocol
//! * [`binder`]: the binder protocol itself, independent of JNI so that it can be tested
//! * [`android`]: the JNI glue that exposes it to the 20 line Java `Binder`
//!
//! On Android the library is built `no_std` ("lean", see build.rs): no Rust standard library,
//! no JNI crate, just a libc allocator. That keeps it a fraction of the size.

#![cfg_attr(lean, no_std)]

extern crate alloc;

pub mod android;
pub mod binder;
pub mod consts;
pub mod jni_raw;
pub mod log;
pub mod once;
pub mod proto;
pub mod safeparcel;
pub mod token;

#[cfg(lean)]
mod runtime;
