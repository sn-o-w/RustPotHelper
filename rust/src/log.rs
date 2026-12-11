//! Dependency-free logcat bridge. Only errors are logged: the service is silent otherwise.

/// Logs `msg` at error level.
#[cfg(target_os = "android")]
pub fn error(msg: &str) {
    use core::ffi::{c_char, c_int};

    // SAFETY: the declaration of liblog's `__android_log_write`.
    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    const ANDROID_LOG_ERROR: c_int = 6;
    let mut buf = [0u8; 160];
    let n = msg.len().min(buf.len() - 1);
    buf[..n].copy_from_slice(&msg.as_bytes()[..n]);
    // SAFETY: both strings are NUL terminated (the buffer was zero filled) and outlive the call.
    unsafe {
        __android_log_write(ANDROID_LOG_ERROR, b"RustPotHelper\0".as_ptr().cast(), buf.as_ptr().cast());
    }
}

/// Logs `msg` at error level.
#[cfg(all(not(target_os = "android"), not(lean)))]
pub fn error(msg: &str) {
    eprintln!("RustPotHelper: {msg}");
}

/// Lean build outside Android (only used to compile-check): nowhere to log to.
#[cfg(all(not(target_os = "android"), lean))]
pub fn error(_msg: &str) {}
