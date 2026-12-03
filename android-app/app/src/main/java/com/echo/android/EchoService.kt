package com.echo.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.net.Uri
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.provider.Settings
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Foreground service (Milestone 9) that owns the phone-side Echo lifecycle.
 *
 * On start it posts a low-priority "Echo is running" notification and hands the
 * app-private storage path to Rust ([EchoBridge.startEchoService]), which spawns
 * its own background thread running the shared `transport::phone` role. Because
 * the Rust thread is independent of this service, the phone keeps answering
 * discovery and heartbeats while the app is backgrounded. The service does not
 * block — [EchoBridge.startEchoService] returns as soon as the Rust thread has
 * been spawned.
 */
class EchoService : Service() {

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        createNotificationChannel()
        // M16: register a periodic health-check job as a backstop against
        // OEM-specific battery managers that ignore START_STICKY. Uses the
        // platform's built-in JobScheduler (no extra dependency); the interval
        // is the 15-minute minimum the platform enforces. The job targets
        // EchoHealthCheckService, which checks the persistent echo_enabled
        // preference before restarting us.
        scheduleHealthCheck()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // M16: remember that the user wants Echo on (BootReceiver reads this at
        // boot). A deliberate Stop (MainActivity) clears it.
        editPrefs { putBoolean(PREF_ECHO_ENABLED, true) }
        // M16: one-time request to exempt Echo from Android's Doze/battery
        // optimizations (Doze can throttle a long-running service).
        maybeRequestBatteryExemption()
        // M16: mark the service as observably running for the health-check worker.
        running.set(true)
        startForeground(NOTIFICATION_ID, buildNotification())
        Log.d("Echo", "EchoService started; starting phone role")
        Thread {
            // Quick-returning JNI call: spawns the Rust thread and returns.
            // EchoLog forwards the Rust lifecycle lines to the on-screen log.
            val deviceName = Build.MODEL.trim().ifBlank { "Echo Phone" }
            EchoBridge.startEchoService(filesDir.absolutePath, deviceName, EchoLog, this)
            DeviceIntegration.start(this)
            Log.d("Echo", "EchoBridge.startEchoService returned")
        }.start()
        return START_STICKY
    }

    override fun onDestroy() {
        // M16: observably not running; the health-check worker can restart us if
        // this destroy was not a deliberate Stop.
        running.set(false)
        // Signal the Rust phone role to close its sockets and exit cleanly.
        EchoBridge.stopEchoService()
        DeviceIntegration.stop(this)
        Log.d("Echo", "EchoService destroyed; stopped phone role")
        super.onDestroy()
    }

    private fun maybeRequestBatteryExemption() {
        // Android/Doze: request that the platform not sleep us. Best-effort and
        // idempotent (done once); some OEMs layer their own battery managers on
        // top that must be granted separately by the user (see the first-run
        // note in MainActivity's UI copy).
        if (getSharedPreferences(PREFS_NAME, MODE_PRIVATE)
                .getBoolean(PREF_BATTERY_EXEMPTION_DONE, false)
        ) return
        try {
            // Show the system opt-out dialog (skipped when the OS already
            // exempts Echo); FLAG_ACTIVITY_NEW_TASK is required to start an
            // activity from a Service context. MIUI/OEM builds may still kill
            // the service — the autostart note in MainActivity covers that.
            val pm = getSystemService(POWER_SERVICE) as PowerManager
            if (!pm.isIgnoringBatteryOptimizations(packageName)) {
                val intent = Intent(
                    Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
                    Uri.parse("package:$packageName")
                ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                startActivity(intent)
            }
            editPrefs { putBoolean(PREF_BATTERY_EXEMPTION_DONE, true) }
            Log.d("Echo", "requested battery-optimization exemption")
        } catch (_: Exception) {
            Log.d("Echo", "battery exemption not granted (may need vendor autostart permission)")
        }
    }

    private fun editPrefs(block: SharedPreferences.Editor.() -> Unit) {
        val prefs = getSharedPreferences(PREFS_NAME, MODE_PRIVATE).edit()
        block(prefs)
        prefs.apply()
    }

    /**
     * M16: schedule the periodic health-check job with the platform's built-in
     * [JobScheduler]. `setPersisted(true)` (RECEIVE_BOOT_COMPLETED is already
     * in the manifest) makes the job survive reboots; the 15-minute interval
     * is the minimum the platform enforces.
     */
    private fun scheduleHealthCheck() {
        val scheduler = getSystemService(JOB_SCHEDULER_SERVICE) as JobScheduler
        val job = JobInfo.Builder(
            HEALTH_CHECK_JOB_ID,
            ComponentName(this, EchoHealthCheckService::class.java)
        )
            .setPeriodic(MIN_HEALTH_CHECK_MS)
            .setPersisted(true)
            .build()
        val result = scheduler.schedule(job)
        Log.d("Echo", "health-check job scheduled (result=$result)")
    }

    private fun createNotificationChannel() {
        // Notification channels require API 26; below that (minSdk is 24)
        // notifications post without a channel, so do nothing on old devices.
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val manager = getSystemService(NOTIFICATION_SERVICE) as NotificationManager
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL_ID,
                "Echo service",
                NotificationManager.IMPORTANCE_LOW
            )
        )
    }

    private fun buildNotification(): Notification =
        NotificationCompat.Builder(this, CHANNEL_ID)
            .setContentTitle(getString(R.string.app_name))
            .setContentText(getString(R.string.running))
            .setSmallIcon(android.R.drawable.stat_sys_data_bluetooth)
            .setOngoing(true)
            .build()

    companion object {
        private const val CHANNEL_ID = "echo_service"
        private const val NOTIFICATION_ID = 1001

        /** M16: app-private preferences file shared by service/receiver/activity. */
        const val PREFS_NAME = "echo_prefs"

        /** M16: persisted "user wants Echo on" flag, read by [BootReceiver]. */
        const val PREF_ECHO_ENABLED = "echo_enabled"
        private const val PREF_BATTERY_EXEMPTION_DONE = "echo_battery_exemption_done"

        /** M16 health-check backstop cadence: 15 minutes (platform minimum). */
        private const val MIN_HEALTH_CHECK_MS = 15 * 60 * 1000L

        /** M16: JobScheduler id for the periodic health-check job. */
        private const val HEALTH_CHECK_JOB_ID = 2001

        /** Whether any [EchoService] instance is currently running (companion flag). */
        private val running = AtomicBoolean(false)

        fun isRunning(): Boolean = running.get()

        /**
         * M16: health-check restart. Guarded by the persistent `echo_enabled`
         * preference so a deliberate Stop is not silently undone. Called from
         * [EchoHealthCheckService] (JobScheduler) when the service is found
         * stopped. Wrapped in try/catch: on some OEM builds a background
         * foreground-service start can be disallowed — the backstop then just
         * waits for the next job run instead of crashing.
         */
        fun restartIfEnabled(context: Context) {
            if (isRunning()) return
            val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            if (!prefs.getBoolean(PREF_ECHO_ENABLED, false)) return
            Log.d("Echo", "health check: restarting EchoService")
            try {
                ContextCompat.startForegroundService(
                    context,
                    Intent(context, EchoService::class.java)
                )
            } catch (e: IllegalStateException) {
                Log.d("Echo", "health check: FGS start disallowed (${e.message})")
            }
        }
    }
}

/**
 * Milestone 16: a built-in `JobScheduler` periodic job (replaces the previous
 * `androidx.work` worker, which would have required an extra dependency) that
 * restarts [EchoService] if it is found stopped. [EchoService.onCreate]
 * schedules this job every ~15 minutes via [JobScheduler.schedule]; the
 * companion-object [EchoService.isRunning] flag reflects the service lifecycle,
 * so a stopped-but-expected-running service gets restarted even if an OEM
 * battery manager ignored `START_STICKY`. Declared in the manifest with the
 * `BIND_JOB_SERVICE` permission the scheduler requires to bind to it.
 */
class EchoHealthCheckService : JobService() {
    override fun onStartJob(params: JobParameters?): Boolean {
        EchoService.restartIfEnabled(applicationContext)
        // The work is synchronous and quick: return false so the scheduler
        // treats the job as finished (no background thread / jobFinished call
        // needed, and the system is free to release the wake lock).
        return false
    }

    override fun onStopJob(params: JobParameters?): Boolean = false
}
