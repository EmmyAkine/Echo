package com.echo.release

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import com.echo.android.EchoBridge
import com.echo.android.DeviceIntegration
import com.echo.android.EchoLog
import com.echo.android.EchoShareLocation
import com.echo.android.EchoService
import org.json.JSONArray
import java.io.File

class MainActivity : ComponentActivity() {
    private var screen by mutableStateOf(ReleaseScreen.HOME)
    private var state by mutableStateOf(ReleaseUiState(statusMessage = "Ready"))
    private var showLockDialog by mutableStateOf(false)
    private var showSmsDisclosure by mutableStateOf(false)
    private var showPrivacyPolicy by mutableStateOf(false)
    private var statusListener: ((String) -> Unit)? = null
    private var pairingAfterRestart = false

    private val notificationPermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) {
        refreshPermissionState()
    }

    private val smsPermissions = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        refreshPermissionState()
        if (state.smsPermissionsGranted) {
            EchoBridge.setSmsEnabled(true)
            state = state.copy(smsEnabled = true)
        }
    }

    private val filePicker = registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri ?: return@registerForActivityResult
        stageFile(uri)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        applyNotificationDestination(intent)
        statusListener = { line -> runOnUiThread { applyStatus(line) } }
        EchoLog.addListener(statusListener!!)
        val autoStart = getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE)
            .getBoolean(EchoService.PREF_ECHO_ENABLED, false)
        val darkMode = getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE)
            .getBoolean("dark_mode", true)
        val prefs = getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE)
        state = state.copy(
            autoStartEnabled = autoStart,
            darkMode = darkMode,
            clipboardSyncEnabled = prefs.getBoolean("clipboard_sync_enabled", true),
            smsEnabled = prefs.getBoolean("sms_enabled", true),
            trustedPcs = loadTrustedPcs(),
        )
        EchoBridge.setSmsEnabled(state.smsEnabled)
        refreshPermissionState()
        if (autoStart && !EchoService.isRunning()) startEcho()

        setContent {
            EchoComposeApp(
                screen = screen,
                state = state,
                onNavigate = { screen = it },
                onSelectFile = { filePicker.launch(arrayOf("*/*")) },
                onLock = { showLockDialog = true },
                onUnavailableAction = { Toast.makeText(this, "Connect a PC first", Toast.LENGTH_SHORT).show() },
                onPermissions = ::openAppSettings,
                onRequestNotifications = ::requestNotificationPermission,
                onBatterySettings = ::openBatterySettings,
                onClipboardSyncChanged = ::setClipboardSyncEnabled,
                onSmsChanged = ::setSmsEnabled,
                onStartService = ::startEcho,
                onStopService = ::stopEcho,
                onAutoStartChanged = ::setAutoStartEnabled,
                onDarkModeChanged = ::setDarkModeEnabled,
                onClearTransferHistory = ::clearTransferHistory,
                onPrivacyPolicy = { showPrivacyPolicy = true },
                onStartPairing = ::openPairingMode,
                onAcceptPairing = {
                    EchoBridge.enablePairingMode(0)
                    state = state.copy(pairingConfirmationOpen = true, pairingModeOpen = false)
                },
                onConfirmPairing = {
                    EchoBridge.confirmPairing()
                    // A successful confirmation is the end of the temporary
                    // discovery window; do not leave pairing open for another
                    // unknown PC while this connection is becoming active.
                    EchoBridge.enablePairingMode(0)
                    state = state.copy(pairingConfirmationOpen = false, pairingModeOpen = false)
                },
                onRejectPairing = {
                    EchoBridge.rejectPairing()
                    EchoBridge.enablePairingMode(120)
                    state = state.copy(pairingActive = false, pairingConfirmationOpen = false, pairingModeOpen = true, pairingScanCycle = state.pairingScanCycle + 1, pairingCode = null)
                },
                onForgetTrustedPc = ::forgetTrustedPc,
            )

            if (showLockDialog) {
                AlertDialog(
                    onDismissRequest = { showLockDialog = false },
                    title = { Text("Lock ${state.pairedPcName ?: "your PC"}?") },
                    text = { Text("Windows will return to the lock screen while Echo keeps running in the background.") },
                    confirmButton = {
                        TextButton(onClick = { showLockDialog = false; Toast.makeText(this, "Lock command queued", Toast.LENGTH_SHORT).show() }) { Text("Lock PC") }
                    },
                    dismissButton = { TextButton(onClick = { showLockDialog = false }) { Text("Cancel") } },
                )
            }
            if (showSmsDisclosure) {
                AlertDialog(
                    onDismissRequest = { showSmsDisclosure = false },
                    title = { Text("SMS Companion disclosure") },
                    text = {
                        Text("If enabled, Echo reads and sends SMS only when you explicitly use the SMS Companion. The messages are transferred to your trusted PC over the local Echo connection and are not sent to a cloud relay. You can disable this at any time.")
                    },
                    confirmButton = {
                        TextButton(onClick = { showSmsDisclosure = false; smsPermissions.launch(arrayOf(Manifest.permission.READ_SMS, Manifest.permission.SEND_SMS)) }) { Text("Continue") }
                    },
                    dismissButton = { TextButton(onClick = { showSmsDisclosure = false }) { Text("Cancel") } },
                )
            }
            if (showPrivacyPolicy) {
                AlertDialog(
                    onDismissRequest = { showPrivacyPolicy = false },
                    title = { Text("Echo Privacy & Data") },
                    text = {
                        Text(
                            "Echo is a local PC companion. It processes device identity, trusted-device records, selected files, clipboard text when Clipboard Sync is enabled, and SMS data when SMS Companion is enabled.\n\nThese features transfer data only between this phone and a trusted PC over the Echo peer connection. Echo does not use advertising identifiers, cloud relays, or analytics for these features. Device identity, keys, and trusted-device records remain in app-private storage.\n\nYou control Clipboard Sync and SMS Companion from Permissions. Pairing requires your confirmation of the six-digit code. Files are selected through Android's system picker.",
                            modifier = androidx.compose.ui.Modifier.verticalScroll(rememberScrollState()),
                        )
                    },
                    confirmButton = { TextButton(onClick = { showPrivacyPolicy = false }) { Text("Done") } },
                )
            }
        }
    }

    override fun onResume() {
        super.onResume()
        refreshPermissionState()
        val running = EchoService.isRunning()
        if (running != state.serviceRunning) {
            state = state.copy(serviceRunning = running)
        }
    }

    override fun onNewIntent(intent: Intent?) {
        super.onNewIntent(intent)
        intent ?: return
        setIntent(intent)
        applyNotificationDestination(intent)
    }

    private fun applyNotificationDestination(intent: Intent) {
        screen = when (intent.getStringExtra("echo_destination")) {
            "PAIRING" -> ReleaseScreen.PAIRING
            "SETTINGS" -> ReleaseScreen.SETTINGS
            else -> screen
        }
    }

    private fun refreshPermissionState() {
        val notificationsGranted = Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
        val smsPermissionsGranted = checkSelfPermission(Manifest.permission.READ_SMS) == PackageManager.PERMISSION_GRANTED &&
            checkSelfPermission(Manifest.permission.SEND_SMS) == PackageManager.PERMISSION_GRANTED
        val power = getSystemService(POWER_SERVICE) as PowerManager
        state = state.copy(
            notificationsGranted = notificationsGranted,
            batteryOptimizationIgnored = power.isIgnoringBatteryOptimizations(packageName),
            smsPermissionsGranted = smsPermissionsGranted,
        )
    }

    private fun requestNotificationPermission() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        } else {
            openAppSettings()
        }
    }

    private fun openBatterySettings() {
        runCatching {
            startActivity(Intent(android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:$packageName")))
        }.onFailure { openAppSettings() }
    }

    private fun startEcho() {
        if (EchoService.isRunning()) return
        runCatching {
            ContextCompat.startForegroundService(this, Intent(this, EchoService::class.java))
        }.onSuccess {
            state = state.copy(serviceRunning = EchoService.isRunning(), statusMessage = "Starting Echo…")
        }.onFailure { error ->
            state = state.copy(serviceRunning = false, statusMessage = "Could not start Echo: ${error.message ?: "startup failed"}".take(48))
            Toast.makeText(this, "Could not start Echo", Toast.LENGTH_LONG).show()
        }
    }

    private fun stopEcho() {
        if (!EchoService.isRunning() && !state.serviceRunning) return
        EchoBridge.stopEchoService()
        stopService(Intent(this, EchoService::class.java))
        state = state.copy(serviceRunning = false, connected = false, pairingActive = false, pairingModeOpen = false, pairingConfirmationOpen = false, pairingCode = null, statusMessage = "Stopped")
    }

    private fun setAutoStartEnabled(enabled: Boolean) {
        getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE)
            .edit()
            .putBoolean(EchoService.PREF_ECHO_ENABLED, enabled)
            .apply()
        state = state.copy(autoStartEnabled = enabled)
    }

    private fun setDarkModeEnabled(enabled: Boolean) {
        getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE)
            .edit()
            .putBoolean("dark_mode", enabled)
            .apply()
        state = state.copy(darkMode = enabled)
    }

    private fun setClipboardSyncEnabled(enabled: Boolean) {
        DeviceIntegration.setClipboardSyncEnabled(this, enabled)
        state = state.copy(clipboardSyncEnabled = enabled)
    }

    private fun setSmsEnabled(enabled: Boolean) {
        if (enabled && !state.smsPermissionsGranted) {
            showSmsDisclosure = true
            return
        }
        getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE).edit().putBoolean("sms_enabled", enabled).apply()
        EchoBridge.setSmsEnabled(enabled)
        state = state.copy(smsEnabled = enabled)
    }

    private fun clearTransferHistory() {
        state = state.copy(transferHistory = emptyList())
    }

    private fun openPairingMode() {
        if (state.connected) {
            // The phone role owns the active peer connection. Restart it before
            // opening pairing so the current PC cannot remain attached while a
            // second PC is being added.
            pairingAfterRestart = true
            EchoBridge.stopEchoService()
            stopService(Intent(this, EchoService::class.java))
            state = state.copy(connected = false, serviceRunning = false, statusMessage = "Disconnecting current PC…")
            ContextCompat.startForegroundService(this, Intent(this, EchoService::class.java))
        } else if (!EchoService.isRunning()) {
            startEcho()
        } else {
            EchoBridge.enablePairingMode(120)
        }
        state = state.copy(pairingModeOpen = true, pairingScanCycle = state.pairingScanCycle + 1, pairingConfirmationOpen = false, pairingCode = null, statusMessage = "Pairing mode open")
        screen = ReleaseScreen.PAIRING
    }

    private fun applyStatus(line: String) {
        val normalized = line.lowercase()
        val progress = Regex("TRANSFER_PROGRESS\\s+\\S+\\s+(\\d+)/(\\d+)").find(line)?.let { match ->
            val done = match.groupValues[1].toLongOrNull() ?: 0L
            val total = match.groupValues[2].toLongOrNull() ?: 0L
            if (total == 0L) 0 else ((done * 100L) / total).toInt().coerceIn(0, 100)
        }
        val pairingCode = Regex("\\bcode=(\\d{6})\\b").find(line)?.groupValues?.get(1)
        val peerFingerprint = Regex("\\bpeer_fingerprint=([0-9a-fA-F]{64})\\b").find(line)?.groupValues?.get(1)
        val peerDeviceId = Regex("\\bdevice_id=([0-9a-fA-F-]{36})\\b").find(line)?.groupValues?.get(1)
        val peerName = Regex("\\bname=(.+)$").find(line)?.groupValues?.get(1)?.trim()?.takeIf { it.isNotEmpty() }
        val connected = when {
            normalized.contains("disconnected") -> false
            normalized.contains("connected") || normalized.contains("heartbeat") -> true
            else -> state.connected
        }
        val pairingActive = when {
            normalized.startsWith("pairing_required") -> true
            normalized.startsWith("pairing_confirmed") || normalized.startsWith("pairing_rejected") || normalized.startsWith("pairing_timeout") -> false
            else -> state.pairingActive
        }
        val pairingModeOpen = when {
            normalized.startsWith("pairing_mode_opened") -> true
            normalized.startsWith("pairing_mode_closed") -> false
            else -> state.pairingModeOpen
        }
        if (peerName != null) {
            state = state.copy(
                pairedPcName = peerName,
                trustedPcs = state.trustedPcs.map { pc ->
                    if (pc.fingerprint == state.pendingPeerFingerprint || pc.deviceId == peerDeviceId) pc.copy(displayName = peerName) else pc
                },
            )
            state.pendingPeerFingerprint?.let { fingerprint ->
                EchoBridge.updateTrustedDevice(filesDir.absolutePath, fingerprint, peerName)
            }
        }
        if (normalized.startsWith("pairing_confirmed")) {
            EchoBridge.enablePairingMode(0)
            state = state.copy(
                trustedPcs = loadTrustedPcs(),
                pairingActive = false,
                pairingConfirmationOpen = false,
                pairingModeOpen = false,
                pairingCode = null,
            )
        }
        state = state.copy(
            connected = connected,
            serviceRunning = EchoService.isRunning() || state.serviceRunning,
            pairingActive = pairingActive,
            pairingModeOpen = pairingModeOpen,
            pairingCode = pairingCode ?: state.pairingCode,
            pendingPeerFingerprint = peerFingerprint ?: state.pendingPeerFingerprint,
            statusMessage = line.substringAfter(':', line).trim().take(48),
            transferProgress = progress ?: if (normalized.startsWith("transfer_complete")) 100 else state.transferProgress,
            transferActive = if (progress != null) true else if (normalized.startsWith("transfer_complete") || normalized.startsWith("transfer_failed")) false else state.transferActive,
            transferHistory = if (normalized.startsWith("transfer_complete")) (listOf("File transfer completed") + state.transferHistory).take(20) else if (normalized.startsWith("transfer_failed")) (listOf("File transfer failed") + state.transferHistory).take(20) else state.transferHistory,
        )
        if (normalized.startsWith("ready") && pairingAfterRestart) {
            pairingAfterRestart = false
            EchoBridge.enablePairingMode(120)
            state = state.copy(pairingModeOpen = true, statusMessage = "Pairing mode open")
        }
    }

    private fun loadTrustedPcs(): List<TrustedPc> = runCatching {
        val array = JSONArray(EchoBridge.listTrustedDevices(filesDir.absolutePath))
        buildList {
            for (index in 0 until array.length()) {
                val item = array.getJSONObject(index)
                add(TrustedPc(item.optString("fingerprint"), item.optString("displayName", "Trusted PC"), item.optString("deviceId").takeIf { it.isNotEmpty() }, item.optLong("pairedAt")))
            }
        }
    }.getOrDefault(emptyList())

    private fun forgetTrustedPc(pc: TrustedPc) {
        EchoBridge.forgetTrustedDevice(filesDir.absolutePath, pc.fingerprint)
        state = state.copy(trustedPcs = state.trustedPcs.filterNot { it.fingerprint == pc.fingerprint })
    }

    private fun openAppSettings() {
        startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName")))
    }

    private fun stageFile(uri: Uri) {
        try {
            val targetDir = EchoShareLocation.directory(this)
            targetDir.mkdirs()
            val name = displayName(uri).ifBlank { "shared-${System.currentTimeMillis()}" }
            val target = uniqueTarget(targetDir, safeFileName(name))
            contentResolver.openInputStream(uri)?.use { input -> target.outputStream().use { output -> input.copyTo(output) } }
                ?: error("Could not open selected file")
            if (!EchoService.isRunning()) startEcho()
            EchoBridge.requestSharePull(EchoShareLocation.remotePath(target))
            state = state.copy(selectedFileName = target.name, transferProgress = 0, transferActive = true, statusMessage = "File sent to PC")
            Toast.makeText(this, "${target.name} sent to the connected PC", Toast.LENGTH_SHORT).show()
        } catch (error: Exception) {
            Toast.makeText(this, "Could not stage file: ${error.message}", Toast.LENGTH_LONG).show()
        }
    }

    private fun displayName(uri: Uri): String = contentResolver.query(uri, arrayOf("_display_name"), null, null, null)?.use { cursor ->
        if (cursor.moveToFirst()) cursor.getString(0).orEmpty() else ""
    } ?: uri.lastPathSegment.orEmpty()

    private fun safeFileName(name: String): String = name.replace(Regex("[\\\\/:*?\"<>|]"), "_").trim().ifBlank { "shared.bin" }

    private fun uniqueTarget(dir: File, name: String): File {
        var candidate = File(dir, name)
        if (!candidate.exists()) return candidate
        val base = candidate.nameWithoutExtension
        val extension = candidate.extension.takeIf { it.isNotEmpty() }?.let { ".${it}" }.orEmpty()
        var index = 1
        while (candidate.exists()) { candidate = File(dir, "$base-$index$extension"); index++ }
        return candidate
    }

    override fun onDestroy() {
        statusListener?.let(EchoLog::removeListener)
        statusListener = null
        super.onDestroy()
    }
}
