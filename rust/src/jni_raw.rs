//! Just enough of the JNI C API for this library, with no dependency and no `std`.
//!
//! A `JNIEnv*` points to a pointer to a table of function pointers. The table indices below are
//! checked against the official layout (jni-sys) by `tests/jni_layout.rs`.
//!
//! # Calling contract
//!
//! An [`Env`] can only be made from a valid `JNIEnv*` (see [`Env::from_raw`]), so the table is
//! always there. What the type system cannot check is left to the callers of the `unsafe`
//! methods:
//!
//! * no Java exception may be pending (only the `exception_*` methods are allowed then, which is
//!   why they are safe);
//! * every `jobject` must be a live local or global reference of the kind the JNI function
//!   expects (a class where a class is expected, a `byte[]` where an array is expected, ...);
//! * a `jmethodID` must belong to the class of the object it is called on, and `args` must match
//!   its Java signature.

use core::ffi::{CStr, c_char, c_void};
use core::ptr::null;

#[allow(non_camel_case_types)]
pub type jobject = *mut c_void;
#[allow(non_camel_case_types)]
pub type jmethodID = *mut c_void;
#[allow(non_camel_case_types)]
pub type jfieldID = *mut c_void;

/// `jvalue`: one argument of a `Call*MethodA` call.
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(non_camel_case_types)]
pub union jvalue {
    pub i: i32,
    pub l: jobject,
    pub j: i64,
}

impl jvalue {
    pub fn int(v: i32) -> Self {
        // Zero the whole 64-bit slot first, so that no byte is left uninitialised.
        let mut r = jvalue { j: 0 };
        r.i = v;
        r
    }

    pub fn object(o: jobject) -> Self {
        jvalue { l: o }
    }
}

/// The JNI function table (only its size matters, entries are read by index).
#[repr(C)]
pub struct JniTable {
    slots: [*const c_void; 233],
}

/// Indices of the functions used here in the JNI function table.
pub mod idx {
    pub const FIND_CLASS: usize = 6;
    pub const THROW: usize = 13;
    pub const THROW_NEW: usize = 14;
    pub const EXCEPTION_OCCURRED: usize = 15;
    pub const EXCEPTION_CLEAR: usize = 17;
    pub const NEW_GLOBAL_REF: usize = 21;
    pub const DELETE_LOCAL_REF: usize = 23;
    pub const GET_METHOD_ID: usize = 33;
    pub const CALL_OBJECT_METHOD_A: usize = 36;
    pub const CALL_BOOLEAN_METHOD_A: usize = 39;
    pub const CALL_INT_METHOD_A: usize = 51;
    pub const CALL_VOID_METHOD_A: usize = 63;
    pub const GET_STATIC_METHOD_ID: usize = 113;
    pub const CALL_STATIC_OBJECT_METHOD_A: usize = 116;
    pub const GET_STATIC_FIELD_ID: usize = 144;
    pub const GET_STATIC_OBJECT_FIELD: usize = 145;
    pub const NEW_STRING_UTF: usize = 167;
    pub const GET_ARRAY_LENGTH: usize = 171;
    pub const NEW_BYTE_ARRAY: usize = 176;
    pub const GET_BYTE_ARRAY_REGION: usize = 200;
    pub const SET_BYTE_ARRAY_REGION: usize = 208;
    pub const EXCEPTION_CHECK: usize = 228;
}

/// Calls function `$idx` of the table of `$env` with the given signature.
///
/// Expands to unsafe operations without an `unsafe` block of its own: every use sits in an
/// `unsafe` block whose `SAFETY` comment covers both the table lookup and the call.
macro_rules! jni_call {
    ($env:expr, $idx:expr, fn($($t:ty),*) -> $r:ty $(, $a:expr)*) => {{
        let env: Env = $env;
        let f = core::mem::transmute::<*const c_void, unsafe extern "system" fn(*mut *const JniTable $(, $t)*) -> $r>(
            (**env.0).slots[$idx],
        );
        f(env.0 $(, $a)*)
    }};
}

/// A `JNIEnv*` of the current thread.
///
/// The raw pointer makes it neither `Send` nor `Sync`, so it cannot leave the thread it was
/// created on. The `unsafe` methods follow the [calling contract](self#calling-contract).
#[derive(Clone, Copy)]
pub struct Env(*mut *const JniTable);

fn args_ptr(args: &[jvalue]) -> *const jvalue {
    if args.is_empty() {
        null()
    } else {
        args.as_ptr()
    }
}

impl Env {
    /// # Safety
    /// `raw` must be the `JNIEnv*` the VM passed to the running native method, and the `Env`
    /// must not be used after that method returns.
    pub unsafe fn from_raw(raw: *mut *const JniTable) -> Self {
        Env(raw)
    }

    /// `ExceptionCheck`: whether a Java exception is pending.
    pub fn exception_check(self) -> bool {
        // SAFETY: `self` holds a valid env (invariant of `from_raw`), and ExceptionCheck is
        // one of the few functions JNI allows with an exception pending.
        unsafe { jni_call!(self, idx::EXCEPTION_CHECK, fn() -> u8) != 0 }
    }

    /// `ExceptionOccurred`: a local reference to the pending exception, or null.
    pub fn exception_occurred(self) -> jobject {
        // SAFETY: as in `exception_check`.
        unsafe { jni_call!(self, idx::EXCEPTION_OCCURRED, fn() -> jobject) }
    }

    /// `ExceptionClear`: drops the pending exception, if any.
    pub fn exception_clear(self) {
        // SAFETY: as in `exception_check`.
        unsafe { jni_call!(self, idx::EXCEPTION_CLEAR, fn() -> ()) }
    }

    /// # Safety
    /// See the [calling contract](self#calling-contract).
    pub unsafe fn find_class(self, name: &CStr) -> jobject {
        // SAFETY: valid env and slot signature; the caller upholds the contract.
        unsafe { jni_call!(self, idx::FIND_CLASS, fn(*const c_char) -> jobject, name.as_ptr()) }
    }

    /// # Safety
    /// See the [calling contract](self#calling-contract).
    pub unsafe fn get_method_id(self, class: jobject, name: &CStr, sig: &CStr) -> jmethodID {
        // SAFETY: valid env and slot signature; the caller upholds the contract.
        unsafe {
            jni_call!(
                self,
                idx::GET_METHOD_ID,
                fn(jobject, *const c_char, *const c_char) -> jmethodID,
                class,
                name.as_ptr(),
                sig.as_ptr()
            )
        }
    }

    /// # Safety
    /// See the [calling contract](self#calling-contract).
    pub unsafe fn get_static_method_id(self, class: jobject, name: &CStr, sig: &CStr) -> jmethodID {
        // SAFETY: valid env and slot signature; the caller upholds the contract.
        unsafe {
            jni_call!(
                self,
                idx::GET_STATIC_METHOD_ID,
                fn(jobject, *const c_char, *const c_char) -> jmethodID,
                class,
                name.as_ptr(),
                sig.as_ptr()
            )
        }
    }

    /// # Safety
    /// See the [calling contract](self#calling-contract).
    pub unsafe fn get_static_field_id(self, class: jobject, name: &CStr, sig: &CStr) -> jfieldID {
        // SAFETY: valid env and slot signature; the caller upholds the contract.
        unsafe {
            jni_call!(
                self,
                idx::GET_STATIC_FIELD_ID,
                fn(jobject, *const c_char, *const c_char) -> jfieldID,
                class,
                name.as_ptr(),
                sig.as_ptr()
            )
        }
    }

    /// # Safety
    /// See the [calling contract](self#calling-contract); `field` must be a static field of
    /// `class` with an object type.
    pub unsafe fn get_static_object_field(self, class: jobject, field: jfieldID) -> jobject {
        // SAFETY: valid env and slot signature; the caller upholds the contract.
        unsafe { jni_call!(self, idx::GET_STATIC_OBJECT_FIELD, fn(jobject, jfieldID) -> jobject, class, field) }
    }

    /// # Safety
    /// See the [calling contract](self#calling-contract).
    pub unsafe fn new_global_ref(self, obj: jobject) -> jobject {
        // SAFETY: valid env and slot signature; the caller upholds the contract.
        unsafe { jni_call!(self, idx::NEW_GLOBAL_REF, fn(jobject) -> jobject, obj) }
    }

    /// # Safety
    /// See the [calling contract](self#calling-contract); `obj` must not be used afterwards.
    pub unsafe fn delete_local_ref(self, obj: jobject) {
        // SAFETY: valid env and slot signature; the caller upholds the contract.
        unsafe { jni_call!(self, idx::DELETE_LOCAL_REF, fn(jobject) -> (), obj) }
    }

    /// # Safety
    /// See the [calling contract](self#calling-contract).
    pub unsafe fn new_string_utf(self, s: &CStr) -> jobject {
        // SAFETY: valid env and slot signature; the caller upholds the contract.
        unsafe { jni_call!(self, idx::NEW_STRING_UTF, fn(*const c_char) -> jobject, s.as_ptr()) }
    }

    /// # Safety
    /// See the [calling contract](self#calling-contract).
    pub unsafe fn call_void(self, obj: jobject, method: jmethodID, args: &[jvalue]) {
        // SAFETY: valid env and slot signature; the caller upholds the contract.
        unsafe {
            jni_call!(
                self,
                idx::CALL_VOID_METHOD_A,
                fn(jobject, jmethodID, *const jvalue) -> (),
                obj,
                method,
                args_ptr(args)
            )
        }
    }

    /// # Safety
    /// See the [calling contract](self#calling-contract).
    pub unsafe fn call_int(self, obj: jobject, method: jmethodID, args: &[jvalue]) -> i32 {
        // SAFETY: valid env and slot signature; the caller upholds the contract.
        unsafe {
            jni_call!(
                self,
                idx::CALL_INT_METHOD_A,
                fn(jobject, jmethodID, *const jvalue) -> i32,
                obj,
                method,
                args_ptr(args)
            )
        }
    }

    /// # Safety
    /// See the [calling contract](self#calling-contract).
    pub unsafe fn call_object(self, obj: jobject, method: jmethodID, args: &[jvalue]) -> jobject {
        // SAFETY: valid env and slot signature; the caller upholds the contract.
        unsafe {
            jni_call!(
                self,
                idx::CALL_OBJECT_METHOD_A,
                fn(jobject, jmethodID, *const jvalue) -> jobject,
                obj,
                method,
                args_ptr(args)
            )
        }
    }

    /// # Safety
    /// See the [calling contract](self#calling-contract).
    pub unsafe fn call_boolean(self, obj: jobject, method: jmethodID, args: &[jvalue]) -> bool {
        // SAFETY: valid env and slot signature; the caller upholds the contract. `jboolean` is
        // a `u8` at the ABI level, so any value the VM returns is read without UB.
        let r = unsafe {
            jni_call!(
                self,
                idx::CALL_BOOLEAN_METHOD_A,
                fn(jobject, jmethodID, *const jvalue) -> u8,
                obj,
                method,
                args_ptr(args)
            )
        };
        r != 0
    }

    /// # Safety
    /// See the [calling contract](self#calling-contract); `method` must be a static method of
    /// `class`.
    pub unsafe fn call_static_object(self, class: jobject, method: jmethodID, args: &[jvalue]) -> jobject {
        // SAFETY: valid env and slot signature; the caller upholds the contract.
        unsafe {
            jni_call!(
                self,
                idx::CALL_STATIC_OBJECT_METHOD_A,
                fn(jobject, jmethodID, *const jvalue) -> jobject,
                class,
                method,
                args_ptr(args)
            )
        }
    }

    /// `Throw`: makes `throwable` the pending exception.
    ///
    /// # Safety
    /// See the [calling contract](self#calling-contract); `throwable` must be a `Throwable`.
    pub unsafe fn throw(self, throwable: jobject) -> i32 {
        // SAFETY: valid env and slot signature; the caller upholds the contract.
        unsafe { jni_call!(self, idx::THROW, fn(jobject) -> i32, throwable) }
    }

    /// `ThrowNew`: constructs an exception of `class` with `message` and makes it pending.
    ///
    /// # Safety
    /// See the [calling contract](self#calling-contract); `class` must be a `Throwable` class.
    pub unsafe fn throw_new(self, class: jobject, message: &CStr) -> i32 {
        // SAFETY: valid env and slot signature; the caller upholds the contract.
        unsafe { jni_call!(self, idx::THROW_NEW, fn(jobject, *const c_char) -> i32, class, message.as_ptr()) }
    }

    /// # Safety
    /// See the [calling contract](self#calling-contract); `array` must be a Java array.
    pub unsafe fn array_len(self, array: jobject) -> i32 {
        // SAFETY: valid env and slot signature; the caller upholds the contract.
        unsafe { jni_call!(self, idx::GET_ARRAY_LENGTH, fn(jobject) -> i32, array) }
    }

    /// Copies `buf.len()` elements of `array`, starting at `start`, into `buf`. An out of range
    /// request leaves an `ArrayIndexOutOfBoundsException` pending and does not touch `buf`.
    ///
    /// # Safety
    /// See the [calling contract](self#calling-contract); `array` must be a `byte[]`.
    pub unsafe fn get_byte_array_region(self, array: jobject, start: i32, buf: &mut [u8]) {
        let len = clamp_len(buf.len());
        // SAFETY: valid env and slot signature; the caller upholds the contract. The VM writes
        // at most `len <= buf.len()` bytes into `buf`.
        unsafe {
            jni_call!(
                self,
                idx::GET_BYTE_ARRAY_REGION,
                fn(jobject, i32, i32, *mut u8) -> (),
                array,
                start,
                len,
                buf.as_mut_ptr()
            )
        }
    }

    /// # Safety
    /// See the [calling contract](self#calling-contract).
    pub unsafe fn new_byte_array(self, len: i32) -> jobject {
        // SAFETY: valid env and slot signature; the caller upholds the contract.
        unsafe { jni_call!(self, idx::NEW_BYTE_ARRAY, fn(i32) -> jobject, len) }
    }

    /// Copies `buf` into `array`, starting at `start`. An out of range request leaves an
    /// `ArrayIndexOutOfBoundsException` pending.
    ///
    /// # Safety
    /// See the [calling contract](self#calling-contract); `array` must be a `byte[]`.
    pub unsafe fn set_byte_array_region(self, array: jobject, start: i32, buf: &[u8]) {
        let len = clamp_len(buf.len());
        // SAFETY: valid env and slot signature; the caller upholds the contract. The VM reads
        // at most `len <= buf.len()` bytes from `buf`.
        unsafe {
            jni_call!(
                self,
                idx::SET_BYTE_ARRAY_REGION,
                fn(jobject, i32, i32, *const u8) -> (),
                array,
                start,
                len,
                buf.as_ptr()
            )
        }
    }
}

/// JNI lengths are `i32`. A (theoretical) longer buffer is clamped, so the VM never goes past
/// its end.
fn clamp_len(len: usize) -> i32 {
    i32::try_from(len).unwrap_or(i32::MAX)
}
