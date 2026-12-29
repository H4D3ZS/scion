//! Error lines in logcat. Android discards a process's stderr, so a message written there is lost.

use std::ffi::{CString, c_char, c_int};

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

/// Writes `message` to logcat at error level under the tag `Scion`.
pub(crate) fn error(message: &str) {
    write(6, message);
}

/// Writes `message` to logcat at info level under the tag `Scion`.
#[cfg(any(debug_assertions, feature = "devtools"))]
pub(crate) fn info(message: &str) {
    write(4, message);
}

fn write(priority: c_int, message: &str) {
    // A NUL would end the message early, and `CString` refuses one.
    let Ok(text) = CString::new(message.replace('\0', "")) else {
        return;
    };
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe { __android_log_write(priority, c"Scion".as_ptr(), text.as_ptr()) };
}
