package com.echo.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.app.PendingIntent
import android.content.Intent
import android.os.Build
import android.os.IBinder
import android.content.pm.ServiceInfo
import androidx.core.app.NotificationCompat
import java.util.concurrent.atomic.AtomicBoolean

class EchoService : Service() {
    private var connected = false
    private var pcName: String? = null
    private val statusListener: (String) -> Unit = { line -> handleStatus(line) }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        EchoLog.addListener(statusListener)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            getSystemService(NotificationManager::class.java).createNotificationChannel(
                NotificationChannel(CHANNEL, "Echo service", NotificationManager.IMPORTANCE_LOW),
            )
            getSystemService(NotificationManager::class.java).createNotificationChannel(
                NotificationChannel(EVENT_CHANNEL, "Echo activity", NotificationManager.IMPORTANCE_DEFAULT),
            )
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        running.set(true)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIFICATION_ID, notification("Echo is running"), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } else {
            startForeground(NOTIFICATION_ID, notification("Echo is running"))
        }
        Thread {
            EchoBridge.startEchoService(filesDir.absolutePath, EchoLog, this)
            DeviceIntegration.start(this)
        }.start()
        return START_STICKY
    }

    override fun onDestroy() {
        EchoLog.removeListener(statusListener)
        running.set(false)
        connectedState = false
        EchoBridge.stopEchoService()
        DeviceIntegration.stop(this)
        super.onDestroy()
    }

    private fun handleStatus(line: String) {
        val normalized = line.lowercase()
        when {
            normalized.contains("connected to") -> {
                connected = true
                connectedState = true
                updateNotification("Connected${pcName?.let { " to $it" } ?: ""}")
            }
            normalized.startsWith("peer_info") -> {
                pcName = Regex("name=(.+)$").find(line)?.groupValues?.get(1)?.trim()
                if (connected) updateNotification("Connected${pcName?.let { " to $it" } ?: ""}")
            }
            normalized.startsWith("disconnected") -> {
                connected = false
                connectedState = false
                updateNotification("Disconnected")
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

    private fun notification(text: String): Notification = NotificationCompat.Builder(this, CHANNEL)
        .setContentTitle(getString(com.echo.release.R.string.app_name))
        .setContentText(text)
        .setSmallIcon(com.echo.release.R.drawable.ic_echo_notification)
        .setOngoing(true)
        .setContentIntent(mainIntent("HOME"))
        .addAction(NotificationCompat.Action(0, if (connected) "Disconnect" else "Connect", actionIntent(if (connected) EchoNotificationActionReceiver.ACTION_DISCONNECT else EchoNotificationActionReceiver.ACTION_CONNECT)))
        .addAction(NotificationCompat.Action(0, "Manage", mainIntent("SETTINGS")))
        .build()

    private fun mainIntent(destination: String): PendingIntent = PendingIntent.getActivity(
        this, destination.hashCode(), Intent(this, Class.forName("com.echo.release.MainActivity")).putExtra("echo_destination", destination),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    private fun actionIntent(action: String): PendingIntent = PendingIntent.getBroadcast(
        this, action.hashCode(), Intent(this, EchoNotificationActionReceiver::class.java).setAction(action),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    companion object {
        const val PREFS_NAME = "echo_prefs"
        const val PREF_ECHO_ENABLED = "echo_enabled"
        private const val CHANNEL = "echo_service"
        private const val EVENT_CHANNEL = "echo_events"
        private const val NOTIFICATION_ID = 1001
        private const val EVENT_NOTIFICATION_ID = 1002
        private val running = AtomicBoolean(false)
        @Volatile private var connectedState = false
        fun isRunning(): Boolean = running.get()
        fun isConnected(): Boolean = connectedState
    }
}
