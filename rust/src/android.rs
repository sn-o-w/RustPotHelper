//! JNI glue: implements [`Host`] with raw JNI calls and exports the two native methods of the
//! Java `NativeBinder`. The protocol itself lives in `binder.rs`.
//!
//! Method ids and global references are resolved once, on the first transaction. Local
//! references created during a call are released by the VM when the native method returns.

use alloc::vec::Vec;
use core::ffi::CStr;
use core::ptr::null_mut;

use crate::binder::{self, Arg, Constants, Descriptor, Exc, Host, DESCRIPTORS};
use crate::jni_raw::{jmethodID, jobject, jvalue, Env, JniTable};
use crate::log;
use crate::once::Once;
use crate::token;

/// A Java exception is pending, or a lookup returned null.
pub struct JniError;

struct Cache {
    parcel_class: jobject,
    obtain: jmethodID,
    recycle: jmethodID,
    data_position: jmethodID,
    data_size: jmethodID,
    set_data_position: jmethodID,
    read_int: jmethodID,
    read_strong_binder: jmethodID,
    create_byte_array: jmethodID,
    enforce_interface: jmethodID,
    write_no_exception: jmethodID,
    write_int: jmethodID,
    write_interface_token: jmethodID,
    write_strong_binder: jmethodID,
    read_exception: jmethodID,
    unmarshall: jmethodID,
    append_from: jmethodID,
    transact: jmethodID,
    /// `NativeBinder.POTOKENS`, handed to clients in `onPostInitCompleteWithConnectionInfo`.
    po_tokens_binder: jobject,
    descriptors: [jobject; DESCRIPTORS.len()],
    constants: Constants,
}

// SAFETY: the raw pointers are JNI global references and method ids. Both stay valid on every
// thread for the life of the VM, and the cache never mutates them after it is built.
unsafe impl Send for Cache {}
// SAFETY: as above; the cache is read-only once published.
unsafe impl Sync for Cache {}

static CACHE: Once<Cache> = Once::new();

/// Turns a pending exception into an error.
fn ok(env: Env) -> Result<(), JniError> {
    if env.exception_check() {
        Err(JniError)
    } else {
        Ok(())
    }
}

/// Fails on null (a failed lookup) or when an exception is pending.
fn non_null(env: Env, p: jobject) -> Result<jobject, JniError> {
    if p.is_null() || env.exception_check() {
        Err(JniError)
    } else {
        Ok(p)
    }
}

/// A new `java.lang.String` with the contents of `text` (at most 95 bytes).
///
/// # Safety
/// No exception may be pending.
unsafe fn new_jstring(env: Env, text: &str) -> Result<jobject, JniError> {
    let mut buf = [0u8; 96];
    if text.len() >= buf.len() {
        return Err(JniError);
    }
    buf[..text.len()].copy_from_slice(text.as_bytes());
    // Always succeeds: the buffer is zero filled past `text`.
    let text = CStr::from_bytes_until_nul(&buf).map_err(|_| JniError)?;
    // SAFETY: no exception pending (caller).
    non_null(env, unsafe { env.new_string_utf(text) })
}

/// Resolves the classes, method ids and global references every transaction needs.
///
/// Every JNI call below is made with no exception pending: `non_null` and the `?` after it stop
/// at the first one, and the classes and fields passed on have just been checked to be non-null.
///
/// # Safety
/// No exception may be pending, and `binder_class` must be the `NativeBinder` class.
unsafe fn build_cache(env: Env, binder_class: jobject) -> Result<Cache, JniError> {
    // SAFETY: literal class names, no exception pending.
    let parcel = non_null(env, unsafe { env.find_class(c"android/os/Parcel") })?;
    // SAFETY: as above.
    let ibinder = non_null(env, unsafe { env.find_class(c"android/os/IBinder") })?;
    let method = |class: jobject, name: &CStr, sig: &CStr| {
        // SAFETY: only ever called with `parcel` or `ibinder`, live local class references.
        non_null(env, unsafe { env.get_method_id(class, name, sig) })
    };

    // SAFETY: `binder_class` is `NativeBinder` (caller), which declares this static field.
    let po_tokens_field = non_null(env, unsafe {
        env.get_static_field_id(binder_class, c"POTOKENS", c"Lapp/morphe/pot/helper/NativeBinder;")
    })?;
    // SAFETY: the field was just resolved on `binder_class` and has an object type.
    let po_tokens = non_null(env, unsafe { env.get_static_object_field(binder_class, po_tokens_field) })?;

    let mut descriptors = [null_mut(); DESCRIPTORS.len()];
    for (slot, text) in descriptors.iter_mut().zip(DESCRIPTORS) {
        // SAFETY: no exception pending.
        let local = unsafe { new_jstring(env, text) }?;
        // SAFETY: `local` is a live local reference; it is not used after being deleted.
        unsafe {
            *slot = non_null(env, env.new_global_ref(local))?;
            env.delete_local_ref(local);
        }
    }

    // SAFETY: `parcel` is the live `Parcel` class, which declares this static method.
    let obtain = non_null(env, unsafe { env.get_static_method_id(parcel, c"obtain", c"()Landroid/os/Parcel;") })?;
    Ok(Cache {
        obtain,
        recycle: method(parcel, c"recycle", c"()V")?,
        data_position: method(parcel, c"dataPosition", c"()I")?,
        data_size: method(parcel, c"dataSize", c"()I")?,
        set_data_position: method(parcel, c"setDataPosition", c"(I)V")?,
        read_int: method(parcel, c"readInt", c"()I")?,
        read_strong_binder: method(parcel, c"readStrongBinder", c"()Landroid/os/IBinder;")?,
        create_byte_array: method(parcel, c"createByteArray", c"()[B")?,
        enforce_interface: method(parcel, c"enforceInterface", c"(Ljava/lang/String;)V")?,
        write_no_exception: method(parcel, c"writeNoException", c"()V")?,
        write_int: method(parcel, c"writeInt", c"(I)V")?,
        write_interface_token: method(parcel, c"writeInterfaceToken", c"(Ljava/lang/String;)V")?,
        write_strong_binder: method(parcel, c"writeStrongBinder", c"(Landroid/os/IBinder;)V")?,
        read_exception: method(parcel, c"readException", c"()V")?,
        unmarshall: method(parcel, c"unmarshall", c"([BII)V")?,
        append_from: method(parcel, c"appendFrom", c"(Landroid/os/Parcel;II)V")?,
        transact: method(ibinder, c"transact", c"(ILandroid/os/Parcel;Landroid/os/Parcel;I)Z")?,
        // SAFETY: `po_tokens` and `parcel` are live local references.
        po_tokens_binder: non_null(env, unsafe { env.new_global_ref(po_tokens) })?,
        // SAFETY: as above.
        parcel_class: non_null(env, unsafe { env.new_global_ref(parcel) })?,
        descriptors,
        constants: Constants::new(),
    })
}

/// The JNI implementation of [`Host`].
///
/// Invariant: no exception is pending whenever one of its methods is entered. Every method
/// returns `Err` as soon as one is, and `binder::dispatch` stops at the first error; the only
/// exception left pending on purpose comes from [`Host::throw`], after which dispatch returns.
/// The parcels it is given are the VM's `data` and `reply`, and binders come from
/// `readStrongBinder`.
struct Jni {
    env: Env,
    c: &'static Cache,
}

impl Jni {
    /// `Parcel.<method>()` returning an `int`.
    fn parcel_int(&mut self, p: jobject, method: jmethodID) -> Result<i32, JniError> {
        // SAFETY: `p` is a live `Parcel` and `method` an `int` method of `Parcel` taking no
        // arguments (struct invariant and cache).
        let v = unsafe { self.env.call_int(p, method, &[]) };
        ok(self.env)?;
        Ok(v)
    }

    /// `Parcel.<method>(args)` returning nothing.
    fn parcel_void(&mut self, p: jobject, method: jmethodID, args: &[jvalue]) -> Result<(), JniError> {
        // SAFETY: `p` is a live `Parcel`; every caller pairs `method` with matching arguments.
        unsafe { self.env.call_void(p, method, args) };
        ok(self.env)
    }
}

impl Host for Jni {
    type Parcel = jobject;
    type Binder = jobject;
    type Error = JniError;

    fn enforce_interface(&mut self, p: jobject, d: Descriptor) -> Result<(), JniError> {
        let descriptor = self.c.descriptors[d as usize];
        self.parcel_void(p, self.c.enforce_interface, &[jvalue::object(descriptor)])
    }

    fn read_strong_binder(&mut self, p: jobject) -> Result<Option<jobject>, JniError> {
        // SAFETY: `p` is a live `Parcel` (struct invariant), the method takes no arguments.
        let binder = unsafe { self.env.call_object(p, self.c.read_strong_binder, &[]) };
        ok(self.env)?;
        Ok((!binder.is_null()).then_some(binder))
    }

    fn read_int(&mut self, p: jobject) -> Result<i32, JniError> {
        self.parcel_int(p, self.c.read_int)
    }

    fn data_position(&mut self, p: jobject) -> Result<i32, JniError> {
        self.parcel_int(p, self.c.data_position)
    }

    fn data_size(&mut self, p: jobject) -> Result<i32, JniError> {
        self.parcel_int(p, self.c.data_size)
    }

    fn set_data_position(&mut self, p: jobject, pos: i32) -> Result<(), JniError> {
        self.parcel_void(p, self.c.set_data_position, &[jvalue::int(pos)])
    }

    fn create_byte_array(&mut self, p: jobject) -> Result<Option<Vec<u8>>, JniError> {
        let env = self.env;
        // SAFETY: `p` is a live `Parcel` (struct invariant), the method takes no arguments.
        let array = unsafe { env.call_object(p, self.c.create_byte_array, &[]) };
        ok(env)?;
        if array.is_null() {
            return Ok(None);
        }
        // SAFETY: `array` is the `byte[]` just returned, no exception pending.
        let len = unsafe { env.array_len(array) };
        ok(env)?;
        let len = usize::try_from(len).map_err(|_| JniError)?;
        let mut bytes = alloc::vec![0u8; len];
        // SAFETY: as above; `bytes` holds exactly the array's length.
        unsafe { env.get_byte_array_region(array, 0, &mut bytes) };
        ok(env)?;
        // SAFETY: `array` is a live local reference, not used afterwards.
        unsafe { env.delete_local_ref(array) };
        Ok(Some(bytes))
    }

    fn write_no_exception(&mut self, p: jobject) -> Result<(), JniError> {
        self.parcel_void(p, self.c.write_no_exception, &[])
    }

    fn transact_remote(&mut self, remote: jobject, code: i32, d: Descriptor, args: &[Arg]) -> Result<(), JniError> {
        let (env, c) = (self.env, self.c);
        // data, reply and, for bulk writes, a scratch parcel.
        let mut parcels = [null_mut(); 3];
        let obtain = || {
            // SAFETY: `obtain` is the static `Parcel.obtain()` of `parcel_class`; each attempt
            // is made with no exception pending, since the first failure ends the closure below.
            non_null(env, unsafe { env.call_static_object(c.parcel_class, c.obtain, &[]) })
        };
        let result = (|| {
            parcels[0] = obtain()?;
            parcels[1] = obtain()?;
            let (data, reply) = (parcels[0], parcels[1]);
            // SAFETY: no exception pending, `remote` is the client's `IBinder` (struct
            // invariant), `data` and `reply` are fresh parcels and the scratch slot is null.
            unsafe { write_and_transact(env, c, remote, code, d, args, data, reply, &mut parcels[2]) }
        })();
        // SAFETY: every non-null entry of `parcels` is a parcel obtained above.
        unsafe { finish(env, c, &parcels, result) }
    }

    fn throw(&mut self, exc: Exc, text: &str, number: Option<i32>) -> Result<(), JniError> {
        let class = match exc {
            Exc::NullPointer => c"java/lang/NullPointerException",
            Exc::IllegalArgument => c"java/lang/IllegalArgumentException",
        };
        let mut buf = [0u8; 96];
        let mut n = text.len().min(buf.len() - 13); // room for a number and the NUL
        buf[..n].copy_from_slice(&text.as_bytes()[..n]);
        if let Some(v) = number {
            n += write_i32(v, &mut buf[n..]);
        }
        debug_assert!(n < buf.len());
        // Always succeeds: the buffer is zero filled past the message.
        let message = CStr::from_bytes_until_nul(&buf).map_err(|_| JniError)?;
        // SAFETY: literal class name, no exception pending (struct invariant).
        let cls = non_null(self.env, unsafe { self.env.find_class(class) })?;
        // The exception stays pending on purpose: it is thrown when the native method returns.
        // SAFETY: `cls` is a live `Throwable` class, no exception pending.
        unsafe { self.env.throw_new(cls, message) };
        Ok(())
    }
}

/// Below this many words, plain `writeInt` calls are cheaper than a bulk copy.
const BULK_MIN_WORDS: usize = 8;

/// Appends raw parcel words to `data`.
///
/// Every `writeInt` is a native to Java to native round trip, and a token is 70 to 260 words.
/// Instead the words go into one `byte[]`, a scratch parcel takes them with `unmarshall`, and
/// `appendFrom` copies them into `data` in one go: about 6 JNI calls whatever the size.
/// Parcel words are native endian, which is little endian on every Android ABI.
///
/// # Safety
/// No exception may be pending, `data` must be a live `Parcel`, and `scratch` either null or a
/// live `Parcel` from `Parcel.obtain()`.
unsafe fn write_words(env: Env, c: &Cache, data: jobject, words: &[i32], scratch: &mut jobject) -> Result<(), JniError> {
    // Each step below runs only if `ok`/`non_null` found no pending exception after the last.
    if words.len() < BULK_MIN_WORDS {
        for &w in words {
            // SAFETY: `data` is a live `Parcel`, `writeInt(int)` gets one int.
            unsafe { env.call_void(data, c.write_int, &[jvalue::int(w)]) };
            ok(env)?;
        }
        return Ok(());
    }
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_ne_bytes()).collect();
    let len = i32::try_from(bytes.len()).map_err(|_| JniError)?;
    // SAFETY: no exception pending.
    let array = non_null(env, unsafe { env.new_byte_array(len) })?;
    // SAFETY: `array` is the `byte[]` just created, exactly `bytes.len()` long.
    unsafe { env.set_byte_array_region(array, 0, &bytes) };
    ok(env)?;
    if scratch.is_null() {
        // Recycled by `finish` together with data and reply.
        // SAFETY: the static `Parcel.obtain()` of the cached `Parcel` class.
        *scratch = non_null(env, unsafe { env.call_static_object(c.parcel_class, c.obtain, &[]) })?;
    }
    let range = [jvalue::int(0), jvalue::int(len)];
    // SAFETY: `scratch` is a live `Parcel`; `unmarshall(byte[], int, int)` gets matching values.
    unsafe { env.call_void(*scratch, c.unmarshall, &[jvalue::object(array), range[0], range[1]]) };
    ok(env)?;
    // SAFETY: `array` is a live local reference, not used afterwards.
    unsafe { env.delete_local_ref(array) };
    // SAFETY: `data` and `scratch` are live parcels; `appendFrom(Parcel, int, int)` gets
    // matching values.
    unsafe { env.call_void(data, c.append_from, &[jvalue::object(*scratch), range[0], range[1]]) };
    ok(env)
}

/// Fills a callback parcel, sends it and checks the reply for an exception.
///
/// # Safety
/// No exception may be pending, `remote` must be a live `IBinder`, `data` and `reply` live
/// parcels, and `scratch` null or a live parcel (see [`write_words`]).
#[allow(clippy::too_many_arguments)]
unsafe fn write_and_transact(
    env: Env,
    c: &Cache,
    remote: jobject,
    code: i32,
    d: Descriptor,
    args: &[Arg],
    data: jobject,
    reply: jobject,
    scratch: &mut jobject,
) -> Result<(), JniError> {
    // Each step below runs only if `ok` found no pending exception after the last.
    // SAFETY: `data` is a live `Parcel`, `writeInterfaceToken(String)` gets a global String.
    unsafe { env.call_void(data, c.write_interface_token, &[jvalue::object(c.descriptors[d as usize])]) };
    ok(env)?;
    // Consecutive ints and SafeParcel words are gathered and written in one bulk copy.
    let mut words: Vec<i32> = Vec::new();
    for arg in args {
        match *arg {
            Arg::Int(v) => words.push(v),
            Arg::Words(w) => words.extend_from_slice(w),
            Arg::PoTokensBinder => {
                // SAFETY: forwards this function's own preconditions.
                unsafe { write_words(env, c, data, &words, scratch) }?;
                words.clear();
                // SAFETY: `data` is a live `Parcel`, `writeStrongBinder(IBinder)` gets the
                // global `NativeBinder.POTOKENS`.
                unsafe { env.call_void(data, c.write_strong_binder, &[jvalue::object(c.po_tokens_binder)]) };
                ok(env)?;
            }
        }
    }
    // SAFETY: forwards this function's own preconditions.
    unsafe { write_words(env, c, data, &words, scratch) }?;
    let flags_two_way = 0;
    let transact_args = [jvalue::int(code), jvalue::object(data), jvalue::object(reply), jvalue::int(flags_two_way)];
    // SAFETY: `remote` is a live `IBinder`; `transact(int, Parcel, Parcel, int)` gets matching
    // values.
    unsafe { env.call_boolean(remote, c.transact, &transact_args) };
    ok(env)?;
    // SAFETY: `reply` is a live `Parcel`, `readException()` takes no arguments.
    unsafe { env.call_void(reply, c.read_exception, &[]) };
    ok(env)
}

/// JNI calls are not allowed while an exception is pending: park it, recycle the parcels, and
/// throw it again.
///
/// # Safety
/// Every non-null entry of `parcels` must be a live local `Parcel` reference, not used after
/// this call.
unsafe fn finish<T>(env: Env, c: &Cache, parcels: &[jobject], result: Result<T, JniError>) -> Result<T, JniError> {
    let pending = if result.is_err() && env.exception_check() {
        let t = env.exception_occurred();
        env.exception_clear();
        t
    } else {
        null_mut()
    };
    for &p in parcels.iter().filter(|p| !p.is_null()) {
        // SAFETY: no exception pending (parked above, or cleared after the previous recycle),
        // `p` is a live parcel and `recycle()` takes no arguments; it is deleted right after.
        unsafe { env.call_void(p, c.recycle, &[]) };
        env.exception_clear();
        // SAFETY: `p` is a live local reference, not used afterwards.
        unsafe { env.delete_local_ref(p) };
    }
    if !pending.is_null() {
        // SAFETY: no exception pending, `pending` is the `Throwable` parked above.
        unsafe { env.throw(pending) };
    }
    result
}

/// Writes `v` in decimal, returns the number of bytes.
fn write_i32(v: i32, out: &mut [u8]) -> usize {
    let mut tmp = [0u8; 11];
    let mut i = tmp.len();
    let mut n = (v as i64).unsigned_abs();
    loop {
        i -= 1;
        tmp[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    if v < 0 {
        i -= 1;
        tmp[i] = b'-';
    }
    let len = tmp.len() - i;
    out[..len].copy_from_slice(&tmp[i..]);
    len
}

/// Called when a transaction failed without a Java exception to report.
fn fail(env: Env) {
    log::error("transaction failed");
    if !env.exception_check() {
        // SAFETY: no exception pending (just checked), literal class name.
        let class = unsafe { env.find_class(c"java/lang/IllegalStateException") };
        if !class.is_null() {
            // SAFETY: `class` is the live `IllegalStateException` class, no exception pending.
            unsafe { env.throw_new(class, c"native binder transaction failed") };
        }
    }
}

/// `static native boolean nativeTransact(int kind, int code, Parcel data, Parcel reply)`
///
/// Returns `false` for transaction codes it does not know, so that `Binder.onTransact` can
/// handle the generic ones (interface descriptor query and so on).
///
/// # Safety
/// Called by the VM with a valid `JNIEnv*` and live references.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_app_morphe_pot_helper_NativeBinder_nativeTransact(
    env: *mut *const JniTable,
    class: jobject,
    kind: i32,
    code: i32,
    data: jobject,
    reply: jobject,
) -> u8 {
    // SAFETY: the VM passes the env of the current thread; it is only used during this call.
    let env = unsafe { Env::from_raw(env) };
    // SAFETY: a native method is entered with no exception pending, and `class` is the class
    // that declares it, `NativeBinder`.
    let cache = match CACHE.get_or_try_init(|| unsafe { build_cache(env, class) }) {
        Ok(c) => c,
        Err(_) => {
            fail(env);
            return 0;
        }
    };
    // `data` and `reply` are the live parcels of this transaction, as `Jni` requires.
    let mut host = Jni { env, c: cache };
    match binder::dispatch(&mut host, &cache.constants, kind, code, data, reply) {
        Ok(handled) => u8::from(handled),
        Err(_) => {
            fail(env);
            0
        }
    }
}

/// `static native int selfTest()`: length of a freshly minted token, or -1.
///
/// Safe to call: it ignores both arguments, so any values are fine.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_morphe_pot_helper_NativeBinder_selfTest(
    _env: *mut *const JniTable,
    _class: jobject,
) -> i32 {
    match token::build_po_token_result(&[0u8; 32]).len() {
        0 => -1,
        n => i32::try_from(n).unwrap_or(i32::MAX),
    }
}

#[cfg(test)]
mod tests {
    use super::write_i32;

    #[test]
    fn decimal() {
        for v in [0, 7, 113, -1, 285, i32::MAX, i32::MIN] {
            let mut buf = [0u8; 12];
            let n = write_i32(v, &mut buf);
            assert_eq!(core::str::from_utf8(&buf[..n]).unwrap(), v.to_string());
        }
    }
}
