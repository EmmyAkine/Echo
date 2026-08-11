//! Echo Android front-end — the JNI bridge from Kotlin into the transport
//! layer.
//!
//! Milestone 8 proves the raw-JNI boundary works end-to-end with the smallest
//! possible surface: a single exported function receives a real UDP discovery
//! request (via Milestone 5's `transport::discovery`) and returns the
//! requester's IP to Kotlin. No reply is sent yet — replying with `DeviceInfo`
//! and running the full lifecycle arrive in Milestone 9.

use jni::objects::JObject;
use jni::sys::jstring;
use jni::JNIEnv;

/// JNI entry point used by `com.echo.android.EchoBridge`.
///
/// Blocks until a discovery request arrives on the UDP discovery port, then
/// returns the requester's IP as a Java `String` (an empty string on any
/// error). JNI calls made from Java are already on an attached thread, so no
/// attach/detach is needed here.
///
/// A panic or `Err` must never unwind across the FFI boundary (that is
/// undefined behavior), so the body is wrapped in `catch_unwind` and every
/// error path falls back to an empty Java string.
#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_startDiscoveryListener<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
) -> jstring {
    let result = std::panic::catch_unwind(listen_for_requester);
    let ip = result.unwrap_or(None).unwrap_or_default();
    match env.new_string(ip) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Create a fresh runtime and block until a discovery request arrives,
/// returning the requester's IP. Returns `None` on any error and never panics.
fn listen_for_requester() -> Option<String> {
    let rt = tokio::runtime::Runtime::new().ok()?;
    let addr = rt.block_on(discovery_listener_once())?;
    Some(addr.ip().to_string())
}

/// Bind the discovery port and wait for the first Echo discovery request.
async fn discovery_listener_once() -> Option<std::net::SocketAddr> {
    let socket = tokio::net::UdpSocket::bind(("0.0.0.0", transport::DISCOVERY_PORT))
        .await
        .ok()?;
    transport::discovery::listen_for_discovery(&socket)
        .await
        .ok()
}
