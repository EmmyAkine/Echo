package com.echo.android

import android.content.Context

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

    external fun startEchoService(storagePath: String, listener: EchoStatusListener, context: Context)
    external fun stopEchoService()
    external fun disconnectPeer()
    external fun requestSharePull(remotePath: String)
    external fun listTrustedDevices(storagePath: String): String
    external fun forgetTrustedDevice(storagePath: String, fingerprint: String)
    external fun updateTrustedDevice(storagePath: String, fingerprint: String, displayName: String)
    private external fun setHeartbeatLogging(enabled: Boolean)
    external fun setSmsEnabled(enabled: Boolean)
    external fun pushDeviceTelemetry(telemetryJson: String)
    external fun pushClipboardText(text: String)
    external fun sendSms(phoneNumber: String, message: String, subscriptionId: Int)
    external fun confirmPairing()
    external fun rejectPairing()
    external fun enablePairingMode(seconds: Int)
}
