//! Decides whether the library is built "lean" (`no_std`, libc allocator, raw JNI).
//!
//! Lean is the default for Android targets (feature `lean`). Set POT_HELPER_FORCE_LEAN=1 to build
//! the same lean variant on a desktop host, which is how it is compile-checked without an NDK.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=POT_HELPER_FORCE_LEAN");
    println!("cargo:rustc-check-cfg=cfg(lean)");

    let android = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "android");
    let feature = std::env::var_os("CARGO_FEATURE_LEAN").is_some();
    let forced = std::env::var_os("POT_HELPER_FORCE_LEAN").is_some();
    if (android && feature) || forced {
        println!("cargo:rustc-cfg=lean");
    }
}
