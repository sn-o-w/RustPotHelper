mod cache;
mod morphe_ffi;
mod proto;
mod tink_crypto;

use cache::{MaterialCache, MintedMaterial};
use jni::objects::{JByteArray, JClass};
use jni::sys::jbyteArray;
use jni::JNIEnv;
use log::{debug, error};
use std::sync::Arc;
use std::time::Duration;

// Max 64 entries (~4-32 KB RAM), 120s TTL
static MATERIAL_CACHE: MaterialCache = MaterialCache::new(64, Duration::from_secs(120));

#[no_mangle]
pub extern "C" fn JNI_OnLoad(_vm: jni::JavaVM, _reserved: *mut std::ffi::c_void) -> jni::sys::jint {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Warn)
            .with_tag("morphe: PotRust"),
    );
    jni::sys::JNI_VERSION_1_6
}

#[no_mangle]
pub extern "system" fn Java_app_morphe_pot_helper_potokens_PoTokenServiceImpl_buildPoTokenResultNative(
    mut env: JNIEnv,
    class: JClass,
    code: jni::sys::jint,
    input: JByteArray,
) -> jbyteArray {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        build_inner(&mut env, &class, code, &input)
    }));

    match result {
        Ok(Ok(bytes)) => env
            .byte_array_from_slice(&bytes)
            .map(|a| a.into_raw())
            .unwrap_or(std::ptr::null_mut()),
        Ok(Err(err)) => {
            error!("buildPoTokenResultNative failed: {err}");
            empty_jbyte_array(&env)
        }
        Err(_) => {
            error!("Panic caught across JNI boundary");
            empty_jbyte_array(&env)
        }
    }
}

fn build_inner(
    env: &mut JNIEnv,
    class: &JClass,
    code: i32,
    input: &JByteArray,
) -> Result<Vec<u8>, String> {
    let input_bytes = env
        .convert_byte_array(input)
        .map_err(|e| format!("Failed reading input bytes: {e}"))?;

    let material: Arc<MintedMaterial> = if !input_bytes.is_empty() {
        if let Some(cached) = MATERIAL_CACHE.get(code, &input_bytes) {
            debug!("Material cache hit");
            cached
        } else {
            let minted = Arc::new(morphe_ffi::mint_via_morphe(env, class, input)?);
            MATERIAL_CACHE.insert(code, input_bytes, Arc::clone(&minted));
            minted
        }
    } else {
        Arc::new(morphe_ffi::mint_via_morphe(env, class, input)?)
    };

    let encrypted = tink_crypto::encrypt_tink_gcm(&material.raw_keyset, &material.payload)
        .map_err(|e| format!("Tink AES-GCM failed: {e:?}"))?;

    Ok(proto::encode_potoken_result(&encrypted, &material.token_data))
}

fn empty_jbyte_array(env: &JNIEnv) -> jbyteArray {
    env.new_byte_array(0)
        .map(|a| a.into_raw())
        .unwrap_or(std::ptr::null_mut())
}