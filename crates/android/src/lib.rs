//! Echo Android front-end — the JNI bridge from Kotlin into the transport
//! layer.
//!
//! Milestone 9 replaces Milestone 8's one-shot discovery probe with the real
//! phone-side lifecycle: a background thread runs
//! [`transport::phone::run_phone`] — the *same* shared module the desktop
//! `--simulate-phone` mode uses — answering discovery with a [`DeviceInfo`]
//! reply, accepting the manager's TCP connection, and serving the Hello/Pong
//! heartbeat until [`stopEchoService`] fires the shutdown channel.
//!
//! Device identity is persisted into app-private storage. Kotlin supplies the
//! directory path (Rust cannot call `Context.getFilesDir()` itself).

use jni::objects::{GlobalRef, JByteArray, JClass, JObject, JString, JValue};
use jni::sys::{jboolean, jint, jlong, jobject, jstring};
use jni::{JNIEnv, JavaVM};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, Notify};
use transport::keys::{self, KeyStore};
use transport::pairing_mode::PairingMode;
use transport::phone::StatusSink;
use transport::trust::{FileTrustStore, PairingContext, PairingControl};
use transport::IdentityStore;

mod logcat;

/// Global handle used to signal a running phone role to stop, and to prevent a
/// second role from starting while one is already listening.
static SHUTDOWN_TX: OnceLock<Mutex<Option<mpsc::UnboundedSender<()>>>> = OnceLock::new();
static PEER_DISCONNECT: OnceLock<Mutex<Option<Arc<Notify>>>> = OnceLock::new();

/// Global handle to the *current* pairing prompt, so the JNI confirm/reject
/// buttons can answer an in-flight `PairingRequired` from any thread.
static PAIRING_CONTROL: OnceLock<Mutex<Option<PairingControl>>> = OnceLock::new();

fn shutdown_tx() -> &'static Mutex<Option<mpsc::UnboundedSender<()>>> {
    SHUTDOWN_TX.get_or_init(|| Mutex::new(None))
}

fn peer_disconnect() -> &'static Mutex<Option<Arc<Notify>>> {
    PEER_DISCONNECT.get_or_init(|| Mutex::new(None))
}

fn pairing_control() -> &'static Mutex<Option<PairingControl>> {
    PAIRING_CONTROL.get_or_init(|| Mutex::new(None))
}

/// Global handle to the shared M16 pairing-mode window, so the JNI
/// `enablePairingMode` button can open it from any thread while the phone role
/// (which holds a clone) observes it in the discovery/connect gates.
static PAIRING_MODE: OnceLock<Mutex<Option<Arc<PairingMode>>>> = OnceLock::new();

/// Broadcast notification changes to the active control connection. The
/// separate cache retains current Android notification state while offline so
/// a reconnect can send an authoritative snapshot.
static NOTIFICATION_TX: OnceLock<
    Mutex<Option<broadcast::Sender<transport::phone::NotificationEvent>>>,
> = OnceLock::new();
static NOTIFICATION_CACHE: OnceLock<Mutex<HashMap<String, protocol::NotificationPostedData>>> =
    OnceLock::new();
static DEVICE_EVENT_TX: OnceLock<
    Mutex<Option<broadcast::Sender<transport::phone::DeviceLiveEvent>>>,
> = OnceLock::new();
static SHARE_REQUEST_TX: OnceLock<Mutex<Option<mpsc::UnboundedSender<String>>>> = OnceLock::new();
static PENDING_SHARE_REQUESTS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
static SMS_ENABLED: AtomicBool = AtomicBool::new(true);

fn sms_enabled() -> bool { SMS_ENABLED.load(Ordering::Relaxed) }

fn pairing_mode() -> &'static Mutex<Option<Arc<PairingMode>>> {
    PAIRING_MODE.get_or_init(|| Mutex::new(None))
}

fn notification_tx(
) -> &'static Mutex<Option<broadcast::Sender<transport::phone::NotificationEvent>>> {
    NOTIFICATION_TX.get_or_init(|| Mutex::new(None))
}

fn notification_cache() -> &'static Mutex<HashMap<String, protocol::NotificationPostedData>> {
    NOTIFICATION_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn device_event_tx() -> &'static Mutex<Option<broadcast::Sender<transport::phone::DeviceLiveEvent>>>
{
    DEVICE_EVENT_TX.get_or_init(|| Mutex::new(None))
}

fn share_request_tx() -> &'static Mutex<Option<mpsc::UnboundedSender<String>>> {
    SHARE_REQUEST_TX.get_or_init(|| Mutex::new(None))
}

fn pending_share_requests() -> &'static Mutex<Vec<String>> {
    PENDING_SHARE_REQUESTS.get_or_init(|| Mutex::new(Vec::new()))
}

/// Device identity persisted inside app-private storage (Milestone 9).
///
/// The UUID lives in a plain-text file at `storage_path/echo_device_id`, the
/// same persistence approach the desktop build uses, just rooted in app-private
/// storage instead of the working directory.
struct AndroidIdentityStore {
    path: PathBuf,
}

impl AndroidIdentityStore {
    fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

impl IdentityStore for AndroidIdentityStore {
    fn get_or_create_device_id(&self) -> uuid::Uuid {
        if let Ok(contents) = std::fs::read_to_string(&self.path) {
            if let Ok(id) = uuid::Uuid::parse_str(contents.trim()) {
                return id;
            }
        }
        let id = uuid::Uuid::new_v4();
        let _ = std::fs::write(&self.path, id.to_string());
        id
    }
}

/// Persistent Ed25519 keypair in app-private storage (Milestone 11).
///
/// Stored the same way as the desktop's [`FileKeyStore`] — lowercase hex of the
/// 32-byte seed — so both platforms share one persistence shape. TLS (M12) and
/// anchor trust (M13/M14) consume this keypair; here we just derive and log the
/// self-signed certificate's fingerprint so it's visible in Logcat at startup.
struct AndroidFileKeyStore {
    path: PathBuf,
}

impl AndroidFileKeyStore {
    fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

impl KeyStore for AndroidFileKeyStore {
    fn get_or_create_keypair(&self) -> ed25519_dalek::SigningKey {
        if let Ok(contents) = std::fs::read_to_string(&self.path) {
            if let Some(key) = keys::seed_from_hex(&contents) {
                return key;
            }
        }
        let key = keys::new_signing_key();
        let _ = std::fs::write(&self.path, keys::seed_hex(&key));
        key
    }
}

/// Build a status callback that forwards Rust `transport::phone` lifecycle
/// lines to a Kotlin object implementing `EchoStatusListener.onStatus(String)`.
///
/// The listener reference is held as a JNI *global* reference so it stays valid
/// after this JNI frame returns. Each report attaches the current OS thread to
/// the Java VM (as a daemon — no explicit detach needed), invokes `onStatus`,
/// and drops the env, so it is safe to call from any tokio worker thread.
fn build_status_sink(env: &mut JNIEnv, listener: jobject) -> Option<StatusSink> {
    if listener.is_null() {
        return None;
    }
    // Safety: `listener` is a non-null `jobject` passed from Kotlin and is a
    // valid local reference for the duration of this call.
    let local = unsafe { JObject::from_raw(listener) };
    let global: GlobalRef = env.new_global_ref(local).ok()?;
    let vm: JavaVM = env.get_java_vm().ok()?;

    Some(Arc::new(move |line: &str| {
        maybe_emit(&vm, &global, line);
    }))
}

/// Attach the current thread and call `listener.onStatus(line)` best-effort.
fn maybe_emit(vm: &JavaVM, callback: &GlobalRef, line: &str) {
    if let Ok(mut env) = vm.attach_current_thread_as_daemon() {
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
            return;
        }
        let msg = match env.new_string(line) {
            Ok(m) => m,
            Err(_) => return,
        };
        if let Ok(class) = env.get_object_class(callback) {
            let args = [JValue::Object(&msg)];
            let _ = env.call_method(callback, "onStatus", "(Ljava/lang/String;)V", &args);
            let _ = env.exception_clear();
            let _ = class;
        }
    }
}

fn android_video_thumbnail(
    vm: &JavaVM,
    path: &str,
    max_dimension: u32,
) -> std::io::Result<Vec<u8>> {
    let mut env = vm.attach_current_thread_as_daemon().map_err(jni_error)?;
    let retriever = env
        .new_object("android/media/MediaMetadataRetriever", "()V", &[])
        .map_err(jni_error)?;
    let source = env.new_string(path).map_err(jni_error)?;
    env.call_method(
        &retriever,
        "setDataSource",
        "(Ljava/lang/String;)V",
        &[JValue::Object(&source)],
    )
    .map_err(jni_error)?;
    let bitmap = env
        .call_method(
            &retriever,
            "getFrameAtTime",
            "(JI)Landroid/graphics/Bitmap;",
            &[JValue::Long(0), JValue::Int(2)],
        )
        .map_err(jni_error)?
        .l()
        .map_err(jni_error)?;
    if bitmap.is_null() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "video has no decodable frame",
        ));
    }
    let width = env
        .call_method(&bitmap, "getWidth", "()I", &[])
        .map_err(jni_error)?
        .i()
        .map_err(jni_error)? as u32;
    let height = env
        .call_method(&bitmap, "getHeight", "()I", &[])
        .map_err(jni_error)?
        .i()
        .map_err(jni_error)? as u32;
    let thumbnail = if max_dimension > 0 && width.max(height) > max_dimension {
        let scale = max_dimension as f32 / width.max(height) as f32;
        let scaled_width = ((width as f32 * scale).round() as i32).max(1);
        let scaled_height = ((height as f32 * scale).round() as i32).max(1);
        env.call_static_method(
            "android/graphics/Bitmap",
            "createScaledBitmap",
            "(Landroid/graphics/Bitmap;IIZ)Landroid/graphics/Bitmap;",
            &[
                JValue::Object(&bitmap),
                JValue::Int(scaled_width),
                JValue::Int(scaled_height),
                JValue::Bool(1),
            ],
        )
        .map_err(jni_error)?
        .l()
        .map_err(jni_error)?
    } else {
        bitmap
    };
    let output = env
        .new_object("java/io/ByteArrayOutputStream", "()V", &[])
        .map_err(jni_error)?;
    let jpeg = env
        .get_static_field(
            "android/graphics/Bitmap$CompressFormat",
            "JPEG",
            "Landroid/graphics/Bitmap$CompressFormat;",
        )
        .map_err(jni_error)?
        .l()
        .map_err(jni_error)?;
    let compressed = env
        .call_method(
            &thumbnail,
            "compress",
            "(Landroid/graphics/Bitmap$CompressFormat;ILjava/io/OutputStream;)Z",
            &[
                JValue::Object(&jpeg),
                JValue::Int(75),
                JValue::Object(&output),
            ],
        )
        .map_err(jni_error)?
        .z()
        .map_err(jni_error)?;
    if !compressed {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Android could not encode video frame",
        ));
    }
    let bytes = env
        .call_method(&output, "toByteArray", "()[B", &[])
        .map_err(jni_error)?
        .l()
        .map_err(jni_error)?;
    env.convert_byte_array(JByteArray::from(bytes))
        .map_err(jni_error)
}

fn jni_error(error: jni::errors::Error) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Other, error.to_string())
}

fn owned_jstring(env: &mut JNIEnv<'_>, value: JString<'_>) -> Option<String> {
    env.get_string(&value)
        .ok()
        .map(|value| value.to_string_lossy().into_owned())
}

/// Forward one notification from Android's NotificationListenerService into
/// the live phone connection, if Echo is currently running.
#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_postNotification<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
    id: JString<'local>,
    package_name: JString<'local>,
    app_name: JString<'local>,
    title: JString<'local>,
    body: JString<'local>,
    timestamp_unix: jlong,
    icon_base64: JString<'local>,
    can_reply: jboolean,
    actions_json: JString<'local>,
) {
    let (
        Some(id),
        Some(package_name),
        Some(app_name),
        Some(title),
        Some(body),
        Some(icon_base64),
        Some(actions_json),
    ) = (
        owned_jstring(&mut env, id),
        owned_jstring(&mut env, package_name),
        owned_jstring(&mut env, app_name),
        owned_jstring(&mut env, title),
        owned_jstring(&mut env, body),
        owned_jstring(&mut env, icon_base64),
        owned_jstring(&mut env, actions_json),
    )
    else {
        tracing::warn!("notification callback contained an invalid Java string");
        return;
    };
    let actions = serde_json::from_str::<Vec<Vec<String>>>(&actions_json)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|action| match action.as_slice() {
            [action_id, title] => Some(protocol::NotificationAction {
                action_id: action_id.clone(),
                title: title.clone(),
            }),
            _ => None,
        })
        .collect::<Vec<_>>();
    let notification = protocol::NotificationPostedData {
        id: id.clone(),
        package_name: package_name.clone(),
        app_name: app_name.clone(),
        title: title.clone(),
        body: body.clone(),
        timestamp_unix: timestamp_unix.max(0) as u64,
        app_icon_base64: (!icon_base64.is_empty()).then_some(icon_base64),
        can_reply: can_reply != 0,
        actions,
    };
    notification_cache()
        .lock()
        .unwrap()
        .insert(id.clone(), notification.clone());
    if let Some(sender) = notification_tx().lock().unwrap().as_ref().cloned() {
        let _ = sender.send(transport::phone::NotificationEvent {
            id,
            package_name,
            app_name,
            title,
            body,
            timestamp_unix: timestamp_unix.max(0) as u64,
            app_icon_base64: notification.app_icon_base64,
            can_reply: notification.can_reply,
            actions: notification.actions,
            dismissed: false,
        });
    }
}

/// Forward notification removal so connected desktops can remove it from
/// their live notification surfaces.
#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_dismissNotification<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
    id: JString<'local>,
) {
    let Some(id) = owned_jstring(&mut env, id) else {
        return;
    };
    notification_cache().lock().unwrap().remove(&id);
    if let Some(sender) = notification_tx().lock().unwrap().as_ref().cloned() {
        let _ = sender.send(transport::phone::NotificationEvent {
            id,
            package_name: String::new(),
            app_name: String::new(),
            title: String::new(),
            body: String::new(),
            timestamp_unix: 0,
            app_icon_base64: None,
            can_reply: false,
            actions: Vec::new(),
            dismissed: true,
        });
    }
}

#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_pushDeviceTelemetry<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
    telemetry_json: JString<'local>,
) {
    let Some(json) = owned_jstring(&mut env, telemetry_json) else {
        return;
    };
    match serde_json::from_str::<protocol::DeviceTelemetry>(&json) {
        Ok(telemetry) => {
            if let Some(sender) = device_event_tx().lock().unwrap().as_ref().cloned() {
                let _ = sender.send(transport::phone::DeviceLiveEvent::Telemetry(telemetry));
            }
        }
        Err(error) => tracing::warn!(%error, "invalid Android telemetry payload"),
    }
}

/// Ask the connected desktop to send its current Wi-Fi and power telemetry.
#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_requestComputerTelemetry<'local>(
    _env: JNIEnv<'local>,
    _this: JObject<'local>,
) {
    if let Some(sender) = device_event_tx().lock().unwrap().as_ref().cloned() {
        let _ = sender.send(transport::phone::DeviceLiveEvent::RequestComputerTelemetry);
    } else {
        tracing::debug!("computer telemetry requested before the phone event channel was ready");
    }
}

/// Ask the connected Windows desktop to lock its current workstation.
#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_requestRemoteLock<'local>(
    _env: JNIEnv<'local>,
    _this: JObject<'local>,
) {
    if let Some(sender) = device_event_tx().lock().unwrap().as_ref().cloned() {
        let _ = sender.send(transport::phone::DeviceLiveEvent::ActionRequest(
            protocol::QuickActionType::LockPc,
        ));
    } else {
        tracing::warn!("remote lock requested before the phone event channel was ready");
    }
}

#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_pushClipboardText<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
    text: JString<'local>,
) {
    let Some(text) = owned_jstring(&mut env, text) else {
        tracing::warn!("clipboard JNI callback could not read Android text");
        return;
    };
    tracing::info!(
        characters = text.chars().count(),
        "clipboard text reached Rust JNI bridge"
    );
    if let Some(sender) = device_event_tx().lock().unwrap().as_ref().cloned() {
        match sender.send(transport::phone::DeviceLiveEvent::ClipboardText(text)) {
            Ok(receivers) => tracing::info!(receivers, "clipboard text queued for phone transport"),
            Err(_) => tracing::warn!("clipboard text had no active phone transport receiver"),
        }
    } else {
        tracing::warn!("clipboard text arrived before the phone event channel was ready");
    }
}

fn jni_error_text(error: jni::errors::Error) -> String {
    jni_error(error).to_string()
}

fn jni_error_text_clear(env: &mut JNIEnv, error: jni::errors::Error) -> String {
    if env.exception_check().unwrap_or(false) {
        // Preserve the Java exception details in Logcat before clearing it;
        // otherwise JNI only reports the unhelpful "Java exception was thrown".
        let _ = env.exception_describe();
    }
    let _ = env.exception_clear();
    jni_error_text(error)
}

fn productivity_class<'local>(
    env: &mut JNIEnv<'local>,
    context: &JObject,
) -> Result<JClass<'local>, jni::errors::Error> {
    app_class(env, context, "com.echo.android.ProductivityProvider")
}

fn app_class<'local>(
    env: &mut JNIEnv<'local>,
    context: &JObject,
    class_name: &str,
) -> Result<JClass<'local>, jni::errors::Error> {
    let loader = env
        .call_method(context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
        .l()?;
    let name = env.new_string(class_name)?;
    let class = env
        .call_method(
            &loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&name)],
        )?
        .l()?;
    Ok(JClass::from(class))
}

fn build_productivity_provider(
    vm: Option<Arc<JavaVM>>,
    context: Option<GlobalRef>,
) -> Option<Arc<transport::phone::ProductivityProvider>> {
    let (Some(vm), Some(context)) = (vm, context) else {
        return None;
    };
    let sms_threads_vm = vm.clone();
    let sms_threads_context = context.clone();
    let sms_messages_vm = vm.clone();
    let sms_messages_context = context.clone();
    let sms_subscriptions_vm = vm.clone();
    let sms_subscriptions_context = context.clone();
    let send_sms_vm = vm.clone();
    let send_sms_context = context.clone();
    let call_log_vm = vm.clone();
    let call_log_context = context.clone();
    let telemetry_vm = vm.clone();
    let telemetry_context = context.clone();
    let quick_action_vm = vm.clone();
    let quick_action_context = context.clone();
    let clipboard_vm = vm.clone();
    let clipboard_context = context.clone();
    let show_phone_notification_vm = vm.clone();
    let show_phone_notification_context = context.clone();
    let notification_action_vm = vm;
    let notification_action_context = context;
    Some(Arc::new(transport::phone::ProductivityProvider {
        sms_threads: Arc::new(move |since_timestamp_unix| {
            if !sms_enabled() { return Err("SMS companion is disabled".to_owned()); }
            let mut env = sms_threads_vm
                .attach_current_thread_as_daemon()
                .map_err(jni_error_text)?;
            let provider = productivity_class(&mut env, sms_threads_context.as_obj())
                .map_err(|error| jni_error_text_clear(&mut env, error))?;
            let json = env
                .call_static_method(
                    &provider,
                    "smsThreads",
                    "(Landroid/content/Context;J)Ljava/lang/String;",
                    &[
                        JValue::Object(sms_threads_context.as_obj()),
                        JValue::Long(since_timestamp_unix.min(jlong::MAX as u64) as jlong),
                    ],
                )
                .map_err(|error| jni_error_text_clear(&mut env, error))?
                .l()
                .map_err(|error| jni_error_text_clear(&mut env, error))?;
            let json = env
                .get_string(&JString::from(json))
                .map_err(jni_error_text)?
                .to_string_lossy()
                .into_owned();
            serde_json::from_str(&json).map_err(|error| error.to_string())
        }),
        sms_messages: Arc::new(move |thread_id, since_timestamp_unix| {
            if !sms_enabled() { return Err("SMS companion is disabled".to_owned()); }
            let mut env = sms_messages_vm
                .attach_current_thread_as_daemon()
                .map_err(jni_error_text)?;
            let provider = productivity_class(&mut env, sms_messages_context.as_obj())
                .map_err(|error| jni_error_text_clear(&mut env, error))?;
            let thread_id = env.new_string(thread_id).map_err(jni_error_text)?;
            let json = env
                .call_static_method(
                    &provider,
                    "smsMessages",
                    "(Landroid/content/Context;Ljava/lang/String;J)Ljava/lang/String;",
                    &[
                        JValue::Object(sms_messages_context.as_obj()),
                        JValue::Object(&thread_id),
                        JValue::Long(since_timestamp_unix.min(jlong::MAX as u64) as jlong),
                    ],
                )
                .map_err(|error| jni_error_text_clear(&mut env, error))?
                .l()
                .map_err(|error| jni_error_text_clear(&mut env, error))?;
            let json = env
                .get_string(&JString::from(json))
                .map_err(jni_error_text)?
                .to_string_lossy()
                .into_owned();
            serde_json::from_str(&json).map_err(|error| error.to_string())
        }),
        sms_subscriptions: Arc::new(move || {
            if !sms_enabled() { return Err("SMS companion is disabled".to_owned()); }
            let mut env = sms_subscriptions_vm
                .attach_current_thread_as_daemon()
                .map_err(jni_error_text)?;
            let provider = productivity_class(&mut env, sms_subscriptions_context.as_obj())
                .map_err(|error| jni_error_text_clear(&mut env, error))?;
            let json = env
                .call_static_method(
                    &provider,
                    "smsSubscriptions",
                    "(Landroid/content/Context;)Ljava/lang/String;",
                    &[JValue::Object(sms_subscriptions_context.as_obj())],
                )
                .map_err(|error| jni_error_text_clear(&mut env, error))?
                .l()
                .map_err(|error| jni_error_text_clear(&mut env, error))?;
            let json = env
                .get_string(&JString::from(json))
                .map_err(jni_error_text)?
                .to_string_lossy()
                .into_owned();
            serde_json::from_str(&json).map_err(|error| error.to_string())
        }),
        send_sms: Arc::new(move |phone_number, message, subscription_id| {
            if !sms_enabled() { return Err("SMS companion is disabled".to_owned()); }
            let mut env = send_sms_vm
                .attach_current_thread_as_daemon()
                .map_err(jni_error_text)?;
            let bridge = app_class(
                &mut env,
                send_sms_context.as_obj(),
                "com.echo.android.EchoBridge",
            )
            .map_err(|error| jni_error_text_clear(&mut env, error))?;
            let phone_number = env.new_string(phone_number).map_err(jni_error_text)?;
            let message = env.new_string(message).map_err(jni_error_text)?;
            env.call_static_method(
                bridge,
                "sendSms",
                "(Ljava/lang/String;Ljava/lang/String;I)V",
                &[
                    JValue::Object(&phone_number),
                    JValue::Object(&message),
                    JValue::Int(subscription_id.unwrap_or(-1)),
                ],
            )
            .map_err(|error| jni_error_text_clear(&mut env, error))?;
            Ok(())
        }),
        call_log: Arc::new(move |since_timestamp_unix| {
            let mut env = call_log_vm
                .attach_current_thread_as_daemon()
                .map_err(jni_error_text)?;
            let provider = productivity_class(&mut env, call_log_context.as_obj())
                .map_err(|error| jni_error_text_clear(&mut env, error))?;
            let json = env
                .call_static_method(
                    &provider,
                    "callLog",
                    "(Landroid/content/Context;J)Ljava/lang/String;",
                    &[
                        JValue::Object(call_log_context.as_obj()),
                        JValue::Long(since_timestamp_unix.min(jlong::MAX as u64) as jlong),
                    ],
                )
                .map_err(|error| jni_error_text_clear(&mut env, error))?
                .l()
                .map_err(|error| jni_error_text_clear(&mut env, error))?;
            let json = env
                .get_string(&JString::from(json))
                .map_err(jni_error_text)?
                .to_string_lossy()
                .into_owned();
            serde_json::from_str(&json).map_err(|error| error.to_string())
        }),
        device_telemetry: Arc::new(move || {
            let mut env = telemetry_vm
                .attach_current_thread_as_daemon()
                .map_err(jni_error_text)?;
            let provider = app_class(
                &mut env,
                telemetry_context.as_obj(),
                "com.echo.android.DeviceIntegration",
            )
            .map_err(|error| jni_error_text_clear(&mut env, error))?;
            let json = env
                .call_static_method(
                    provider,
                    "collectTelemetry",
                    "(Landroid/content/Context;)Ljava/lang/String;",
                    &[JValue::Object(telemetry_context.as_obj())],
                )
                .map_err(|error| jni_error_text_clear(&mut env, error))?
                .l()
                .map_err(|error| jni_error_text_clear(&mut env, error))?;
            let json = env
                .get_string(&JString::from(json))
                .map_err(jni_error_text)?
                .to_string_lossy()
                .into_owned();
            serde_json::from_str(&json).map_err(|error| error.to_string())
        }),
        quick_action: Arc::new(move |action| {
            let mut env = quick_action_vm
                .attach_current_thread_as_daemon()
                .map_err(jni_error_text)?;
            let provider = app_class(
                &mut env,
                quick_action_context.as_obj(),
                "com.echo.android.DeviceIntegration",
            )
            .map_err(|error| jni_error_text_clear(&mut env, error))?;
            let action = env
                .new_string(match action {
                    protocol::QuickActionType::ToggleDoNotDisturb => "toggle_do_not_disturb",
                    protocol::QuickActionType::CycleSoundProfile => "cycle_sound_profile",
                    protocol::QuickActionType::ToggleMediaControls => "toggle_media_controls",
                    protocol::QuickActionType::FindMyPhone => "find_my_phone",
                    protocol::QuickActionType::LockPc => {
                        return Err("lock_pc is only available on the desktop endpoint".to_owned())
                    }
                })
                .map_err(jni_error_text)?;
            let message = env
                .call_static_method(
                    provider,
                    "performQuickAction",
                    "(Landroid/content/Context;Ljava/lang/String;)Ljava/lang/String;",
                    &[
                        JValue::Object(quick_action_context.as_obj()),
                        JValue::Object(&action),
                    ],
                )
                .map_err(|error| jni_error_text_clear(&mut env, error))?
                .l()
                .map_err(|error| jni_error_text_clear(&mut env, error))?;
            Ok(env
                .get_string(&JString::from(message))
                .map_err(jni_error_text)?
                .to_string_lossy()
                .into_owned())
        }),
        set_clipboard_text: Arc::new(move |text| {
            tracing::info!(
                characters = text.chars().count(),
                "desktop clipboard packet reached Android provider"
            );
            let mut env = clipboard_vm
                .attach_current_thread_as_daemon()
                .map_err(jni_error_text)?;
            let provider = app_class(
                &mut env,
                clipboard_context.as_obj(),
                "com.echo.android.DeviceIntegration",
            )
            .map_err(|error| jni_error_text_clear(&mut env, error))?;
            let text = env.new_string(text).map_err(jni_error_text)?;
            env.call_static_method(
                provider,
                "setClipboardText",
                "(Landroid/content/Context;Ljava/lang/String;)V",
                &[
                    JValue::Object(clipboard_context.as_obj()),
                    JValue::Object(&text),
                ],
            )
            .map_err(|error| jni_error_text_clear(&mut env, error))?;
            tracing::info!("Android clipboard provider accepted desktop text");
            Ok(())
        }),
        device_events: device_event_tx().lock().unwrap().clone(),
        notification_events: notification_tx().lock().unwrap().clone(),
        notification_snapshot: Some(Arc::new(|| {
            Ok(notification_cache()
                .lock()
                .unwrap()
                .values()
                .cloned()
                .collect())
        })),
        notification_action: Some(Arc::new(move |id, action_type| {
            let (kind, payload) = match action_type {
                protocol::NotificationActionType::Dismiss => ("DISMISS", String::new()),
                protocol::NotificationActionType::DismissAll => ("DISMISS_ALL", String::new()),
                protocol::NotificationActionType::Reply { text } => ("REPLY", text),
                protocol::NotificationActionType::ExecuteAction { action_id } => {
                    ("ACTION", action_id)
                }
            };
            let mut env = notification_action_vm
                .attach_current_thread_as_daemon()
                .map_err(jni_error_text)?;
            let class = app_class(
                &mut env,
                notification_action_context.as_obj(),
                "com.echo.android.EchoNotificationListenerService",
            )
            .map_err(|error| jni_error_text_clear(&mut env, error))?;
            let id = env.new_string(id).map_err(jni_error_text)?;
            let kind = env.new_string(kind).map_err(jni_error_text)?;
            let payload = env.new_string(payload).map_err(jni_error_text)?;
            let handled = env
                .call_static_method(
                    class,
                    "handleRemoteAction",
                    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Z",
                    &[
                        JValue::Object(&id),
                        JValue::Object(&kind),
                        JValue::Object(&payload),
                    ],
                )
                .map_err(|error| jni_error_text_clear(&mut env, error))?
                .z()
                .map_err(jni_error_text)?;
            if handled {
                Ok(())
            } else {
                Err("phone could not execute notification action".to_owned())
            }
        })),
        show_phone_notification: Some(Arc::new(move |id, app_name, title, body| {
            let mut env = show_phone_notification_vm
                .attach_current_thread_as_daemon()
                .map_err(jni_error_text)?;
            let provider = productivity_class(
                &mut env,
                show_phone_notification_context.as_obj(),
            )
            .map_err(|error| jni_error_text_clear(&mut env, error))?;
            let id = env.new_string(id).map_err(jni_error_text)?;
            let app_name = env.new_string(app_name).map_err(jni_error_text)?;
            let title = env.new_string(title).map_err(jni_error_text)?;
            let body = env.new_string(body).map_err(jni_error_text)?;
            env.call_static_method(
                &provider,
                "showPhoneNotification",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
                &[
                    JValue::Object(show_phone_notification_context.as_obj()),
                    JValue::Object(&id),
                    JValue::Object(&app_name),
                    JValue::Object(&title),
                    JValue::Object(&body),
                ],
            )
            .map_err(|error| jni_error_text_clear(&mut env, error))?;
            Ok(())
        })),
    }))
}

/// Start the phone-side Echo lifecycle on a background thread.
///
/// `storage_path` is the app-private directory (typically
/// `context.filesDir.absolutePath`); the device UUID is persisted to
/// `storage_path/echo_device_id`. Returns immediately — the role keeps running
/// until [`stopEchoService`] is called. `status`, if present, forwards the
/// same lifecycle lines Rust logs to Kotlin. The body never panics, so nothing
/// can unwind across the FFI boundary.
#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_startEchoService<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
    storage_path: jstring,
    device_name: jstring,
    listener: jobject,
    context: jobject,
) {
    // Copy the path out of the JNI frame into an owned Rust String before the
    // background thread starts, since the JNIEnv cannot outlive this call.
    let js = unsafe { JString::from_raw(storage_path) };
    let path = env
        .get_string(&js)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let js = unsafe { JString::from_raw(device_name) };
    let device_name = match env.get_string(&js) {
        Ok(value) => {
            let name = value.to_string_lossy().into_owned();
            if name.trim().is_empty() {
                tracing::warn!("Android supplied an empty device name; using fallback name");
                "Echo Phone".to_owned()
            } else {
                tracing::info!(%name, "Android supplied DeviceInfo name");
                name
            }
        }
        Err(error) => {
            tracing::warn!(%error, "Could not read Android device name; using fallback name");
            "Echo Phone".to_owned()
        }
    };
    let status = build_status_sink(&mut env, listener);
    let thumbnail_vm = env.get_java_vm().ok().map(Arc::new);
    let context = if context.is_null() {
        None
    } else {
        let local = unsafe { JObject::from_raw(context) };
        env.new_global_ref(local).ok()
    };
    start_phone_role(path, device_name, status, thumbnail_vm, context);
}

/// Spawn a thread that runs the shared phone role until shutdown fires.
fn start_phone_role(
    storage_path: String,
    device_name: String,
    status: Option<StatusSink>,
    thumbnail_vm: Option<Arc<JavaVM>>,
    productivity_context: Option<GlobalRef>,
) {
    // Make Rust logs visible in Logcat (idempotent; only the first call does
    // anything). Without this, tracing::info! from transport::phone is dropped.
    logcat::init();
    let mut guard = shutdown_tx().lock().unwrap();
    if guard.is_some() {
        // A role is already running; don't stack another listening socket.
        return;
    }
    let (tx, rx) = mpsc::unbounded_channel::<()>();
    *guard = Some(tx);
    let disconnect = Arc::new(Notify::new());
    *peer_disconnect().lock().unwrap() = Some(disconnect.clone());
    let (notification_sender, _) = broadcast::channel(128);
    *notification_tx().lock().unwrap() = Some(notification_sender);
    let (device_event_sender, _) = broadcast::channel(32);
    *device_event_tx().lock().unwrap() = Some(device_event_sender);
    let (share_sender, share_receiver) = mpsc::unbounded_channel();
    *share_request_tx().lock().unwrap() = Some(share_sender.clone());
    if let Ok(mut pending) = pending_share_requests().lock() {
        for path in pending.drain(..) {
            let _ = share_sender.send(path);
        }
    }

    let identity = AndroidIdentityStore::new(PathBuf::from(&storage_path).join("echo_device_id"));

    // Milestone 11: persistent keypair + self-signed cert; fingerprint logged at
    // startup (this same value is what M13/M14 pairing codes compare against).
    let keystore = AndroidFileKeyStore::new(PathBuf::from(&storage_path).join("echo_device_key"));
    let key = keystore.get_or_create_keypair();
    let cert = match transport::keys::build_self_signed_cert(&key) {
        Ok(cert) => {
            let fp = transport::keys::cert_fingerprint(cert.der().as_ref());
            tracing::info!(
                fingerprint = %transport::keys::fingerprint_hex(&fp),
                "device cert fingerprint"
            );
            cert
        }
        Err(e) => {
            tracing::error!(error = %e, "failed to build self-signed device cert; phone role cannot start");
            *shutdown_tx().lock().unwrap() = None;
            return;
        }
    };

    // Mutual-TLS server config (Milestone 12): accept-any client verifier for
    // now, replaced by trust enforcement in M13/M14.
    let tls_server = match transport::tls::server_config(&key, &cert) {
        Ok(c) => c,
        Err(e) => {
            tracing::error!(error = %e, "failed to build TLS server config; phone role cannot start");
            *shutdown_tx().lock().unwrap() = None;
            return;
        }
    };

    // M13 pairing gate: persists first-connect trust into app-private storage
    // (same JSON shape the desktop uses) and answers prompts via JNI control.
    let local_fp = transport::keys::cert_fingerprint(cert.der().as_ref());
    let pairing = PairingContext::new(
        local_fp,
        Arc::new(FileTrustStore::new(
            PathBuf::from(&storage_path).join("echo_trust"),
        )),
    );
    // Give the JNI confirm/reject buttons a live handle to the in-flight prompt.
    *pairing_control().lock().unwrap() = Some(pairing.control.clone());

    // Milestone 16: a shared pairing-mode window, stored globally so the
    // enablePairingMode JNI button can open it, and cloned into the phone role
    // so discovery/connect gate on it.
    let mode = Arc::new(transport::pairing_mode::PairingMode::new());
    *pairing_mode().lock().unwrap() = Some(mode.clone());
    let thumbnail_provider: Option<transport::phone::ThumbnailProvider> =
        thumbnail_vm.clone().map(|vm| {
            let provider: transport::phone::ThumbnailProvider =
                Arc::new(move |path: &str, max_dimension: u32| {
                    android_video_thumbnail(&vm, path, max_dimension)
                });
            provider
        });
    let productivity_provider =
        build_productivity_provider(thumbnail_vm.clone(), productivity_context);

    std::thread::Builder::new()
        .name("echo-phone-role".to_string())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(_) => {
                    *shutdown_tx().lock().unwrap() = None;
                    return;
                }
            };
            rt.block_on(transport::phone::run_phone_with_providers(
                &identity,
                &device_name,
                tls_server,
                rx,
                status,
                pairing,
                mode,
                thumbnail_provider,
                productivity_provider,
                Some(Arc::new(tokio::sync::Mutex::new(share_receiver))),
                Some(disconnect),
            ));
            *shutdown_tx().lock().unwrap() = None;
            *peer_disconnect().lock().unwrap() = None;
            *pairing_control().lock().unwrap() = None;
            *pairing_mode().lock().unwrap() = None;
            *notification_tx().lock().unwrap() = None;
            *device_event_tx().lock().unwrap() = None;
            *share_request_tx().lock().unwrap() = None;
        })
        .ok();
}

/// Signal the running phone role to stop and clear the global handle.
#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_stopEchoService<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
) {
    let _ = env;
    if let Some(tx) = shutdown_tx().lock().unwrap().take() {
        let _ = tx.send(());
    }
}

/// Disconnect the active desktop peer while keeping the phone role and its
/// foreground service alive for discovery and a later reconnect.
#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_disconnectPeer<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
) {
    let _ = env;
    if let Some(signal) = peer_disconnect().lock().unwrap().as_ref() {
        signal.notify_waiters();
    }
}

/// Ask the connected desktop to run its existing pull flow for a phone file.
/// This is only a control-plane request; file bytes still use the normal
/// desktop-initiated pull transfer.
#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_requestSharePull<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
    path: JString<'local>,
) {
    let Some(path) = owned_jstring(&mut env, path) else {
        return;
    };
    if path.trim().is_empty() {
        return;
    }
    let sent = share_request_tx()
        .lock()
        .ok()
        .and_then(|sender| sender.as_ref().map(|sender| sender.send(path.clone()).is_ok()))
        .unwrap_or(false);
    if !sent {
        if let Ok(mut pending) = pending_share_requests().lock() {
            pending.push(path);
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_listTrustedDevices<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
    storage_path: JString<'local>,
) -> jstring {
    let Some(storage_path) = owned_jstring(&mut env, storage_path) else {
        return std::ptr::null_mut();
    };
    let store = FileTrustStore::new(PathBuf::from(storage_path).join("echo_trust"));
    let devices = store
        .entries()
        .into_iter()
        .map(|(fingerprint, record)| {
            serde_json::json!({
                "fingerprint": fingerprint,
                "displayName": record.display_name,
                "deviceId": record.device_id.map(|id| id.to_string()),
                "pairedAt": record.paired_at,
            })
        })
        .collect::<Vec<_>>();
    env.new_string(serde_json::to_string(&devices).unwrap_or_else(|_| "[]".to_owned()))
        .map(|value| value.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_forgetTrustedDevice<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
    storage_path: JString<'local>,
    fingerprint: JString<'local>,
) {
    let (Some(storage_path), Some(fingerprint)) = (
        owned_jstring(&mut env, storage_path),
        owned_jstring(&mut env, fingerprint),
    ) else {
        return;
    };
    FileTrustStore::new(PathBuf::from(storage_path).join("echo_trust")).forget_hex(&fingerprint);
}

#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_updateTrustedDevice<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
    storage_path: JString<'local>,
    fingerprint: JString<'local>,
    display_name: JString<'local>,
) {
    let (Some(storage_path), Some(fingerprint), Some(display_name)) = (
        owned_jstring(&mut env, storage_path),
        owned_jstring(&mut env, fingerprint),
        owned_jstring(&mut env, display_name),
    ) else {
        return;
    };
    FileTrustStore::new(PathBuf::from(storage_path).join("echo_trust"))
        .rename_hex(&fingerprint, &display_name);
}

/// Toggle whether heartbeats are mirrored to the on-screen dev log.
///
/// Rust-side `transport::phone::HEARTBEAT_VISIBLE` gates only the *on-screen*
/// copy; Logcat always shows heartbeats. Kotlin's dev build "Log heartbeats"
/// checkbox drives this. There's no running service requirement here, so it can
/// be toggled from the activity before/while the service runs.
#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_setHeartbeatLogging<'local>(
    _env: JNIEnv<'local>,
    _this: JObject<'local>,
    enabled: jboolean,
) {
    transport::phone::set_heartbeat_visible(enabled != 0);
}

/// Enable or disable the SMS productivity surface without stopping the phone role.
#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_setSmsEnabled<'local>(
    _env: JNIEnv<'local>,
    _this: JObject<'local>,
    enabled: jboolean,
) {
    SMS_ENABLED.store(enabled != 0, Ordering::Relaxed);
}

/// Answer an in-flight first-connect pairing prompt by trusting the peer.
///
/// Safe to call only while the phone role is running and a `PairingRequired` is
/// pending; the empty display name makes the pairing gate fall back to its
/// default ("Unknown device") until a `DeviceInfo` supplies a real one.
#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_confirmPairing<'local>(
    _env: JNIEnv<'local>,
    _this: JObject<'local>,
) {
    if let Some(control) = pairing_control().lock().unwrap().as_ref() {
        control.confirm_pairing("");
    }
}

/// Answer an in-flight first-connect pairing prompt by refusing the peer. The
/// connection is torn down and not retried (a deliberate refusal).
#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_rejectPairing<'local>(
    _env: JNIEnv<'local>,
    _this: JObject<'local>,
) {
    if let Some(control) = pairing_control().lock().unwrap().as_ref() {
        control.reject_pairing();
    }
}

/// Milestone 16: open the shared pairing-mode window for `seconds`. While it is
/// open, discovery probes from unknown fingerprints are answered and a direct
/// TLS connect from an untrusted peer may show the pairing prompt. Once it
/// closes (or times out), unknown peers are ignored/rejected with no prompt.
#[no_mangle]
pub extern "system" fn Java_com_echo_android_EchoBridge_enablePairingMode<'local>(
    _env: JNIEnv<'local>,
    _this: JObject<'local>,
    seconds: jint,
) {
    let secs = if seconds < 0 { 0u64 } else { seconds as u64 };
    if let Some(mode) = pairing_mode().lock().unwrap().as_ref() {
        mode.open(Duration::from_secs(secs));
    }
}
