package com.echo.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.os.IBinder
import android.util.Log
import androidx.core.app.NotificationCompat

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
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        startForeground(NOTIFICATION_ID, buildNotification())
        Log.d("Echo", "EchoService started; starting phone role")
        Thread {
            // Quick-returning JNI call: spawns the Rust thread and returns.
            // EchoLog forwards the Rust lifecycle lines to the on-screen log.
            EchoBridge.startEchoService(filesDir.absolutePath, EchoLog)
            Log.d("Echo", "EchoBridge.startEchoService returned")
        }.start()
        return START_STICKY
    }

    override fun onDestroy() {
        // Signal the Rust phone role to close its sockets and exit cleanly.
        EchoBridge.stopEchoService()
        Log.d("Echo", "EchoService destroyed; stopped phone role")
        super.onDestroy()
    }

    private fun createNotificationChannel() {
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
    }
}
