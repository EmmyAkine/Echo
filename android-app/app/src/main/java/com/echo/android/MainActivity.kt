package com.echo.android

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log
import android.widget.Button
import android.widget.CheckBox
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.appcompat.app.AppCompatActivity
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat

/**
 * Dev launcher: Start/Stop the foreground [EchoService] (which owns the phone
 * role), and mirror the phone role's Rust lifecycle lines on screen beneath the
 * buttons — the same lines that go to Logcat.
 */
class MainActivity : AppCompatActivity() {

    private lateinit var logView: TextView
    private lateinit var serviceStatusText: TextView
    private lateinit var addPcButton: Button
    private lateinit var startButton: Button
    private lateinit var stopButton: Button
    private lateinit var confirmButton: Button
    private lateinit var rejectButton: Button
    private lateinit var pairingCountdownText: TextView
    private lateinit var storageAccessText: TextView
    private var uiListener: ((String) -> Unit)? = null
    private val mainHandler = Handler(Looper.getMainLooper())
    private var pairingCountdownRunnable: Runnable? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        // M16: "Add a new PC" is now the primary day-to-day action — the service
        // runs itself, and this button opens the time-boxed pairing window so an
        // untrusted peer can complete first-time pairing.
        addPcButton = Button(this).apply {
            text = getString(R.string.add_new_pc)
        }
        addPcButton.setOnClickListener {
            val seconds = 120
            EchoBridge.enablePairingMode(seconds)
            startPairingCountdown(seconds)
        }

        val storageButton = Button(this).apply {
            text = getString(R.string.grant_all_files_access)
        }
        storageButton.setOnClickListener {
            openAllFilesAccessSettings()
        }

        val notificationAccessButton = Button(this).apply {
            text = getString(R.string.grant_notification_access)
        }
        notificationAccessButton.setOnClickListener {
            startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS))
        }

        val productivityPermissionsButton = Button(this).apply {
            text = getString(R.string.grant_productivity_permissions)
        }
        productivityPermissionsButton.setOnClickListener {
            requestProductivityPermissions()
        }

        startButton = Button(this).apply {
            text = getString(R.string.start_echo)
        }
        startButton.setOnClickListener {
            if (EchoService.isRunning()) return@setOnClickListener
            // M16: a manual Start marks Echo as wanted, so BootReceiver restarts
            // it at next boot (BootReceiver guards on this flag).
            getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE)
                .edit().putBoolean(EchoService.PREF_ECHO_ENABLED, true).apply()
            // ContextCompat.startForegroundService handles the API-26
            // requirement internally (falls back to startService on 24-25),
            // so this compiles and runs with minSdk = 24.
            ContextCompat.startForegroundService(this, Intent(this, EchoService::class.java))
            Log.d("Echo", "requested to start EchoService")
            serviceStatusText.text = getString(R.string.service_starting)
            updateServiceButtons()
        }

        stopButton = Button(this).apply {
            text = getString(R.string.stop_echo)
        }
        stopButton.setOnClickListener {
            if (!EchoService.isRunning()) return@setOnClickListener
            // M16: a deliberate Stop clears echo_enabled so boot does not
            // silently bring the service back.
            getSharedPreferences(EchoService.PREFS_NAME, MODE_PRIVATE)
                .edit().putBoolean(EchoService.PREF_ECHO_ENABLED, false).apply()
            // Signal Rust (via service onDestroy) and stop the service.
            EchoBridge.stopEchoService()
            stopService(Intent(this, EchoService::class.java))
            appendLine("stopped phone role")
            serviceStatusText.text = getString(R.string.service_stopping)
            updateServiceButtons()
        }

        serviceStatusText = TextView(this).apply {
            textSize = 16f
            setPadding(0, 12, 0, 20)
        }

        logView = TextView(this).apply {
            textSize = 12f
            setTextIsSelectable(true)
        }

        val heartbeatCheckBox = CheckBox(this).apply {
            text = getString(R.string.log_heartbeats)
            // Default off matches Rust HEARTBEAT_VISIBLE (heartbeats fire every
            // few seconds and would otherwise flood the on-screen log).
            isChecked = false
            setOnCheckedChangeListener { _, isChecked ->
                EchoBridge.setHeartbeatLogging(isChecked)
                appendLine(if (isChecked) "heartbeat logging: on" else "heartbeat logging: off")
            }
        }

        val clearLogsButton = Button(this).apply {
            text = getString(R.string.clear_logs)
        }

        clearLogsButton.setOnClickListener {
            clearLogs()
        }

        // M13: approve/refuse a first-connect pairing request. Disabled until a
        // "PAIRING_REQUIRED" line arrives from the phone role.
        confirmButton = Button(this).apply {
            text = getString(R.string.confirm_pairing)
            isEnabled = false
            setOnClickListener {
                EchoBridge.confirmPairing()
                appendLine("pairing: confirmed")
            }
        }
        rejectButton = Button(this).apply {
            text = getString(R.string.reject_pairing)
            isEnabled = false
            setOnClickListener {
                EchoBridge.rejectPairing()
                appendLine("pairing: rejected")
            }
        }
        fun setPairingButtons(active: Boolean) {
            confirmButton.isEnabled = active
            rejectButton.isEnabled = active
        }

        val content = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(32, 24, 32, 32)
                addView(
                    TextView(this.context).apply {
                        text = getString(R.string.phone_ui_title)
                        textSize = 28f
                    }
                )
                addView(
                    TextView(this.context).apply {
                        text = getString(R.string.phone_ui_subtitle)
                        textSize = 14f
                    }
                )
                addView(serviceStatusText)
                addView(addPcButton)
                addView(storageButton)
                storageAccessText = TextView(this.context).apply {
                    textSize = 12f
                }
                addView(storageAccessText)
                addView(notificationAccessButton)
                addView(productivityPermissionsButton)
                addView(
                    LinearLayout(this.context).apply {
                        orientation = LinearLayout.HORIZONTAL
                        addView(startButton)
                        addView(stopButton)
                    }
                )
                addView(heartbeatCheckBox)
                pairingCountdownText = TextView(this.context).apply {
                    textSize = 12f
                }
                addView(pairingCountdownText)
                // M16: plain-text first-run note about OEM-specific autostart.
                addView(
                    TextView(this.context).apply {
                        text = getString(R.string.oem_autostart_note)
                        textSize = 10f
                    }
                )
                addView(
                    LinearLayout(this.context).apply {
                        orientation = LinearLayout.HORIZONTAL
                        addView(confirmButton)
                        addView(rejectButton)
                    }
                )
                addView(
                    LinearLayout(this.context).apply {
                        orientation = LinearLayout.HORIZONTAL
                        addView(clearLogsButton)
                    }
                )
                addView(
                    ScrollView(this.context).apply {
                        layoutParams = LinearLayout.LayoutParams(
                            LinearLayout.LayoutParams.MATCH_PARENT,
                            0,
                            1f
                        )
                        addView(logView)
                    }
                )
            }
        setContentView(ScrollView(this).apply {
            isFillViewport = true
            addView(content)
        })

        // Wire the on-screen log to Rust status lines (EchoLog is a singleton,
        // so even lines emitted before this registration get replayed). The
        // pairing buttons enable only while a code is actually being shown.
        uiListener = { line ->
            runOnUiThread {
                when {
                    line.startsWith("PAIRING_REQUIRED") -> {
                        setPairingButtons(true)
                        appendLine(line)
                    }
                    line.startsWith("PAIRING_CONFIRMED") || line.startsWith("PAIRING_REJECTED")
                            || line.startsWith("PAIRING_TIMEOUT") ->
                        appendLine(line)
                    else -> appendLine(line)
                }
                if (line.startsWith("PAIRING_CONFIRMED") || line.startsWith("PAIRING_REJECTED")
                    || line.startsWith("PAIRING_TIMEOUT")
                ) {
                    setPairingButtons(false)
                }
            }
        }
        EchoLog.addListener(uiListener!!)
        setButtonsFromState()
    }

    override fun onResume() {
        super.onResume()
        updateStorageAccessState()
        updateServiceUi()
    }

    private fun setButtonsFromState() {
        updateServiceUi()
        appendLine(getString(R.string.ready_message))
        updateStorageAccessState()
    }

    private fun updateServiceUi() {
        if (!::serviceStatusText.isInitialized) return
        val running = EchoService.isRunning()
        serviceStatusText.text = getString(
            if (running) R.string.service_running else R.string.service_stopped
        )
        updateServiceButtons()
    }

    private fun updateServiceButtons() {
        if (!::startButton.isInitialized) return
        val running = EchoService.isRunning()
        startButton.isEnabled = !running
        stopButton.isEnabled = running
        addPcButton.isEnabled = running
    }

    private fun updateStorageAccessState() {
        if (!::storageAccessText.isInitialized) return
        storageAccessText.text = if (hasAllFilesAccess()) {
            getString(R.string.all_files_access_granted)
        } else {
            getString(R.string.all_files_access_missing)
        }
    }

    private fun hasAllFilesAccess(): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.R || Environment.isExternalStorageManager()

    private fun openAllFilesAccessSettings() {
        val intent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Intent(
                Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                Uri.parse("package:$packageName")
            )
        } else {
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName"))
        }
        startActivity(intent)
    }

    private fun requestProductivityPermissions() {
        val permissions = mutableListOf(
            Manifest.permission.READ_SMS,
            Manifest.permission.RECEIVE_SMS,
            Manifest.permission.SEND_SMS,
            Manifest.permission.READ_CALL_LOG,
            Manifest.permission.READ_PHONE_STATE,
            Manifest.permission.READ_CONTACTS,
        )
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            permissions.add(Manifest.permission.POST_NOTIFICATIONS)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            permissions.add(Manifest.permission.BLUETOOTH_CONNECT)
        }
        val missing = permissions
            .filter {
                ContextCompat.checkSelfPermission(this, it) != PackageManager.PERMISSION_GRANTED
            }
            .toTypedArray()
        if (missing.isNotEmpty()) {
            ActivityCompat.requestPermissions(this, missing, PRODUCTIVITY_PERMISSION_REQUEST)
        } else {
            appendLine(getString(R.string.productivity_permissions_granted))
        }
    }

    /**
     * M16: show a live countdown while the pairing window is open. The window
     * itself is owned by the Rust phone role ([EchoBridge.enablePairingMode]);
     * this background thread just mirrors the remaining time to the UI and
     * updates the status TextView on the UI thread.
     */
    private fun startPairingCountdown(seconds: Int) {
        pairingCountdownRunnable?.let(mainHandler::removeCallbacks)
        var remaining = seconds
        val countdown = object : Runnable {
            override fun run() {
                if (remaining <= 0) {
                    pairingCountdownText.text = getString(R.string.pairing_closed)
                    pairingCountdownRunnable = null
                    return
                }
                pairingCountdownText.text =
                    "${getString(R.string.pairing_open)} — ${remaining}s left"
                remaining--
                mainHandler.postDelayed(this, 1000)
            }
        }
        pairingCountdownRunnable = countdown
        mainHandler.post(countdown)
    }

    private fun appendLine(line: String) {
        logView.append("$line\n")
        // Re-trim the TextView's internal buffer so a long dev session doesn't
        // grow the view unboundedly.
        val maxLines = 300
        if (logView.lineCount > maxLines) {
            val excess = logView.lineCount - maxLines
            val idx = logView.layout.getLineStart(excess)
            logView.text = logView.text.subSequence(idx, logView.text.length)
        }
    }

    private fun clearLogs() {
        logView.text = ""
    }

    override fun onDestroy() {
        pairingCountdownRunnable?.let(mainHandler::removeCallbacks)
        pairingCountdownRunnable = null
        uiListener?.let { EchoLog.removeListener(it) }
        uiListener = null
        super.onDestroy()
    }

    companion object {
        private const val PRODUCTIVITY_PERMISSION_REQUEST = 2401
    }
}
