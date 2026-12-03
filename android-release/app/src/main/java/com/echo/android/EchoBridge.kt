package com.echo.android

import android.content.Context
import android.telephony.SmsManager
import android.telephony.SubscriptionManager

fun interface EchoStatusListener {
    fun onStatus(line: String)
}

/** Native phone-role bridge shared with the proven android-app harness. */
object EchoBridge {
    init {
        System.loadLibrary("echo_android")
        // Release UI must stay quiet; heartbeat visibility is a dev-harness concern.
        setHeartbeatLogging(false)
    }

    external fun startEchoService(
        storagePath: String,
        deviceName: String,
        listener: EchoStatusListener,
        context: Context,
    )
    external fun stopEchoService()
    external fun requestSharePull(remotePath: String)
    external fun listTrustedDevices(storagePath: String): String
    external fun forgetTrustedDevice(storagePath: String, fingerprint: String)
    external fun updateTrustedDevice(storagePath: String, fingerprint: String, displayName: String)
    private external fun setHeartbeatLogging(enabled: Boolean)
    external fun setSmsEnabled(enabled: Boolean)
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
    external fun dismissNotification(id: String)
    external fun pushDeviceTelemetry(telemetryJson: String)
    external fun requestComputerTelemetry()
    external fun requestRemoteLock()
    external fun pushClipboardText(text: String)
    external fun confirmPairing()
    external fun rejectPairing()
    external fun enablePairingMode(seconds: Int)

    /** Send through Android's SMS provider; Rust calls this static method. */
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
