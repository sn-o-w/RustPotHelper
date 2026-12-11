//! Runs the real JNI glue (`android.rs`) against a fake VM: a tiny model of the parts of Android
//! it touches (Parcel, IBinder, exceptions), built on the official `jni-sys` function table so
//! that every JNI signature is checked by the compiler.
//!
//! Like CheckJNI, the fake fails the test when a JNI function is called with an exception pending.

use std::collections::VecDeque;
use std::ffi::{c_char, CStr};
use std::mem::MaybeUninit;
use std::ptr::addr_of_mut;
use std::sync::Mutex;

use aes_gcm::aead::{AeadInOut, KeyInit};
use aes_gcm::{Aes128Gcm, Key, Nonce, Tag};
use jni_sys::*;
use pot_helper::android::{
    Java_app_morphe_pot_helper_NativeBinder_nativeTransact as native_transact,
    Java_app_morphe_pot_helper_NativeBinder_selfTest as self_test,
};
use pot_helper::binder::DESCRIPTORS;
use pot_helper::consts::{KEY, KEY_ID, TOKEN_DATA};
use pot_helper::jni_raw::JniTable;
use pot_helper::{safeparcel, token};

#[derive(Debug, Clone, PartialEq)]
enum Op {
    Token(String),
    Int(i32),
    Binder(usize),
}

#[derive(Default)]
struct Parcel {
    words: Vec<i32>,
    pos: usize,
    binders: VecDeque<usize>,
    arrays: VecDeque<usize>,
    ops: Vec<Op>,
    enforced: Option<String>,
    no_exception: bool,
    recycled: bool,
    /// Bytes set with `unmarshall`.
    raw: Vec<u8>,
}

enum Obj {
    Class(String),
    Str(String),
    Parcel(Parcel),
    Binder,
    Bytes(Vec<u8>),
    Throwable(String),
}

struct Transact {
    remote: usize,
    code: i32,
    flags: i32,
    ops: Vec<Op>,
}

#[derive(Default)]
struct World {
    objs: Vec<Obj>,
    methods: Vec<String>,
    pending: Option<usize>,
    thrown: Vec<(String, String)>,
    transacts: Vec<Transact>,
    obtained: usize,
    recycled: usize,
    fail_next_transact: bool,
    po_tokens: usize,
    /// Native to Java transitions (Call*Method), the expensive part of JNI.
    java_calls: usize,
}

static WORLD: Mutex<Option<World>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut World) -> R) -> R {
    let mut guard = WORLD.lock().unwrap();
    f(guard.as_mut().expect("world"))
}

fn handle(index: usize) -> *mut _jobject {
    (index + 1) as *mut _jobject
}

fn index(h: *mut _jobject) -> usize {
    assert!(!h.is_null(), "null object passed to JNI");
    h as usize - 1
}

fn add(w: &mut World, obj: Obj) -> usize {
    w.objs.push(obj);
    w.objs.len() - 1
}

/// CheckJNI: only a few functions may be called while an exception is pending.
fn no_pending(w: &World, name: &str) {
    assert!(w.pending.is_none(), "JNI function {name} called with an exception pending");
}

/// # Safety
/// `p` must point to a NUL terminated string.
unsafe fn cstr(p: *const c_char) -> String {
    // SAFETY: guaranteed by the caller.
    unsafe { CStr::from_ptr(p) }.to_str().unwrap().to_string()
}

fn parcel(w: &mut World, h: *mut _jobject) -> &mut Parcel {
    match &mut w.objs[index(h)] {
        Obj::Parcel(p) => p,
        _ => panic!("not a parcel"),
    }
}

fn set_pending(w: &mut World, what: &str) {
    let t = add(w, Obj::Throwable(what.to_string()));
    w.pending = Some(t);
}

// --- fake JNI functions (signatures are those of the official table) ----------------------

unsafe extern "system" fn find_class(_: *mut JNIEnv, name: *const c_char) -> jclass {
    // SAFETY: JNI passes a NUL terminated class name.
    let name = unsafe { cstr(name) };
    with(|w| {
        no_pending(w, "FindClass");
        handle(add(w, Obj::Class(name)))
    })
}

unsafe extern "system" fn get_method_id(_: *mut JNIEnv, class: jclass, name: *const c_char, sig: *const c_char) -> jmethodID {
    // SAFETY: JNI passes NUL terminated names and signatures.
    let (name, sig) = unsafe { (cstr(name), cstr(sig)) };
    with(|w| {
        no_pending(w, "GetMethodID");
        let Obj::Class(c) = &w.objs[index(class)] else { panic!("not a class") };
        let id = format!("{c}.{name}{sig}");
        w.methods.push(id);
        w.methods.len() as jmethodID
    })
}

unsafe extern "system" fn get_static_method_id(e: *mut JNIEnv, c: jclass, n: *const c_char, s: *const c_char) -> jmethodID {
    // SAFETY: same arguments, same contract.
    unsafe { get_method_id(e, c, n, s) }
}

unsafe extern "system" fn get_static_field_id(_: *mut JNIEnv, class: jclass, name: *const c_char, sig: *const c_char) -> jfieldID {
    // SAFETY: JNI passes NUL terminated names and signatures.
    let (name, sig) = unsafe { (cstr(name), cstr(sig)) };
    with(|w| {
        no_pending(w, "GetStaticFieldID");
        assert!(matches!(&w.objs[index(class)], Obj::Class(_)));
        assert_eq!(name, "POTOKENS");
        assert_eq!(sig, "Lapp/morphe/pot/helper/NativeBinder;");
        1 as jfieldID
    })
}

unsafe extern "system" fn get_static_object_field(_: *mut JNIEnv, _class: jclass, field: jfieldID) -> jobject {
    with(|w| {
        no_pending(w, "GetStaticObjectField");
        assert_eq!(field as usize, 1);
        handle(w.po_tokens)
    })
}

unsafe extern "system" fn new_global_ref(_: *mut JNIEnv, o: jobject) -> jobject {
    with(|w| {
        no_pending(w, "NewGlobalRef");
        index(o);
        o
    })
}

unsafe extern "system" fn delete_local_ref(_: *mut JNIEnv, _: jobject) {}

unsafe extern "system" fn new_string_utf(_: *mut JNIEnv, s: *const c_char) -> jstring {
    // SAFETY: JNI passes a NUL terminated string.
    let s = unsafe { cstr(s) };
    with(|w| {
        no_pending(w, "NewStringUTF");
        handle(add(w, Obj::Str(s)))
    })
}

fn method(w: &World, id: jmethodID) -> String {
    w.methods[id as usize - 1].clone()
}

/// Argument `n` of a `Call*MethodA` call, read as an `int`.
///
/// # Safety
/// `args` must point to at least `n + 1` arguments; argument `n` must be an `int`.
unsafe fn int_arg(args: *const jvalue, n: usize) -> jint {
    // SAFETY: guaranteed by the caller.
    unsafe { (*args.add(n)).i }
}

/// Argument `n` of a `Call*MethodA` call, read as an object.
///
/// # Safety
/// `args` must point to at least `n + 1` arguments; argument `n` must be an object.
unsafe fn obj_arg(args: *const jvalue, n: usize) -> jobject {
    // SAFETY: guaranteed by the caller.
    unsafe { (*args.add(n)).l }
}

fn string(w: &World, h: *mut _jobject) -> String {
    match &w.objs[index(h)] {
        Obj::Str(s) => s.clone(),
        _ => panic!("not a string"),
    }
}

unsafe extern "system" fn call_void(_: *mut JNIEnv, obj: jobject, id: jmethodID, args: *const jvalue) {
    with(|w| {
        no_pending(w, "CallVoidMethodA");
        w.java_calls += 1;
        let m = method(w, id);
        // In every arm below, the method id (and so its Java signature) says which arguments
        // `args` holds; `jni_raw` passes exactly those.
        match m.as_str() {
            "android/os/Parcel.recycle()V" => {
                let p = parcel(w, obj);
                assert!(!p.recycled, "parcel recycled twice");
                p.recycled = true;
                w.recycled += 1;
            }
            "android/os/Parcel.setDataPosition(I)V" => {
                // SAFETY: setDataPosition(int): one int.
                parcel(w, obj).pos = unsafe { int_arg(args, 0) } as usize;
            }
            "android/os/Parcel.writeNoException()V" => parcel(w, obj).no_exception = true,
            "android/os/Parcel.writeInt(I)V" => {
                // SAFETY: writeInt(int): one int.
                let v = unsafe { int_arg(args, 0) };
                parcel(w, obj).ops.push(Op::Int(v));
            }
            "android/os/Parcel.writeInterfaceToken(Ljava/lang/String;)V" => {
                // SAFETY: writeInterfaceToken(String): one object.
                let s = string(w, unsafe { obj_arg(args, 0) });
                parcel(w, obj).ops.push(Op::Token(s));
            }
            "android/os/Parcel.writeStrongBinder(Landroid/os/IBinder;)V" => {
                // SAFETY: writeStrongBinder(IBinder): one object.
                let b = index(unsafe { obj_arg(args, 0) });
                assert!(matches!(w.objs[b], Obj::Binder));
                parcel(w, obj).ops.push(Op::Binder(b));
            }
            "android/os/Parcel.enforceInterface(Ljava/lang/String;)V" => {
                // SAFETY: enforceInterface(String): one object.
                let s = string(w, unsafe { obj_arg(args, 0) });
                parcel(w, obj).enforced = Some(s);
            }
            "android/os/Parcel.readException()V" => {}
            "android/os/Parcel.unmarshall([BII)V" => {
                // SAFETY: unmarshall(byte[], int, int): an object and two ints.
                let (a, off, len) = unsafe { (index(obj_arg(args, 0)), int_arg(args, 1), int_arg(args, 2)) };
                let (off, len) = (off as usize, len as usize);
                let Obj::Bytes(b) = &w.objs[a] else { panic!("not an array") };
                let bytes = b[off..off + len].to_vec();
                let p = parcel(w, obj);
                assert!(p.ops.is_empty() && p.raw.is_empty(), "unmarshall into a used parcel");
                p.raw = bytes;
            }
            "android/os/Parcel.appendFrom(Landroid/os/Parcel;II)V" => {
                // SAFETY: appendFrom(Parcel, int, int): an object and two ints.
                let (src, off, len) = unsafe { (obj_arg(args, 0), int_arg(args, 1), int_arg(args, 2)) };
                let (off, len) = (off as usize, len as usize);
                assert!(off % 4 == 0 && len % 4 == 0, "unaligned appendFrom");
                let raw = parcel(w, src).raw.clone();
                let ints: Vec<Op> = raw[off..off + len]
                    .chunks(4)
                    .map(|c| Op::Int(i32::from_ne_bytes([c[0], c[1], c[2], c[3]])))
                    .collect();
                parcel(w, obj).ops.extend(ints);
            }
            other => panic!("unexpected void method {other}"),
        }
    })
}

unsafe extern "system" fn call_int(_: *mut JNIEnv, obj: jobject, id: jmethodID, _args: *const jvalue) -> jint {
    with(|w| {
        no_pending(w, "CallIntMethodA");
        w.java_calls += 1;
        let m = method(w, id);
        let p = parcel(w, obj);
        match m.as_str() {
            "android/os/Parcel.readInt()I" => {
                let v = p.words.get(p.pos / 4).copied().unwrap_or(0); // like Parcel: 0 past the end
                p.pos += 4;
                v
            }
            "android/os/Parcel.dataPosition()I" => p.pos as i32,
            "android/os/Parcel.dataSize()I" => (p.words.len() * 4) as i32,
            other => panic!("unexpected int method {other}"),
        }
    })
}

unsafe extern "system" fn call_object(_: *mut JNIEnv, obj: jobject, id: jmethodID, _args: *const jvalue) -> jobject {
    with(|w| {
        no_pending(w, "CallObjectMethodA");
        w.java_calls += 1;
        let m = method(w, id);
        let p = parcel(w, obj);
        match m.as_str() {
            "android/os/Parcel.readStrongBinder()Landroid/os/IBinder;" => {
                p.binders.pop_front().map_or(std::ptr::null_mut(), handle)
            }
            "android/os/Parcel.createByteArray()[B" => p.arrays.pop_front().map_or(std::ptr::null_mut(), handle),
            other => panic!("unexpected object method {other}"),
        }
    })
}

unsafe extern "system" fn call_boolean(_: *mut JNIEnv, obj: jobject, id: jmethodID, args: *const jvalue) -> jboolean {
    with(|w| {
        no_pending(w, "CallBooleanMethodA");
        w.java_calls += 1;
        assert_eq!(method(w, id), "android/os/IBinder.transact(ILandroid/os/Parcel;Landroid/os/Parcel;I)Z");
        // SAFETY: transact(int, Parcel, Parcel, int), checked just above.
        let (code, data, reply, flags) =
            unsafe { (int_arg(args, 0), obj_arg(args, 1), obj_arg(args, 2), int_arg(args, 3)) };
        assert!(!parcel(w, data).recycled && !parcel(w, reply).recycled);
        let ops = parcel(w, data).ops.clone();
        w.transacts.push(Transact { remote: index(obj), code, flags, ops });
        if w.fail_next_transact {
            w.fail_next_transact = false;
            set_pending(w, "android.os.DeadObjectException");
            return false;
        }
        true
    })
}

unsafe extern "system" fn call_static_object(_: *mut JNIEnv, class: jclass, id: jmethodID, _args: *const jvalue) -> jobject {
    with(|w| {
        no_pending(w, "CallStaticObjectMethodA");
        w.java_calls += 1;
        assert_eq!(method(w, id), "android/os/Parcel.obtain()Landroid/os/Parcel;");
        assert!(matches!(&w.objs[index(class)], Obj::Class(c) if c == "android/os/Parcel"));
        w.obtained += 1;
        handle(add(w, Obj::Parcel(Parcel::default())))
    })
}

unsafe extern "system" fn exception_check(_: *mut JNIEnv) -> jboolean {
    with(|w| w.pending.is_some())
}

unsafe extern "system" fn exception_occurred(_: *mut JNIEnv) -> jthrowable {
    with(|w| w.pending.map_or(std::ptr::null_mut(), handle))
}

unsafe extern "system" fn exception_clear(_: *mut JNIEnv) {
    with(|w| w.pending = None)
}

unsafe extern "system" fn throw(_: *mut JNIEnv, t: jthrowable) -> jint {
    with(|w| {
        no_pending(w, "Throw");
        assert!(matches!(w.objs[index(t)], Obj::Throwable(_)));
        w.pending = Some(index(t));
        0
    })
}

unsafe extern "system" fn throw_new(_: *mut JNIEnv, class: jclass, msg: *const c_char) -> jint {
    // SAFETY: JNI passes a NUL terminated message.
    let m = unsafe { cstr(msg) };
    with(|w| {
        no_pending(w, "ThrowNew");
        let Obj::Class(c) = &w.objs[index(class)] else { panic!("not a class") };
        let c = c.clone();
        w.thrown.push((c.clone(), m.clone()));
        set_pending(w, &format!("{c}: {m}"));
        0
    })
}

unsafe extern "system" fn get_array_length(_: *mut JNIEnv, array: jarray) -> jsize {
    with(|w| {
        no_pending(w, "GetArrayLength");
        match &w.objs[index(array)] {
            Obj::Bytes(b) => b.len() as jsize,
            _ => panic!("not an array"),
        }
    })
}

unsafe extern "system" fn get_byte_array_region(_: *mut JNIEnv, array: jbyteArray, start: jsize, len: jsize, buf: *mut jbyte) {
    with(|w| {
        no_pending(w, "GetByteArrayRegion");
        let Obj::Bytes(b) = &w.objs[index(array)] else { panic!("not an array") };
        let src = &b[start as usize..(start + len) as usize];
        // SAFETY: JNI guarantees `buf` has room for `len` bytes, and `src` is `len` bytes of
        // the array (indexing above would have panicked otherwise).
        unsafe { std::ptr::copy_nonoverlapping(src.as_ptr(), buf.cast::<u8>(), src.len()) };
    })
}

unsafe extern "system" fn new_byte_array(_: *mut JNIEnv, len: jsize) -> jbyteArray {
    with(|w| {
        no_pending(w, "NewByteArray");
        handle(add(w, Obj::Bytes(vec![0; len as usize])))
    })
}

unsafe extern "system" fn set_byte_array_region(_: *mut JNIEnv, array: jbyteArray, start: jsize, len: jsize, buf: *const jbyte) {
    with(|w| {
        no_pending(w, "SetByteArrayRegion");
        let Obj::Bytes(b) = &mut w.objs[index(array)] else { panic!("not an array") };
        // SAFETY: JNI guarantees `buf` holds `len` readable bytes.
        let src = unsafe { std::slice::from_raw_parts(buf.cast::<u8>(), len as usize) };
        b[start as usize..(start + len) as usize].copy_from_slice(src);
    })
}

// --- the test --------------------------------------------------------------------------------

struct Vm {
    _table: Box<MaybeUninit<JNINativeInterface__1_6>>,
    table_ptr: Box<*const JNINativeInterface__1_6>,
    native_binder: *mut _jobject,
}

impl Vm {
    fn new() -> Vm {
        let mut world = World::default();
        world.po_tokens = add(&mut world, Obj::Binder);
        let native_binder = handle(add(&mut world, Obj::Class("app/morphe/pot/helper/NativeBinder".into())));
        *WORLD.lock().unwrap() = Some(world);

        // jni-sys 0.4 uses non-nullable function pointers, so the table is never a valid Rust value
        // as a whole: only the slots below are written, the rest stay null and are never called.
        let mut t: Box<MaybeUninit<JNINativeInterface__1_6>> = Box::new(MaybeUninit::zeroed());
        let p = t.as_mut_ptr();
        macro_rules! set {
            ($($field:ident = $f:expr;)*) => {
                // SAFETY: `p` points to a live, writable table; each write is to one field.
                unsafe { $(addr_of_mut!((*p).$field).write($f);)* }
            };
        }
        set! {
            FindClass = find_class;
            GetMethodID = get_method_id;
            GetStaticMethodID = get_static_method_id;
            GetStaticFieldID = get_static_field_id;
            GetStaticObjectField = get_static_object_field;
            NewGlobalRef = new_global_ref;
            DeleteLocalRef = delete_local_ref;
            NewStringUTF = new_string_utf;
            CallVoidMethodA = call_void;
            CallIntMethodA = call_int;
            CallObjectMethodA = call_object;
            CallBooleanMethodA = call_boolean;
            CallStaticObjectMethodA = call_static_object;
            ExceptionCheck = exception_check;
            ExceptionOccurred = exception_occurred;
            ExceptionClear = exception_clear;
            Throw = throw;
            ThrowNew = throw_new;
            GetArrayLength = get_array_length;
            GetByteArrayRegion = get_byte_array_region;
            NewByteArray = new_byte_array;
            SetByteArrayRegion = set_byte_array_region;
        }
        let table_ptr = Box::new(t.as_ptr());
        Vm { _table: t, table_ptr, native_binder }
    }

    fn env(&self) -> *mut *const JniTable {
        &*self.table_ptr as *const *const JNINativeInterface__1_6 as *mut *const JniTable
    }

    fn transact(&mut self, kind: i32, code: i32, data: *mut _jobject, reply: *mut _jobject) -> u8 {
        // SAFETY: the env points to a table whose used slots are all filled, and the handles
        // are objects of this fake VM, just like the VM's own arguments.
        unsafe { native_transact(self.env(), self.native_binder.cast(), kind, code, data.cast(), reply.cast()) }
    }
}

fn new_parcel(words: Vec<i32>, binders: &[usize], arrays: Vec<Vec<u8>>) -> *mut _jobject {
    with(|w| {
        let arrays = arrays.into_iter().map(|a| add(w, Obj::Bytes(a))).collect();
        let p = Parcel { words, binders: binders.iter().copied().collect(), arrays, ..Default::default() };
        handle(add(w, Obj::Parcel(p)))
    })
}

fn new_binder() -> usize {
    with(|w| add(w, Obj::Binder))
}

fn get_service_words(service_id: i32) -> Vec<i32> {
    // GetServiceRequest the way a client writes it: version, serviceId, gms version.
    let body = vec![4 << 16 | 1, 6, 4 << 16 | 2, service_id, 4 << 16 | 3, 240_959_000];
    let mut words = vec![1]; // non-null typed object
    words.push(0xFFFF_4F45u32 as i32);
    words.push((body.len() * 4) as i32);
    words.extend(body);
    words
}

fn parcel_state<R>(h: *mut _jobject, f: impl FnOnce(&Parcel) -> R) -> R {
    with(|w| match &w.objs[index(h)] {
        Obj::Parcel(p) => f(p),
        _ => panic!("not a parcel"),
    })
}

fn clear_pending() -> Option<String> {
    with(|w| {
        w.pending.take().map(|t| match &w.objs[t] {
            Obj::Throwable(s) => s.clone(),
            _ => unreachable!(),
        })
    })
}

fn balanced() {
    with(|w| assert_eq!(w.obtained, w.recycled, "every obtained parcel must be recycled"));
}

fn field(buf: &[u8], number: u8) -> Vec<u8> {
    let mut pos = 0;
    while pos < buf.len() {
        let (len, hdr) = if buf[pos + 1] & 0x80 != 0 {
            ((buf[pos + 1] & 0x7f) as usize | (buf[pos + 2] as usize) << 7, 3)
        } else {
            (buf[pos + 1] as usize, 2)
        };
        if buf[pos] >> 3 == number {
            return buf[pos + hdr..pos + hdr + len].to_vec();
        }
        pos += hdr + len;
    }
    panic!("field {number}")
}

#[test]
fn glue_talks_the_protocol_through_a_fake_jvm() {
    let mut vm = Vm::new();

    // ---- IGmsServiceBroker.getService, PoTokens service ------------------------------------
    let callback = new_binder();
    let data = new_parcel(get_service_words(285), &[callback], vec![]);
    let reply = new_parcel(vec![], &[], vec![]);
    assert_eq!(vm.transact(0, 46, data, reply), 1);
    assert!(clear_pending().is_none());
    parcel_state(data, |p| assert_eq!(p.enforced.as_deref(), Some(DESCRIPTORS[0])));
    parcel_state(reply, |p| assert!(p.no_exception));
    with(|w| {
        assert_eq!(w.transacts.len(), 1);
        let t = &w.transacts[0];
        assert_eq!((t.remote, t.code, t.flags), (callback, 3, 0));
        let mut expected = vec![Op::Token(DESCRIPTORS[2].to_string()), Op::Int(0), Op::Binder(w.po_tokens), Op::Int(1)];
        expected.extend(safeparcel::connection_info_po_tokens().into_iter().map(Op::Int));
        assert_eq!(t.ops, expected);
    });
    balanced();

    // ---- unsupported service: the exception travels back to the client ---------------------
    with(|w| w.transacts.clear());
    let data = new_parcel(get_service_words(113), &[new_binder()], vec![]);
    let reply = new_parcel(vec![], &[], vec![]);
    assert_eq!(vm.transact(0, 46, data, reply), 1);
    assert_eq!(
        with(|w| w.thrown.last().cloned()),
        Some(("java/lang/IllegalArgumentException".to_string(), "Service not supported: 113".to_string()))
    );
    assert!(clear_pending().is_some());
    parcel_state(reply, |p| assert!(!p.no_exception));
    with(|w| assert!(w.transacts.is_empty()));

    // ---- IPoTokensService.responseStatus ---------------------------------------------------
    let status_cb = new_binder();
    let data = new_parcel(vec![5], &[status_cb], vec![]);
    let reply = new_parcel(vec![], &[], vec![]);
    assert_eq!(vm.transact(1, 2, data, reply), 1);
    parcel_state(data, |p| assert_eq!(p.enforced.as_deref(), Some(DESCRIPTORS[1])));
    parcel_state(reply, |p| assert!(p.no_exception));
    with(|w| {
        let t = w.transacts.last().unwrap();
        assert_eq!((t.remote, t.code), (status_cb, 1));
        let mut expected = vec![Op::Token(DESCRIPTORS[4].to_string()), Op::Int(1)];
        expected.extend(safeparcel::status_success().into_iter().map(Op::Int));
        assert_eq!(t.ops, expected);
    });
    balanced();

    // ---- IPoTokensService.responseStatusToken: a token the client can decrypt ---------------
    let token_cb = new_binder();
    let request: Vec<u8> = (0..333).map(|i| (i * 5 + 2) as u8).collect();
    let data = new_parcel(vec![9], &[token_cb], vec![request.clone()]);
    let reply = new_parcel(vec![], &[], vec![]);
    let before = with(|w| w.java_calls);
    assert_eq!(vm.transact(1, 3, data, reply), 1);
    // Reading the request, 3 obtains, 3 recycles, the bulk copy, transact and readException:
    // a fixed cost, where one writeInt per word used to cost about 160 calls for this request.
    let java_calls = with(|w| w.java_calls) - before;
    assert!(java_calls <= 16, "{java_calls} Java calls for one token");
    parcel_state(reply, |p| assert!(p.no_exception));
    let ops = with(|w| {
        let t = w.transacts.last().unwrap();
        assert_eq!((t.remote, t.code, t.flags), (token_cb, 2, 0));
        t.ops.clone()
    });
    assert_eq!(ops[0], Op::Token(DESCRIPTORS[3].to_string()));
    let ints: Vec<i32> = ops[1..]
        .iter()
        .map(|o| match o {
            Op::Int(v) => *v,
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    let status = safeparcel::status_success();
    assert_eq!(ints[0], 1);
    assert_eq!(&ints[1..1 + status.len()], &status[..]);
    assert_eq!(ints[1 + status.len()], 1);
    let po_token = &ints[2 + status.len()..];
    assert_eq!((po_token[0] as u32, po_token[2] as u32), (0xFFFF_4F45, 0xFFFF_0001));
    let len = po_token[4] as usize;
    let raw: Vec<u8> = po_token[5..].iter().flat_map(|w| w.to_le_bytes()).collect();
    let result = &raw[..len];
    // PoTokenResult{1: IntegrityToken{1: encrypted, 2: token data}}
    let integrity = field(result, 1);
    assert_eq!(field(&integrity, 2), TOKEN_DATA);
    let encrypted = field(&integrity, 1);
    assert_eq!((encrypted[0], &encrypted[1..5]), (1, &KEY_ID.to_be_bytes()[..]));
    let (iv, rest) = encrypted[5..].split_at(12);
    let (ct, tag) = rest.split_at(rest.len() - 16);
    let mut plain = ct.to_vec();
    Aes128Gcm::new(&Key::<Aes128Gcm>::from(KEY))
        .decrypt_inout_detached(
            &Nonce::try_from(iv).unwrap(),
            b"",
            plain.as_mut_slice().into(),
            &Tag::try_from(tag).unwrap(),
        )
        .expect("decrypts with the embedded key");
    assert_eq!(plain, token::encode_descriptor(&request));
    balanced();

    // ---- a client that dies mid-callback: exception parked, parcels recycled, rethrown ------
    with(|w| w.fail_next_transact = true);
    let data = new_parcel(get_service_words(285), &[new_binder()], vec![]);
    let reply = new_parcel(vec![], &[], vec![]);
    assert_eq!(vm.transact(0, 46, data, reply), 0);
    assert_eq!(clear_pending().as_deref(), Some("android.os.DeadObjectException"));
    parcel_state(reply, |p| assert!(!p.no_exception));
    balanced();

    // ---- bad input ---------------------------------------------------------------------------
    let data = new_parcel(get_service_words(285), &[], vec![]); // callback is null
    let reply = new_parcel(vec![], &[], vec![]);
    assert_eq!(vm.transact(0, 46, data, reply), 1);
    assert_eq!(with(|w| w.thrown.last().unwrap().0.clone()), "java/lang/NullPointerException");
    assert!(clear_pending().is_some());

    // ---- codes that belong to Binder itself --------------------------------------------------
    let (data, reply) = (new_parcel(vec![], &[], vec![]), new_parcel(vec![], &[], vec![]));
    for (kind, code) in [(0, 0x5f4e5446), (0, 1), (1, 46), (5, 3)] {
        assert_eq!(vm.transact(kind, code, data, reply), 0);
        assert!(clear_pending().is_none());
    }
    balanced();

    // ---- the self test used by the app's screen ------------------------------------------------
    assert!(self_test(vm.env(), std::ptr::null_mut()) > 100);
}
