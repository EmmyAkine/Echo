package com.echo.android

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.os.Build
import android.os.IBinder
import android.content.pm.ServiceInfo
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import com.echo.release.MainActivity
import java.util.concurrent.atomic.AtomicBoolean

class EchoService : Service() {
    private var connected = false
    private var pcName: String? = null
    private var pendingPeerFingerprint: String? = null
    private val lifecycleLock = Any()
    private val stopping = AtomicBoolean(false)
    private val statusListener: (String) -> Unit = { line -> handleStatus(line) }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        activeInstance = this
        EchoLog.addListener(statusListener)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            getSystemService(NotificationManager::class.java).createNotificationChannel(
                NotificationChannel(CHANNEL, "Echo service", NotificationManager.IMPORTANCE_LOW),
            )
            getSystemService(NotificationManager::class.java).createNotificationChannel(
                NotificationChannel(EVENT_CHANNEL, "Echo activity", NotificationManager.IMPORTANCE_DEFAULT),
            )
        }
        syncHealthCheckSchedule(this)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val backgroundServiceEnabled = canUseBackgroundService(this)
        syncHealthCheckSchedule(this)
        stopping.set(false)
        getSharedPreferences(PREFS_NAME, MODE_PRIVATE).edit()
            .putBoolean(PREF_HEALTH_CHECK_ARMED, true)
            .apply()
        EchoBridge.setSmsEnabled(
            getSharedPreferences(PREFS_NAME, MODE_PRIVATE).getBoolean(PREF_SMS_ENABLED, true) && hasSmsPermissions(),
        )
        running.set(true)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIFICATION_ID, notification("Echo is running"), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } else {
            startForeground(NOTIFICATION_ID, notification("Echo is running"))
        }
        sendBroadcast(Intent(ACTION_ECHO_STARTED).setPackage(packageName))
        Thread {
            // Serialize startup with onDestroy. Without this guard, a fast
            // Start -> Stop can destroy the service before this worker enters
            // JNI; the worker would then start the Rust role after the service
            // had already stopped, making the UI appear to come back to life.
            synchronized(lifecycleLock) {
                if (stopping.get()) return@synchronized
                EchoBridge.startEchoService(filesDir.absolutePath, EchoLog, this)
                if (!stopping.get()) {
                    DeviceIntegration.start(this)
                } else {
                    EchoBridge.stopEchoService()
                }
            }
        }.start()
        return if (backgroundServiceEnabled) START_STICKY else START_NOT_STICKY
    }

    override fun onDestroy() {
        synchronized(lifecycleLock) {
            stopping.set(true)
            EchoBridge.stopEchoService()
            DeviceIntegration.stop(this)
        }
        EchoLog.removeListener(statusListener)
        if (activeInstance === this) activeInstance = null
        running.set(false)
        connectedState = false
        super.onDestroy()
    }

    private fun handleStatus(line: String) {
        val normalized = line.lowercase()
        when {
            normalized.startsWith("pairing_required") -> {
                pendingPeerFingerprint = Regex("\\bpeer_fingerprint=([0-9a-fA-F]{64})\\b")
                    .find(line)?.groupValues?.get(1)
            }
            normalized.startsWith("disconnected") -> {
                connected = false
                connectedState = false
                updateNotification("Disconnected")
            }
            normalized.startsWith("connected") || normalized.contains("connected to") -> {
                connected = true
                connectedState = true
                EchoBridge.requestComputerTelemetry()
                updateNotification("Connected${pcName?.let { " to $it" } ?: ""}")
            }
            normalized.startsWith("peer_info") -> {
                pcName = Regex("name=(.+)$").find(line)?.groupValues?.get(1)?.trim()
                val name = pcName
                val fingerprint = pendingPeerFingerprint
                if (!name.isNullOrBlank() && !fingerprint.isNullOrBlank()) {
                    // Pairing starts before the first DeviceInfo packet, so the
                    // trust record is initially named "Unknown device". Rename
                    // it here as soon as the desktop identifies itself. This
                    // runs even when the release UI is not open.
                    EchoBridge.updateTrustedDevice(filesDir.absolutePath, fingerprint, name)
                }
                if (connected) updateNotification("Connected${pcName?.let { " to $it" } ?: ""}")
            }
            normalized.startsWith("transfer_complete") -> notifyEvent("File received", "A file was received from your PC")
            normalized.startsWith("share pull requested") -> notifyEvent("File queued", "Echo queued the shared file for your PC")
        }
    }

    private fun updateNotification(text: String) {
        getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, notification(text))
    }

    private fun notifyEvent(title: String, text: String) {
        getSystemService(NotificationManager::class.java).notify(EVENT_NOTIFICATION_ID, notification(text).let {
            NotificationCompat.Builder(this, EVENT_CHANNEL)
                .setContentTitle(title)
                .setContentText(text)
                .setSmallIcon(com.echo.release.R.drawable.ic_echo_notification)
                .setAutoCancel(true)
                .setContentIntent(mainIntent("HOME"))
                .build()
        })
        updateNotification(if (connected) "Connected${pcName?.let { " to $it" } ?: ""}" else "Disconnected")
    }

    private fun notification(text: String): Notification {
        val builder = NotificationCompat.Builder(this, CHANNEL)
            .setContentTitle(getString(com.echo.release.R.string.app_name))
            .setContentText(text)
            .setSmallIcon(com.echo.release.R.drawable.ic_echo_notification)
            .setOngoing(true)
            .setContentIntent(mainIntent("HOME"))
        if (connected) {
            builder.addAction(NotificationCompat.Action(0, "Stop Echo", actionIntent(EchoNotificationActionReceiver.ACTION_STOP_ECHO)))
        }
        return builder
            .addAction(NotificationCompat.Action(0, "Manage", mainIntent("SETTINGS")))
            .build()
    }

    private fun mainIntent(destination: String): PendingIntent = PendingIntent.getActivity(
        this, destination.hashCode(), Intent(this, MainActivity::class.java).putExtra("echo_destination", destination),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    private fun actionIntent(action: String): PendingIntent = PendingIntent.getBroadcast(
        this, action.hashCode(), Intent(this, EchoNotificationActionReceiver::class.java).setAction(action),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    private fun editPrefs(block: SharedPreferences.Editor.() -> Unit) {
        getSharedPreferences(PREFS_NAME, MODE_PRIVATE).edit().apply {
            block()
            apply()
        }
    }

    private fun hasSmsPermissions(): Boolean = listOf(
        Manifest.permission.READ_SMS,
        Manifest.permission.RECEIVE_SMS,
        Manifest.permission.SEND_SMS,
        Manifest.permission.READ_PHONE_STATE,
    ).all { ContextCompat.checkSelfPermission(this, it) == android.content.pm.PackageManager.PERMISSION_GRANTED }

    companion object {
        const val PREFS_NAME = "echo_prefs"
        const val PREF_ECHO_ENABLED = "echo_enabled"
        private const val PREF_HEALTH_CHECK_ARMED = "health_check_armed"
        const val PREF_SMS_ENABLED = "sms_enabled"
        const val PREF_CLIPBOARD_SYNC_ENABLED = "clipboard_sync_enabled"
        const val PREF_DARK_MODE = "dark_mode"
        const val PREF_TRANSFER_HISTORY = "transfer_history"
        private const val CHANNEL = "echo_service"
        private const val EVENT_CHANNEL = "echo_events"
        private const val NOTIFICATION_ID = 1001
        private const val EVENT_NOTIFICATION_ID = 1002
        const val ACTION_ECHO_STOPPED = "com.echo.release.action.ECHO_STOPPED"
        const val ACTION_ECHO_STARTED = "com.echo.release.action.ECHO_STARTED"
        private const val HEALTH_CHECK_JOB_ID = 2001
        private const val HEALTH_CHECK_INTERVAL_MS = 15 * 60 * 1000L
        private val running = AtomicBoolean(false)
        @Volatile private var activeInstance: EchoService? = null
        @Volatile private var connectedState = false
        fun isRunning(): Boolean = running.get()
        fun isConnected(): Boolean = connectedState

        fun isBackgroundServiceEnabled(context: Context): Boolean = context
            .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .getBoolean(PREF_ECHO_ENABLED, false)

        /** Whether recovery is allowed because Echo was previously running. */
        fun shouldRecoverBackgroundService(context: Context): Boolean = context
            .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .getBoolean(PREF_HEALTH_CHECK_ARMED, false)

        /** Clear recovery intent for an explicit user stop. */
        fun markExplicitStop(context: Context) {
            context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
                .edit()
                .putBoolean(PREF_HEALTH_CHECK_ARMED, false)
                .apply()
        }

        fun canUseBackgroundService(context: Context): Boolean {
            val power = context.getSystemService(Context.POWER_SERVICE) as android.os.PowerManager
            return isBackgroundServiceEnabled(context) && power.isIgnoringBatteryOptimizations(context.packageName)
        }

        fun setBackgroundServiceEnabled(context: Context, enabled: Boolean) {
            // The policy switch must never be a launch command. If Echo is
            // already stopped, clear any stale recovery intent as well; the
            // health-check job must not resurrect it just because the user
            // changed this preference.
            val recoveryArmed = enabled && isRunning()
            context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
                .edit()
                .putBoolean(PREF_ECHO_ENABLED, enabled)
                .putBoolean(PREF_HEALTH_CHECK_ARMED, recoveryArmed)
                .apply()
            syncHealthCheckSchedule(context)
        }

        private fun syncHealthCheckSchedule(context: Context) {
            val scheduler = context.getSystemService(Context.JOB_SCHEDULER_SERVICE) as JobScheduler
            if (canUseBackgroundService(context)) {
                scheduler.schedule(
                    JobInfo.Builder(HEALTH_CHECK_JOB_ID, ComponentName(context, EchoHealthCheckService::class.java))
                        .setPeriodic(HEALTH_CHECK_INTERVAL_MS)
                        .setPersisted(true)
                        .build(),
                )
            } else {
                scheduler.cancel(HEALTH_CHECK_JOB_ID)
            }
        }
        fun markPeerDisconnected() {
            connectedState = false
            activeInstance?.let { service ->
                service.connected = false
                service.updateNotification("Disconnected")
            }
        }

        fun stopFromNotification(context: Context) {
            setBackgroundServiceEnabled(context, false)
            markExplicitStop(context)
            EchoBridge.stopEchoService()
            markPeerDisconnected()
            context.stopService(Intent(context, EchoService::class.java))
            // Android removes the foreground-service notification as part of
            // stopService(). Keep a truthful, dismissible stopped-state
            // notification visible so the user can start Echo again without
            // having to open the app first.
            context.getSystemService(NotificationManager::class.java).notify(
                NOTIFICATION_ID,
                stoppedNotification(context),
            )
            context.sendBroadcast(
                Intent(ACTION_ECHO_STOPPED).setPackage(context.packageName),
            )
        }

        fun startFromNotification(context: Context) {
            ContextCompat.startForegroundService(context, Intent(context, EchoService::class.java))
        }

        private fun stoppedNotification(context: Context): Notification =
            NotificationCompat.Builder(context, CHANNEL)
                .setContentTitle(context.getString(com.echo.release.R.string.app_name))
                .setContentText("Echo is stopped")
                .setSmallIcon(com.echo.release.R.drawable.ic_echo_notification)
                .setOngoing(false)
                .setAutoCancel(false)
                .setOnlyAlertOnce(true)
                .setContentIntent(
                    PendingIntent.getActivity(
                        context,
                        "HOME".hashCode(),
                        Intent(context, MainActivity::class.java)
                            .putExtra("echo_destination", "HOME"),
                        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                    ),
                )
                .addAction(
                    NotificationCompat.Action(
                        0,
                        "Start Echo",
                        PendingIntent.getBroadcast(
                            context,
                            EchoNotificationActionReceiver.ACTION_START_ECHO.hashCode(),
                            Intent(context, EchoNotificationActionReceiver::class.java)
                                .setAction(EchoNotificationActionReceiver.ACTION_START_ECHO),
                            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                        ),
                    ),
                )
                .addAction(
                    NotificationCompat.Action(
                        0,
                        "Manage",
                        PendingIntent.getActivity(
                            context,
                            "SETTINGS".hashCode(),
                            Intent(context, MainActivity::class.java)
                                .putExtra("echo_destination", "SETTINGS"),
                            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                        ),
                    ),
                )
                .build()

        fun restartIfEnabled(context: Context) {
            if (isRunning()) return
            if (!canUseBackgroundService(context)) return
            if (!shouldRecoverBackgroundService(context)) return
            runCatching {
                ContextCompat.startForegroundService(context, Intent(context, EchoService::class.java))
            }
        }
    }
}

/** Best-effort backstop for OEMs that kill a sticky foreground service. */
class EchoHealthCheckService : JobService() {
    override fun onStartJob(params: JobParameters?): Boolean {
        EchoService.restartIfEnabled(applicationContext)
        return false
    }

    override fun onStopJob(params: JobParameters?): Boolean = false
}
