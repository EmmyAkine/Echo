package com.echo.android

/** State exposed by the release UI until the production Echo runtime is wired in. */
data class ReleaseUiState(
    val connected: Boolean = false,
    val pairedPcName: String? = null,
    val pcWifiConnected: Boolean = false,
    val pcWifiLinkMbps: Int? = null,
    val pcBatteryLevel: Int? = null,
    val pcOnAcPower: Boolean = false,
    val pairingActive: Boolean = false,
    val pairingModeOpen: Boolean = false,
    val pairingScanCycle: Int = 0,
    val pairingConfirmationOpen: Boolean = false,
    val pairingCode: String? = null,
    val pendingPeerFingerprint: String? = null,
    val qrPairingTargetFingerprint: String? = null,
    val qrPairingTargetName: String? = null,
    val selectedFileName: String? = null,
    val transferProgress: Int = 0,
    val transferActive: Boolean = false,
    val transferHistory: List<ReceivedFile> = emptyList(),
    val serviceRunning: Boolean = false,
    val autoStartEnabled: Boolean = false,
    val darkMode: Boolean = true,
    val notificationsGranted: Boolean = false,
    val notificationAccessGranted: Boolean = false,
    val notificationSyncEnabled: Boolean = false,
    val fileAccessGranted: Boolean = false,
    val batteryOptimizationIgnored: Boolean = false,
    val clipboardSyncEnabled: Boolean = true,
    val smsEnabled: Boolean = true,
    val smsPermissionsGranted: Boolean = false,
    val callLogPermissionGranted: Boolean = false,
    val statusMessage: String = "Ready",
    val trustedPcs: List<TrustedPc> = emptyList(),
)

data class TrustedPc(
    val fingerprint: String,
    val displayName: String,
    val deviceId: String?,
    val pairedAt: Long,
)

data class ReceivedFile(
    val displayName: String,
    val absolutePath: String,
    val sizeBytes: Long,
    val completedAt: Long,
)

enum class ReleaseScreen(val label: String) {
    HOME("Home"),
    TRANSFERS("Transfers"),
    PAIRING("Pairing"),
    PERMISSIONS("Permissions"),
    SETTINGS("Settings"),
}
