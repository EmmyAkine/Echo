package com.echo.android

import android.telephony.SmsManager
import android.telephony.SubscriptionManager
import android.util.Log

/**
 * Receives Rust-side phone-role lifecycle lines (the same ones logged to
 * Logcat) so a UI can surface them on screen during development.
 */
fun interface EchoStatusListener {
    fun onStatus(line: String)
}

/**
 * Kotlin front-end for the Rust `crates/android` JNI bridge.
 *
 * Dev build surface. [startEchoService] hands Kotlin's app-private storage path
 * plus an [EchoStatusListener] to Rust and spawns a background Rust thread that
 * runs the shared phone-side lifecycle (discovery -> `DeviceInfo` reply -> TCP
 * -> Hello/Pong heartbeat) — the same `transport::phone` code the desktop
 * `--simulate-phone` mode runs. The role keeps running until [stopEchoService]
 * fires Rust's shutdown channel.
 *
 * The JNI symbols these resolve to are
 * `Java_com_echo_android_EchoBridge_startEchoService` /
 * `..._stopEchoService`, in the library named `echo_android`
 * (libecho_android.so).
 */
object EchoBridge {
    private const val TAG = "EchoBridge"

    init {
        System.loadLibrary("echo_android")
        Log.d(TAG, "loaded libecho_android.so")
    }

    /**
     * Start the phone role, persisting the device UUID beneath `storagePath`
     * (typically `filesDir.absolutePath`). `listener` receives the same
     * lifecycle lines Rust logs to Logcat. Returns immediately; the role runs
     * on its own Rust thread until [stopEchoService] is called.
     */
    external fun startEchoService(storagePath: String, deviceName: String, listener: EchoStatusListener, context: android.content.Context)

    /** Stop the running phone role. */
    external fun stopEchoService()

    /**
     * Toggle whether the phone role mirrors heartbeat lines to the on-screen
     * dev log (Rust `transport::phone::HEARTBEAT_VISIBLE`). Off by default so
     * pings don't flood the UI; Logcat always shows them regardless.
     */
    external fun setHeartbeatLogging(enabled: Boolean)

    /**
     * Answer an in-flight first-connect pairing prompt by trusting the peer
     * (Rust Java_com_echo_android_EchoBridge_confirmPairing).
     */
    external fun confirmPairing()

    /** Answer an in-flight first-connect pairing prompt by refusing the peer. */
    external fun rejectPairing()

    /**
     * Milestone 16: open the shared pairing-mode window for `seconds` on the
     * Rust phone role (Java_com_echo_android_EchoBridge_enablePairingMode).
     * While open, discovery probes / connects from untrusted peers may pair;
     * once it closes they are ignored/rejected with no prompt.
     */
    external fun enablePairingMode(seconds: Int)

    /** Forward a posted Android notification to the connected desktop. */
    external fun postNotification(
        id: String,
        packageName: String,
        appName: String,
        title: String,
        body: String,
        timestampUnix: Long,
        iconBase64: String,
        canReply: Boolean,
        actionsJson: String,
    )

    /** Forward notification removal to the connected desktop. */
    external fun dismissNotification(id: String)

    /** Publish a device telemetry snapshot to the active desktop connection. */
    external fun pushDeviceTelemetry(telemetryJson: String)

    /** Publish newly copied phone text to the active desktop connection. */
    external fun pushClipboardText(text: String)

    /** Queue an SMS through the selected subscription, or Android's default when absent. */
    @Suppress("DEPRECATION")
    @JvmStatic
    fun sendSms(phoneNumber: String, message: String, subscriptionId: Int) {
        require(phoneNumber.isNotBlank()) { "phone number must not be empty" }
        require(message.isNotBlank()) { "SMS message must not be empty" }

        val smsManager = if (subscriptionId == SubscriptionManager.INVALID_SUBSCRIPTION_ID) {
            SmsManager.getDefault()
        } else {
            SmsManager.getSmsManagerForSubscriptionId(subscriptionId)
        }
        val parts = smsManager.divideMessage(message)
        if (parts.size > 1) {
            smsManager.sendMultipartTextMessage(phoneNumber, null, parts, null, null)
        } else {
            smsManager.sendTextMessage(phoneNumber, null, message, null, null)
        }
        ProductivityProvider.invalidateSmsCache()
    }
}
