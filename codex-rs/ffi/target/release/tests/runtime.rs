use codex_ffi::codex_last_error_message;
use codex_ffi::codex_runtime_free;
use codex_ffi::codex_runtime_new;
use pretty_assertions::assert_eq;
use std::ffi::CString;
use std::os::raw::c_char;
use tempfile::TempDir;

#[test]
fn runtime_new_and_free_with_override() {
    let tmp = TempDir::new().expect("create tempdir");
    let path = tmp.path().join("codex_home");
    std::fs::create_dir_all(&path).expect("create codex home");
    let path_c = CString::new(path.to_string_lossy().into_owned()).expect("path to cstring");

    let handle = unsafe { codex_runtime_new(path_c.as_ptr()) };
    assert_eq!(handle.is_null(), false, "runtime should be created");

    unsafe { codex_runtime_free(handle) };
}

#[test]
fn runtime_new_and_free_without_override() {
    let handle = unsafe { codex_runtime_new(std::ptr::null()) };
    assert_eq!(
        handle.is_null(),
        false,
        "runtime should be created with default home"
    );

    unsafe { codex_runtime_free(handle) };
}

#[test]
fn invalid_utf8_path_sets_error() {
    let bytes = [0xffu8, 0x00];
    let ptr = bytes.as_ptr() as *const c_char;
    let handle = unsafe { codex_runtime_new(ptr) };
    assert_eq!(handle.is_null(), true, "invalid utf-8 should fail");

    let err_ptr = codex_last_error_message();
    assert_eq!(err_ptr.is_null(), false, "error message should be set");
}
