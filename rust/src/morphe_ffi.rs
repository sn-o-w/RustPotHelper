use crate::cache::MintedMaterial;
use jni::objects::{JByteArray, JClass, JObject, JObjectArray, JValue};
use jni::sys::jobjectArray;
use jni::JNIEnv;
use libloading::{Library, Symbol};
use parking_lot::Mutex;
use std::sync::OnceLock;

type MintFn = unsafe extern "C" fn(
    *mut jni::sys::JNIEnv,
    jni::sys::jclass,
    jni::sys::jbyteArray,
) -> jobjectArray;

static MORPHE_LIB: OnceLock<Option<Library>> = OnceLock::new();
// Serializes calls into the closed-source Morphe C binary to prevent potential race conditions
static MORPHE_FFI_LOCK: Mutex<()> = Mutex::new(());

fn get_morphe_lib() -> Option<&'static Library> {
    MORPHE_LIB
        .get_or_init(|| unsafe { Library::new("libpot_morphe.so").ok() })
        .as_ref()
}

pub fn mint_via_morphe(
    env: &mut JNIEnv,
    class: &JClass,
    input: &JByteArray,
) -> Result<MintedMaterial, String> {
    let _guard = MORPHE_FFI_LOCK.lock();

    // Fast path: direct call via dlsym (avoids Java -> native -> JNI round-trip overhead)
    let raw_3d: jobjectArray = if let Some(lib) = get_morphe_lib() {
        let sym: Option<Symbol<MintFn>> = unsafe {
            lib.get(b"Java_app_morphe_pot_helper_potokens_PoTokenServiceImpl_mintMorpheIntegrityTokens\0")
                .ok()
        };
        if let Some(func) = sym {
            let ptr = unsafe { func(env.get_raw(), class.as_raw(), input.as_raw()) };
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_describe();
                let _ = env.exception_clear();
                return Err("Java exception inside mintMorpheIntegrityTokens (direct)".into());
            }
            ptr
        } else {
            // Fallback if libpot_morphe.so registered the method via JNI_OnLoad + RegisterNatives
            call_registered_native(env, class, input)?
        }
    } else {
        call_registered_native(env, class, input)?
    };

    if raw_3d.is_null() {
        return Err("mintMorpheIntegrityTokens returned null".into());
    }

    let outer = unsafe { JObjectArray::from_raw(raw_3d) };
    let len = env
        .get_array_length(&outer)
        .map_err(|e| format!("outer length failed: {e}"))?;
    if len < 3 {
        let _ = env.delete_local_ref(outer.into());
        return Err(format!("Unexpected outer array length: {len}"));
    }

    let res = (|| {
        let raw_keyset = extract_nested_bytes(env, &outer, 0)?;
        let payload = extract_nested_bytes(env, &outer, 1)?;
        let token_data = extract_nested_bytes(env, &outer, 2)?;
        Ok(MintedMaterial {
            raw_keyset,
            payload,
            token_data,
        })
    })();

    let _ = env.delete_local_ref(outer.into());
    res
}

fn call_registered_native(
    env: &mut JNIEnv,
    class: &JClass,
    input: &JByteArray,
) -> Result<jobjectArray, String> {
    let val = env
        .call_static_method(
            class,
            "mintMorpheIntegrityTokens",
            "([B)[[[B",
            &[JValue::Object(input.as_ref())],
        )
        .map_err(|e| {
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_describe();
                let _ = env.exception_clear();
            }
            format!("call_static_method mintMorpheIntegrityTokens failed: {e}")
        })?;

    let obj: JObject = val
        .l()
        .map_err(|e| format!("Unexpected return type from mintMorpheIntegrityTokens: {e}"))?;
    Ok(obj.into_raw())
}

fn extract_nested_bytes(
    env: &mut JNIEnv,
    outer: &JObjectArray,
    idx: i32,
) -> Result<Vec<u8>, String> {
    let mid_obj = env
        .get_object_array_element(outer, idx)
        .map_err(|e| format!("mid[{idx}] failed: {e}"))?;
    if mid_obj.is_null() {
        return Err(format!("mid[{idx}] is null"));
    }

    let mid = JObjectArray::from(mid_obj);
    let mid_len = env
        .get_array_length(&mid)
        .map_err(|e| format!("mid[{idx}] length failed: {e}"))?;
    if mid_len < 1 {
        let _ = env.delete_local_ref(mid.into());
        return Err(format!("mid[{idx}] is empty"));
    }

    let inner_obj = env
        .get_object_array_element(&mid, 0)
        .map_err(|e| format!("inner[{idx}][0] failed: {e}"))?;
    let _ = env.delete_local_ref(mid.into());

    if inner_obj.is_null() {
        return Err(format!("inner[{idx}][0] is null"));
    }

    let inner = JByteArray::from(inner_obj);
    let bytes = env
        .convert_byte_array(&inner)
        .map_err(|e| format!("convert_byte_array[{idx}] failed: {e}"))?;
    let _ = env.delete_local_ref(inner.into());
    Ok(bytes)
}