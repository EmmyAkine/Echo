//! Route Rust `tracing` events into Android Logcat.
//!
//! The desktop build makes Rust logs visible through `tracing_subscriber`; on
//! Android there is no console, so without this module every Rust log on the
//! device (`phone role ready`, `sent DeviceInfo reply`, `connected to …`,
//! heartbeat pings…) was silently dropped. This module sets up a chain:
//!
//! ```text
//! tracing::info!(...)  --(tracing "log" feature)-->  log::Record
//!                                                        |
//!                                                        v
//!                              __android_log_write(prio, "Echo", msg)  ->  Logcat
//! ```
//!
//! With tracing's `log` feature enabled, each tracing event is additionally
//! dispatched to the global [`log`] logger (`__tracing_log`). We install a
//! [`log::Log`] that writes straight to Logcat, so every Rust log becomes
//! visible. Logcat can be filtered with the `Echo` tag.

use std::ffi::{c_char, c_int, CString};
use std::sync::Once;

// Android log priorities (see <android/log.h>).
const ANDROID_LOG_VERBOSE: c_int = 2;
const ANDROID_LOG_DEBUG: c_int = 3;
const ANDROID_LOG_INFO: c_int = 4;
const ANDROID_LOG_WARN: c_int = 5;
const ANDROID_LOG_ERROR: c_int = 6;

// Declared against `liblog`, which the NDK toolchain links automatically and
// is always present on Android (JNI/liblog is part of the platform). On any
// other target (e.g. a host build of the workspace) there is no liblog, so a
// no-op fallback keeps the workspace compiling.
#[cfg(target_os = "android")]
#[link(name = "log")]
extern "C" {
    fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

#[cfg(not(target_os = "android"))]
fn __android_log_write(_prio: c_int, _tag: *const c_char, _text: *const c_char) -> c_int {
    0
}

/// A `log::Log` implementation that writes each record to Logcat under the
/// `Echo` tag. The tag keeps the `log` target so the source module (e.g.
/// `transport::phone`) stays visible in the formatted message.
struct LogcatLogger;

static LOGGER: LogcatLogger = LogcatLogger;
static INIT: Once = Once::new();

impl log::Log for LogcatLogger {
    fn enabled(&self, _metadata: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        let prio = match record.level() {
            log::Level::Error => ANDROID_LOG_ERROR,
            log::Level::Warn => ANDROID_LOG_WARN,
            log::Level::Info => ANDROID_LOG_INFO,
            log::Level::Debug => ANDROID_LOG_DEBUG,
            log::Level::Trace => ANDROID_LOG_VERBOSE,
        };
        let tag = CString::new("Echo").unwrap();
        let message = CString::new(format!("[{}] {}", record.target(), record.args()))
            .unwrap_or_else(|_| CString::new("[unformattable message]").unwrap());
        // On Android this must be an `unsafe` extern call; on other targets it
        // resolves to a safe fallback, so silence the "unnecessary unsafe"
        // warning in host builds.
        #[allow(unused_unsafe)]
        unsafe {
            __android_log_write(prio, tag.as_ptr(), message.as_ptr());
        }
    }

    fn flush(&self) {}
}

/// Install the logcat logger and bridge `tracing` events into it. Safe to call
/// multiple times; only the first call has any effect.
pub fn init() {
    INIT.call_once(|| {
        let _ = log::set_logger(&LOGGER);
        log::set_max_level(log::LevelFilter::Debug);
    });
}
