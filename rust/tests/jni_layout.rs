//! The hand-written JNI function table indices must match the official layout.

use core::mem::{offset_of, size_of};

// jni-sys 0.4 models the table as a union of per-version views. Android's ART exports the
// JNI 1.6 table, which is exactly the layout `jni_raw` mirrors.
use jni_sys::JNINativeInterface__1_6 as Table;
use pot_helper::jni_raw::idx;

/// Index of a field of the function table, in pointer-sized slots.
macro_rules! slot {
    ($field:ident) => {
        offset_of!(Table, $field) / size_of::<usize>()
    };
}

#[test]
fn function_table_indices() {
    assert_eq!(slot!(FindClass), idx::FIND_CLASS);
    assert_eq!(slot!(Throw), idx::THROW);
    assert_eq!(slot!(ThrowNew), idx::THROW_NEW);
    assert_eq!(slot!(ExceptionOccurred), idx::EXCEPTION_OCCURRED);
    assert_eq!(slot!(ExceptionClear), idx::EXCEPTION_CLEAR);
    assert_eq!(slot!(NewGlobalRef), idx::NEW_GLOBAL_REF);
    assert_eq!(slot!(DeleteLocalRef), idx::DELETE_LOCAL_REF);
    assert_eq!(slot!(GetMethodID), idx::GET_METHOD_ID);
    assert_eq!(slot!(CallObjectMethodA), idx::CALL_OBJECT_METHOD_A);
    assert_eq!(slot!(CallBooleanMethodA), idx::CALL_BOOLEAN_METHOD_A);
    assert_eq!(slot!(CallIntMethodA), idx::CALL_INT_METHOD_A);
    assert_eq!(slot!(CallVoidMethodA), idx::CALL_VOID_METHOD_A);
    assert_eq!(slot!(GetStaticMethodID), idx::GET_STATIC_METHOD_ID);
    assert_eq!(slot!(CallStaticObjectMethodA), idx::CALL_STATIC_OBJECT_METHOD_A);
    assert_eq!(slot!(GetStaticFieldID), idx::GET_STATIC_FIELD_ID);
    assert_eq!(slot!(GetStaticObjectField), idx::GET_STATIC_OBJECT_FIELD);
    assert_eq!(slot!(NewStringUTF), idx::NEW_STRING_UTF);
    assert_eq!(slot!(GetArrayLength), idx::GET_ARRAY_LENGTH);
    assert_eq!(slot!(GetByteArrayRegion), idx::GET_BYTE_ARRAY_REGION);
    assert_eq!(slot!(NewByteArray), idx::NEW_BYTE_ARRAY);
    assert_eq!(slot!(SetByteArrayRegion), idx::SET_BYTE_ARRAY_REGION);
    assert_eq!(slot!(ExceptionCheck), idx::EXCEPTION_CHECK);
    assert_eq!(size_of::<Table>() / size_of::<usize>(), 233);
}
