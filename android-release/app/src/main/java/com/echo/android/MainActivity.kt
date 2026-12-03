package com.echo.android

import android.Manifest
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ComponentName
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.PowerManager
import android.provider.DocumentsContract
import android.provider.Settings
import android.webkit.MimeTypeMap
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
import androidx.core.content.FileProvider
import com.echo.android.EchoBridge
import com.echo.android.DeviceIntegration
import com.echo.android.EchoLog
import com.echo.android.EchoNotificationListenerService
import com.echo.android.EchoShareLocation
import com.echo.android.EchoService
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.codescanner.GmsBarcodeScannerOptions
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

class MainActivity : ComponentActivity() {
    private var screen by mutableStateOf(ReleaseScreen.HOME)
    private var state by mutableStateOf(ReleaseUiState(statusMessage = "Ready"))
    private var showLockDialog by mutableStateOf(false)
    private var showSmsDisclosure by mutableStateOf(false)
    private var showPrivacyPolicy by mutableStateOf(false)
    private var statusListener: ((String) -> Unit)? = null
    private var pairingAfterRestart = false
    private var stopRequested = false
    private var echoStoppedReceiverRegistered = false

    private val echoStoppedReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: android.content.Context, intent: Intent) {
            when (intent.action) {
                EchoService.ACTION_ECHO_STOPPED -> {
                    stopRequested = true
                    state = state.copy(
                        autoStartEnabled = false,
                        serviceRunning = false,
                        connected = false,
                        pairingActive = false,
                        pairingConfirmationOpen = false,
                        pairingModeOpen = false,
                        pairingCode = null,
                        statusMessage = "Echo stopped",
                    )
                }
                EchoService.ACTION_ECHO_STARTED -> {
                    stopRequested = false
                    state = state.copy(
                        autoStartEnabled = getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE)
                            .getBoolean(EchoService.PREF_ECHO_ENABLED, false),
                        serviceRunning = true,
                        connected = false,
                        statusMessage = "Starting Echo…",
                    )
                }
            }
        }
    }

    private val notificationPermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) {
        refreshPermissionState()
    }

    private val storagePermissions = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        refreshPermissionState()
    }

    private val smsPermissions = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        refreshPermissionState()
        if (state.smsPermissionsGranted) {
            state = state.copy(smsEnabled = true)
            getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE).edit()
                .putBoolean(EchoService.PREF_SMS_ENABLED, true)
                .apply()
        }
        applySmsRuntimeState()
    }

    private val callLogPermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) {
        refreshPermissionState()
    }

    private val filePicker = registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) stageFiles(uris)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        applyNotificationDestination(intent)
        statusListener = { line -> runOnUiThread { applyStatus(line) } }
        val requestedAutoStart = getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE)
            .getBoolean(EchoService.PREF_ECHO_ENABLED, false)
        val autoStart = requestedAutoStart && EchoService.canUseBackgroundService(this)
        if (requestedAutoStart && !autoStart) EchoService.setBackgroundServiceEnabled(this, false)
        val darkMode = getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE)
            .getBoolean(EchoService.PREF_DARK_MODE, true)
        val prefs = getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE)
        state = state.copy(
            autoStartEnabled = autoStart,
            darkMode = darkMode,
            clipboardSyncEnabled = prefs.getBoolean(EchoService.PREF_CLIPBOARD_SYNC_ENABLED, true),
            smsEnabled = prefs.getBoolean(EchoService.PREF_SMS_ENABLED, true),
            transferHistory = loadTransferHistory(prefs),
            trustedPcs = loadTrustedPcs(),
        )
        refreshPermissionState()
        applySmsRuntimeState()
        EchoLog.addListener(statusListener!!)
        if (autoStart && !EchoService.isRunning() && EchoService.shouldRecoverBackgroundService(this)) startEcho()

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
                onNotificationAccessSettings = ::openNotificationAccessSettings,
                onFileAccess = ::openFileAccessSettings,
                onBatterySettings = ::openBatterySettings,
                onClipboardSyncChanged = ::setClipboardSyncEnabled,
                onSmsChanged = ::setSmsEnabled,
                onCallLogAccess = ::requestCallLogAccess,
                onStartService = { startEcho(redirectToPairing = state.trustedPcs.isEmpty()) },
                onStopEcho = ::stopEcho,
                onAutoStartChanged = ::setAutoStartEnabled,
                onDarkModeChanged = ::setDarkModeEnabled,
                onClearTransferHistory = ::clearTransferHistory,
                onOpenReceivedFile = ::openReceivedFile,
                onOpenReceivedFileLocation = ::openReceivedFileLocation,
                onShareReceivedFile = ::shareReceivedFile,
                onPrivacyPolicy = { showPrivacyPolicy = true },
                onStartPairing = { openPairingMode() },
                onScanQr = ::startQrScanner,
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
                    state = state.copy(pairingConfirmationOpen = false, pairingModeOpen = false, qrPairingTargetFingerprint = null, qrPairingTargetName = null)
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
                        TextButton(onClick = {
                            showLockDialog = false
                            state = state.copy(statusMessage = "Locking PC…")
                            EchoBridge.requestRemoteLock()
                        }) { Text("Lock PC") }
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
                        TextButton(onClick = { showSmsDisclosure = false; smsPermissions.launch(arrayOf(Manifest.permission.READ_SMS, Manifest.permission.RECEIVE_SMS, Manifest.permission.SEND_SMS, Manifest.permission.READ_PHONE_STATE)) }) { Text("Continue") }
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
                            "Echo is a local PC companion. It processes device identity, trusted-device records, selected files, clipboard text when Clipboard Sync is enabled, SMS data when SMS Companion is enabled, and call history when Call history access is enabled.\n\nThese features transfer data only between this phone and a trusted PC over the Echo peer connection. Echo does not use advertising identifiers, cloud relays, or analytics for these features. Device identity, keys, and trusted-device records remain in app-private storage.\n\nYou control Clipboard Sync, SMS Companion, and Call history access from Permissions. Pairing requires your confirmation of the six-digit code. Files are selected through Android's system picker.",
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
        applySmsRuntimeState()
        if (state.autoStartEnabled && !state.batteryOptimizationIgnored) {
            EchoService.setBackgroundServiceEnabled(this, false)
            state = state.copy(autoStartEnabled = false)
        }
        refreshConnectionSnapshot()
    }

    override fun onStart() {
        super.onStart()
        val filter = IntentFilter().apply {
            addAction(EchoService.ACTION_ECHO_STOPPED)
            addAction(EchoService.ACTION_ECHO_STARTED)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            registerReceiver(echoStoppedReceiver, filter, RECEIVER_NOT_EXPORTED)
        } else {
            @Suppress("DEPRECATION")
            registerReceiver(echoStoppedReceiver, filter)
        }
        echoStoppedReceiverRegistered = true
    }

    override fun onStop() {
        if (echoStoppedReceiverRegistered) {
            unregisterReceiver(echoStoppedReceiver)
            echoStoppedReceiverRegistered = false
        }
        super.onStop()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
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
        val notificationAccessGranted = hasNotificationAccess()
        // Notification Access is the source of truth. The old release added a
        // second preference gate which defaulted to false, so already-granted
        // listeners silently stopped forwarding notifications.
        val notificationSyncEnabled = notificationAccessGranted
        val smsPermissionsGranted = checkSelfPermission(Manifest.permission.READ_SMS) == PackageManager.PERMISSION_GRANTED &&
            checkSelfPermission(Manifest.permission.RECEIVE_SMS) == PackageManager.PERMISSION_GRANTED &&
            checkSelfPermission(Manifest.permission.SEND_SMS) == PackageManager.PERMISSION_GRANTED &&
            checkSelfPermission(Manifest.permission.READ_PHONE_STATE) == PackageManager.PERMISSION_GRANTED
        val callLogPermissionGranted = checkSelfPermission(Manifest.permission.READ_CALL_LOG) == PackageManager.PERMISSION_GRANTED
        val power = getSystemService(POWER_SERVICE) as PowerManager
        state = state.copy(
            notificationsGranted = notificationsGranted,
            notificationAccessGranted = notificationAccessGranted,
            notificationSyncEnabled = notificationSyncEnabled,
            fileAccessGranted = hasFileAccess(),
            batteryOptimizationIgnored = power.isIgnoringBatteryOptimizations(packageName),
            smsPermissionsGranted = smsPermissionsGranted,
            callLogPermissionGranted = callLogPermissionGranted,
        )
    }

    /** Rehydrate a running service after this activity missed its peer-info event. */
    private fun refreshConnectionSnapshot() {
        val running = EchoService.isRunning() && !stopRequested
        val connected = running && EchoService.isConnected()
        val liveName = EchoService.connectedPcName()
            ?: state.pairedPcName
            ?: state.trustedPcs.singleOrNull()?.displayName
        state = state.copy(
            serviceRunning = running,
            connected = connected,
            pairedPcName = if (connected) liveName else state.pairedPcName,
        )
    }

    private fun requestNotificationPermission() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        } else {
            openAppSettings()
        }
    }

    private fun openNotificationAccessSettings() {
        startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS))
    }

    private fun hasNotificationAccess(): Boolean = getSystemService(android.app.NotificationManager::class.java)
        .isNotificationListenerAccessGranted(ComponentName(this, EchoNotificationListenerService::class.java))

    private fun openFileAccessSettings() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            runCatching {
                startActivity(Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:$packageName")))
            }.onFailure { openAppSettings() }
        } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            storagePermissions.launch(arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE, Manifest.permission.WRITE_EXTERNAL_STORAGE))
        }
    }

    private fun hasFileAccess(): Boolean = when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.R -> Environment.isExternalStorageManager()
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.M -> checkSelfPermission(Manifest.permission.READ_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED
        else -> true
    }

    private fun openBatterySettings() {
        runCatching {
            startActivity(Intent(android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:$packageName")))
        }.onFailure { openAppSettings() }
    }

    private fun startQrScanner() {
        val options = GmsBarcodeScannerOptions.Builder()
            .setBarcodeFormats(Barcode.FORMAT_QR_CODE)
            .enableAutoZoom()
            .build()
        GmsBarcodeScanning.getClient(this, options)
            .startScan()
            .addOnSuccessListener { barcode -> handleQrPayload(barcode.rawValue) }
            .addOnCanceledListener { }
            .addOnFailureListener { error ->
                Toast.makeText(this, "Could not scan QR code: ${error.message ?: "scanner unavailable"}", Toast.LENGTH_LONG).show()
            }
    }

    private fun handleQrPayload(rawValue: String?) {
        val raw = rawValue?.trim().orEmpty()
        if (raw.isEmpty()) {
            Toast.makeText(this, "The QR code did not contain an Echo pairing target", Toast.LENGTH_LONG).show()
            return
        }
        val uri = runCatching { Uri.parse(raw) }.getOrNull()
        val pairingUri = uri?.takeIf { parsed ->
            parsed.scheme.equals("echo", ignoreCase = true) &&
                parsed.host.equals("pair", ignoreCase = true)
        }
        val json = if (raw.startsWith("{")) runCatching { JSONObject(raw) }.getOrNull() else null
        val fingerprint = when {
            json != null -> json.optString("fingerprint").takeIf { it.isNotBlank() }
            pairingUri != null -> pairingUri.getQueryParameter("fingerprint")
            raw.matches(Regex("(?i)[0-9a-f]{64}")) -> raw
            else -> null
        }?.lowercase()?.takeIf { it.matches(Regex("[0-9a-f]{64}")) }
        val displayName = when {
            json != null -> json.optString("name").takeIf { it.isNotBlank() }
            pairingUri != null -> pairingUri.getQueryParameter("name")?.takeIf { it.isNotBlank() }
            else -> null
        }
        if (fingerprint == null) {
            Toast.makeText(this, "This is not a valid Echo pairing QR code", Toast.LENGTH_LONG).show()
            return
        }
        state = state.copy(
            pairedPcName = displayName ?: state.pairedPcName,
            qrPairingTargetFingerprint = fingerprint,
            qrPairingTargetName = displayName,
            statusMessage = "QR target found${displayName?.let { ": $it" } ?: ""}",
        )
        Toast.makeText(this, "QR target found${displayName?.let { " — $it" } ?: ""}", Toast.LENGTH_SHORT).show()
        openPairingMode(clearQrTarget = false)
    }

    private fun startEcho(redirectToPairing: Boolean = false) {
        stopRequested = false
        if (EchoService.isRunning()) return
        runCatching {
            ContextCompat.startForegroundService(this, Intent(this, EchoService::class.java))
        }.onSuccess {
            state = state.copy(serviceRunning = true, statusMessage = "Starting Echo…")
            if (redirectToPairing && !EchoService.isConnected()) {
                screen = ReleaseScreen.PAIRING
            }
        }.onFailure { error ->
            state = state.copy(serviceRunning = false, statusMessage = "Could not start Echo: ${error.message ?: "startup failed"}".take(48))
            Toast.makeText(this, "Could not start Echo", Toast.LENGTH_LONG).show()
        }
    }

    private fun stopEcho() {
        if (stopRequested) return
        if (!EchoService.isRunning() && !state.serviceRunning) return
        stopRequested = true
        EchoService.setBackgroundServiceEnabled(this, false)
        EchoService.markExplicitStop(this)
        // Rust sends Goodbye before the Android service is torn down.
        EchoBridge.stopEchoService()
        stopService(Intent(this, EchoService::class.java))
        EchoService.markPeerDisconnected()
        state = state.copy(autoStartEnabled = false, serviceRunning = false, connected = false, pairingActive = false, pairingConfirmationOpen = false, pairingModeOpen = false, pairingCode = null, qrPairingTargetFingerprint = null, qrPairingTargetName = null, statusMessage = "Echo stopped")
    }

    private fun setAutoStartEnabled(enabled: Boolean) {
        if (enabled && !state.batteryOptimizationIgnored) {
            Toast.makeText(this, "Enable Background Service & Battery in Access first", Toast.LENGTH_LONG).show()
            screen = ReleaseScreen.PERMISSIONS
            return
        }
        EchoService.setBackgroundServiceEnabled(this, enabled)
        state = state.copy(autoStartEnabled = enabled)
    }

    private fun setDarkModeEnabled(enabled: Boolean) {
        getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE)
            .edit()
            .putBoolean(EchoService.PREF_DARK_MODE, enabled)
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
        getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE).edit().putBoolean(EchoService.PREF_SMS_ENABLED, enabled).apply()
        state = state.copy(smsEnabled = enabled)
        applySmsRuntimeState()
    }

    private fun requestCallLogAccess() {
        if (!state.callLogPermissionGranted) {
            callLogPermission.launch(Manifest.permission.READ_CALL_LOG)
        }
    }

    private fun clearTransferHistory() {
        state = state.copy(transferHistory = emptyList())
        getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE).edit()
            .remove(EchoService.PREF_TRANSFER_HISTORY)
            .apply()
    }

    private fun applySmsRuntimeState() {
        EchoBridge.setSmsEnabled(state.smsEnabled && state.smsPermissionsGranted)
    }

    private fun loadTransferHistory(prefs: android.content.SharedPreferences): List<ReceivedFile> = runCatching {
        val stored = JSONArray(prefs.getString(EchoService.PREF_TRANSFER_HISTORY, "[]"))
        buildList {
            for (index in 0 until stored.length()) {
                val item = stored.optJSONObject(index) ?: continue
                val name = item.optString("displayName").trim()
                val path = item.optString("absolutePath").trim()
                if (name.isNotEmpty() && path.isNotEmpty()) {
                    add(
                        ReceivedFile(
                            displayName = name,
                            absolutePath = path,
                            sizeBytes = item.optLong("sizeBytes", 0L),
                            completedAt = item.optLong("completedAt", 0L),
                        ),
                    )
                }
            }
        }
    }.getOrDefault(emptyList())

    private fun saveTransferHistory(history: List<ReceivedFile>) {
        val stored = JSONArray()
        history.take(20).forEach { file ->
            stored.put(
                JSONObject()
                    .put("displayName", file.displayName)
                    .put("absolutePath", file.absolutePath)
                    .put("sizeBytes", file.sizeBytes)
                    .put("completedAt", file.completedAt),
            )
        }
        getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE).edit()
            .putString(EchoService.PREF_TRANSFER_HISTORY, stored.toString())
            .apply()
    }

    private fun appendTransferHistory(file: ReceivedFile) {
        val history = (listOf(file) + state.transferHistory.filterNot { it.absolutePath == file.absolutePath }).take(20)
        state = state.copy(transferHistory = history)
        saveTransferHistory(history)
    }

    private fun openReceivedFile(received: ReceivedFile) {
        val file = File(received.absolutePath)
        if (!file.isFile) {
            Toast.makeText(this, "This received file is no longer available", Toast.LENGTH_SHORT).show()
            return
        }
        val uri = runCatching { FileProvider.getUriForFile(this, "$packageName.fileprovider", file) }.getOrElse {
            EchoLog.report("could not expose received file for opening: ${it.message}")
            Toast.makeText(this, "Echo could not open this file", Toast.LENGTH_SHORT).show()
            return
        }
        val mimeType = MimeTypeMap.getSingleton()
            .getMimeTypeFromExtension(file.extension.lowercase())
            ?: "application/octet-stream"
        val viewIntent = Intent(Intent.ACTION_VIEW)
            .setDataAndType(uri, mimeType)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        viewIntent.clipData = ClipData.newRawUri(received.displayName, uri)
        runCatching { startActivity(viewIntent) }.onFailure {
            Toast.makeText(this, "No app can open ${received.displayName}", Toast.LENGTH_SHORT).show()
        }
    }

    private fun openReceivedFileLocation(received: ReceivedFile) {
        val folder = File(received.absolutePath).parentFile
        val externalRoot = File("/storage/emulated/0")
        if (folder == null || !folder.absolutePath.startsWith("${externalRoot.absolutePath}/")) {
            Toast.makeText(this, "Echo cannot open this file location", Toast.LENGTH_SHORT).show()
            return
        }
        val relativePath = folder.absolutePath.removePrefix("${externalRoot.absolutePath}/")
        val folderUri = DocumentsContract.buildDocumentUri(
            "com.android.externalstorage.documents",
            "primary:$relativePath",
        )
        val directIntent = Intent(Intent.ACTION_VIEW)
            .setDataAndType(folderUri, DocumentsContract.Document.MIME_TYPE_DIR)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        runCatching { startActivity(directIntent) }.onFailure {
            val picker = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                picker.putExtra(DocumentsContract.EXTRA_INITIAL_URI, folderUri)
            }
            runCatching { startActivity(picker) }.onFailure {
                Toast.makeText(this, "No file manager is available", Toast.LENGTH_SHORT).show()
            }
        }
    }

    private fun shareReceivedFile(received: ReceivedFile) {
        val file = File(received.absolutePath)
        if (!file.isFile) {
            Toast.makeText(this, "This received file is no longer available", Toast.LENGTH_SHORT).show()
            return
        }
        val uri = runCatching { FileProvider.getUriForFile(this, "$packageName.fileprovider", file) }.getOrElse {
            EchoLog.report("could not expose received file for sharing: ${it.message}")
            Toast.makeText(this, "Echo could not share this file", Toast.LENGTH_SHORT).show()
            return
        }
        val mimeType = MimeTypeMap.getSingleton()
            .getMimeTypeFromExtension(file.extension.lowercase())
            ?: "application/octet-stream"
        val shareIntent = Intent(Intent.ACTION_SEND)
            .setType(mimeType)
            .putExtra(Intent.EXTRA_STREAM, uri)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            .also { it.clipData = ClipData.newRawUri(received.displayName, uri) }
        startActivity(
            Intent.createChooser(
                shareIntent,
                "Share ${received.displayName}",
            ),
        )
    }

    private fun openPairingMode(clearQrTarget: Boolean = true) {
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
            pairingAfterRestart = true
            startEcho()
        } else {
            EchoBridge.enablePairingMode(120)
        }
        state = state.copy(
            pairingModeOpen = true,
            pairingScanCycle = state.pairingScanCycle + 1,
            pairingConfirmationOpen = false,
            pairingCode = null,
            qrPairingTargetFingerprint = if (clearQrTarget) null else state.qrPairingTargetFingerprint,
            qrPairingTargetName = if (clearQrTarget) null else state.qrPairingTargetName,
            statusMessage = if (clearQrTarget) "Pairing mode open" else "Scanning for QR target",
        )
        screen = ReleaseScreen.PAIRING
    }

    private fun applyStatus(line: String) {
        val normalized = line.lowercase()
        fun statusValue(key: String): String? =
            Regex("\\b$key=([^\\s]+)").find(line)?.groupValues?.get(1)

        val progress = Regex("TRANSFER_PROGRESS\\s+\\S+\\s+(\\d+)/(\\d+)").find(line)?.let { match ->
            val done = match.groupValues[1].toLongOrNull() ?: 0L
            val total = match.groupValues[2].toLongOrNull() ?: 0L
            if (total == 0L) 0 else ((done * 100L) / total).toInt().coerceIn(0, 100)
        }
        val pairingCode = Regex("\\bcode=(\\d{6})\\b").find(line)?.groupValues?.get(1)
        val peerFingerprint = Regex("\\bpeer_fingerprint=([0-9a-fA-F]{64})\\b").find(line)?.groupValues?.get(1)
        val peerDeviceId = Regex("\\bdevice_id=([0-9a-fA-F-]{36})\\b").find(line)?.groupValues?.get(1)
        val peerName = Regex("\\bname=(.+)$").find(line)?.groupValues?.get(1)?.trim()?.takeIf { it.isNotEmpty() }
        val receivedPath = Regex("(?i)^TRANSFER_RECEIVED\\s+transfer_id=\\S+\\s+path=(.+)$")
            .find(line)?.groupValues?.get(1)?.trim()
        val transferHistoryEntry = receivedPath?.takeIf { it.isNotEmpty() }?.let { path ->
            val file = File(path)
            ReceivedFile(
                displayName = file.name.ifBlank { "Received file" },
                absolutePath = file.absolutePath,
                sizeBytes = file.length(),
                completedAt = System.currentTimeMillis(),
            )
        }
        val pcTelemetry = normalized.startsWith("computer_telemetry")
        val pcWifiConnected = if (pcTelemetry) statusValue("wifi_connected")?.equals("true", ignoreCase = true) else null
        val pcWifiLinkMbps = if (pcTelemetry) statusValue("wifi_link_mbps")?.toIntOrNull() else null
        val pcBatteryLevel = if (pcTelemetry) statusValue("battery_level")?.toIntOrNull() else null
        val pcOnAcPower = if (pcTelemetry) statusValue("on_ac_power")?.equals("true", ignoreCase = true) else null
        val clearPcTelemetry = normalized.startsWith("disconnected") || stopRequested
        val remoteAction = Regex("remote_action_result\\s+action=(\\S+)\\s+success=(true|false)\\s+message=(.*)$")
            .find(line)
        val connected = when {
            stopRequested -> false
            normalized.contains("disconnected") -> false
            normalized.startsWith("connected") -> true
            else -> state.connected
        }
        if (normalized.startsWith("pairing_required") && peerFingerprint != null) {
            val expectedFingerprint = state.qrPairingTargetFingerprint
            if (expectedFingerprint != null && !expectedFingerprint.equals(peerFingerprint, ignoreCase = true)) {
                EchoBridge.rejectPairing()
                state = state.copy(
                    pairingActive = false,
                    pairingConfirmationOpen = false,
                    pairingCode = null,
                    pendingPeerFingerprint = null,
                    statusMessage = "Ignored a different PC while scanning the QR target",
                )
                Toast.makeText(this, "That PC does not match the scanned QR code", Toast.LENGTH_LONG).show()
                return
            }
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
            serviceRunning = EchoService.isRunning() && !stopRequested,
            pairingActive = pairingActive,
            pairingModeOpen = pairingModeOpen,
            pairingCode = pairingCode ?: state.pairingCode,
            pendingPeerFingerprint = peerFingerprint ?: state.pendingPeerFingerprint,
            pairedPcName = EchoService.connectedPcName() ?: state.pairedPcName ?: state.qrPairingTargetName,
            selectedFileName = transferHistoryEntry?.displayName ?: if (progress != null && state.selectedFileName == null) "File transfer" else state.selectedFileName,
            transferProgress = progress ?: if (normalized.startsWith("transfer_complete") || normalized.startsWith("transfer_received")) 100 else state.transferProgress,
            transferActive = if (progress != null) true else if (normalized.startsWith("transfer_complete") || normalized.startsWith("transfer_received") || normalized.startsWith("transfer_failed")) false else state.transferActive,
            pcWifiConnected = if (clearPcTelemetry) false else pcWifiConnected ?: state.pcWifiConnected,
            pcWifiLinkMbps = if (clearPcTelemetry || pcTelemetry) pcWifiLinkMbps else state.pcWifiLinkMbps,
            pcBatteryLevel = if (clearPcTelemetry || pcTelemetry) pcBatteryLevel else state.pcBatteryLevel,
            pcOnAcPower = if (clearPcTelemetry) false else pcOnAcPower ?: state.pcOnAcPower,
            statusMessage = remoteAction?.groupValues?.get(3)?.take(48)
                ?: line.substringAfter(':', line).trim().take(48),
        )
        remoteAction?.let { match ->
            if (match.groupValues[1] == "lock_pc") {
                val success = match.groupValues[2].toBoolean()
                Toast.makeText(
                    this,
                    if (success) "PC lock requested" else "Could not lock PC: ${match.groupValues[3]}",
                    Toast.LENGTH_SHORT,
                ).show()
            }
        }
        transferHistoryEntry?.let(::appendTransferHistory)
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

    private fun stageFiles(uris: List<Uri>) {
        try {
            if (!EchoService.isConnected()) {
                onUnavailableActionForShare()
                return
            }
            val targetDir = EchoShareLocation.directory(this)
            targetDir.mkdirs()
            if (!EchoService.isRunning()) startEcho()
            var staged = 0
            var lastName = ""
            uris.forEach { uri ->
                runCatching {
                    val name = displayName(uri).ifBlank { "shared-${System.currentTimeMillis()}" }
                    val target = uniqueTarget(targetDir, safeFileName(name))
                    contentResolver.openInputStream(uri)?.use { input -> target.outputStream().use { output -> input.copyTo(output) } }
                        ?: error("Could not open selected file")
                    EchoBridge.requestSharePull(EchoShareLocation.remotePath(target))
                    EchoLog.onStatus("share pull requested: ${target.absolutePath}")
                    staged += 1
                    lastName = target.name
                }.onFailure { error ->
                    EchoLog.onStatus("could not stage selected file: ${error.message}")
                }
            }
            if (staged == 0) error("Could not stage selected file(s)")
            state = state.copy(selectedFileName = lastName, transferProgress = 0, transferActive = true, statusMessage = "$staged file(s) queued for PC")
            Toast.makeText(this, "$staged file(s) queued for the connected PC", Toast.LENGTH_SHORT).show()
        } catch (error: Exception) {
            Toast.makeText(this, "Could not stage file: ${error.message}", Toast.LENGTH_LONG).show()
        }
    }

    private fun onUnavailableActionForShare() {
        Toast.makeText(this, "Connect a PC first", Toast.LENGTH_SHORT).show()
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
