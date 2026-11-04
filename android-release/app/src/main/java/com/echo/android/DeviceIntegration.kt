package com.echo.android

import android.Manifest
import android.app.NotificationManager
import android.bluetooth.BluetoothManager
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.media.AudioManager
import android.media.Ringtone
import android.media.RingtoneManager
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.BatteryManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.telephony.SubscriptionManager
import android.telephony.TelephonyManager
import android.view.KeyEvent
import androidx.core.content.ContextCompat
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

/** Android-side providers used by the shared Rust phone transport. */
object DeviceIntegration {
    private val mainHandler = Handler(Looper.getMainLooper())
    private var appContext: Context? = null
    private var receiver: BroadcastReceiver? = null
    private var poller: java.util.concurrent.ScheduledExecutorService? = null
    private var clipboard: ClipboardManager? = null
    private var clipboardListener: ClipboardManager.OnPrimaryClipChangedListener? = null
    @Volatile private var lastClipboard: String? = null
    @Volatile private var lastTelemetry: String? = null
    private var ringtone: Ringtone? = null

    @JvmStatic
    @Synchronized
    fun start(context: Context) {
        if (appContext != null) return
        val app = context.applicationContext
        appContext = app
        receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) = publishTelemetry(context)
        }.also {
            ContextCompat.registerReceiver(
                app,
                it,
                IntentFilter().apply {
                    addAction(Intent.ACTION_BATTERY_CHANGED)
                    addAction(android.bluetooth.BluetoothAdapter.ACTION_STATE_CHANGED)
                },
                ContextCompat.RECEIVER_NOT_EXPORTED,
            )
        }
        mainHandler.post { installClipboardListener(app) }
        poller = Executors.newSingleThreadScheduledExecutor().also {
            it.scheduleWithFixedDelay({ publishTelemetry(app) }, 0, 5, TimeUnit.SECONDS)
        }
    }

    @JvmStatic
    @Synchronized
    fun stop(context: Context) {
        receiver?.let { runCatching { context.applicationContext.unregisterReceiver(it) } }
        receiver = null
        poller?.shutdownNow()
        poller = null
        mainHandler.post {
            clipboardListener?.let { clipboard?.removePrimaryClipChangedListener(it) }
            clipboardListener = null
            clipboard = null
        }
        ringtone?.stop()
        ringtone = null
        appContext = null
    }

    private fun installClipboardListener(context: Context) {
        if (!clipboardSyncEnabled(context)) return
        val manager = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val listener = ClipboardManager.OnPrimaryClipChangedListener {
            val text = runCatching { manager.primaryClip?.getItemAt(0)?.coerceToText(context)?.toString() }
                .getOrNull()?.takeIf { it.isNotEmpty() } ?: return@OnPrimaryClipChangedListener
            if (text == lastClipboard) return@OnPrimaryClipChangedListener
            lastClipboard = text
            EchoBridge.pushClipboardText(text)
        }
        clipboard = manager
        clipboardListener = listener
        manager.addPrimaryClipChangedListener(listener)
        publishCurrentClipboard(context, manager)
    }

    private fun publishCurrentClipboard(context: Context, manager: ClipboardManager) {
        val text = runCatching {
            manager.primaryClip?.getItemAt(0)?.coerceToText(context)?.toString()
        }.getOrNull()?.takeIf { it.isNotEmpty() } ?: return
        if (text == lastClipboard) return
        lastClipboard = text
        EchoBridge.pushClipboardText(text)
    }

    @JvmStatic
    fun setClipboardText(context: Context, text: String) {
        if (!clipboardSyncEnabled(context)) return
        if (text == lastClipboard) return
        val failure = AtomicReference<Throwable?>()
        val completed = CountDownLatch(1)
        val write = Runnable {
            runCatching {
                val manager = context.applicationContext.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                manager.setPrimaryClip(ClipData.newPlainText("Echo Sync", text))
                lastClipboard = text
            }.onFailure(failure::set)
            completed.countDown()
        }
        if (Looper.myLooper() == Looper.getMainLooper()) write.run() else mainHandler.post(write)
        check(completed.await(2, TimeUnit.SECONDS)) { "Android clipboard write timed out" }
        failure.get()?.let { throw IllegalStateException("Android clipboard write failed", it) }
    }

    @JvmStatic
    fun setClipboardSyncEnabled(context: Context, enabled: Boolean) {
        val app = context.applicationContext
        app.getSharedPreferences(EchoService.PREFS_NAME, Context.MODE_PRIVATE)
            .edit().putBoolean(EchoService.PREF_CLIPBOARD_SYNC_ENABLED, enabled).apply()
        mainHandler.post {
            clipboardListener?.let { clipboard?.removePrimaryClipChangedListener(it) }
            clipboardListener = null
            clipboard = null
            if (enabled && appContext != null) installClipboardListener(app)
        }
    }

    private fun clipboardSyncEnabled(context: Context): Boolean = context.getSharedPreferences(
        EchoService.PREFS_NAME,
        Context.MODE_PRIVATE,
    ).getBoolean(EchoService.PREF_CLIPBOARD_SYNC_ENABLED, true)

    @JvmStatic
    fun collectTelemetry(context: Context): String {
        val app = context.applicationContext
        val battery = app.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        val level = battery?.getIntExtra(BatteryManager.EXTRA_LEVEL, 0) ?: 0
        val scale = (battery?.getIntExtra(BatteryManager.EXTRA_SCALE, 100) ?: 100).coerceAtLeast(1)
        val status = battery?.getIntExtra(BatteryManager.EXTRA_STATUS, -1) ?: -1
        val connectivity = app.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        val capabilities = connectivity.getNetworkCapabilities(connectivity.activeNetwork)
        val bluetooth = app.getSystemService(Context.BLUETOOTH_SERVICE) as BluetoothManager
        val result = JSONObject()
            .put("battery_level", ((level * 100) / scale).coerceIn(0, 100))
            .put("is_charging", status == BatteryManager.BATTERY_STATUS_CHARGING || status == BatteryManager.BATTERY_STATUS_FULL)
            .put("wifi_connected", capabilities?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true)
            .put("bluetooth_enabled", runCatching { bluetooth.adapter?.isEnabled == true }.getOrDefault(false))
            .put("sim_signals", collectSimSignals(app))
            .put("do_not_disturb_enabled", (app.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager).currentInterruptionFilter != NotificationManager.INTERRUPTION_FILTER_ALL)
            .put("sound_profile", soundProfile(app))
            .put("media_playing", (app.getSystemService(Context.AUDIO_SERVICE) as AudioManager).isMusicActive)
            .put("find_phone_active", ringtone?.isPlaying == true)
            .toString()
        return result
    }

    private fun collectSimSignals(context: Context): JSONArray {
        if (ContextCompat.checkSelfPermission(context, android.Manifest.permission.READ_PHONE_STATE) !=
            android.content.pm.PackageManager.PERMISSION_GRANTED
        ) return JSONArray()

        val subscriptions = context.getSystemService(Context.TELEPHONY_SUBSCRIPTION_SERVICE) as SubscriptionManager
        val telephony = context.getSystemService(Context.TELEPHONY_SERVICE) as TelephonyManager
        val result = JSONArray()
        runCatching { subscriptions.activeSubscriptionInfoList.orEmpty() }
            .getOrDefault(emptyList())
            .sortedBy { it.simSlotIndex }
            .forEach { subscription ->
                val signalLevel = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                    runCatching {
                        telephony.createForSubscriptionId(subscription.subscriptionId).signalStrength?.level ?: 0
                    }.getOrDefault(0)
                } else {
                    0
                }
                result.put(
                    JSONObject()
                        .put("subscription_id", subscription.subscriptionId)
                        .put("slot_index", subscription.simSlotIndex)
                        .put("carrier_name", subscription.carrierName?.toString().orEmpty())
                        .put("signal_level", signalLevel.coerceIn(0, 4)),
                )
            }
        return result
    }

    private fun publishTelemetry(context: Context) {
        val json = runCatching { collectTelemetry(context) }.getOrNull() ?: return
        if (json != lastTelemetry) {
            lastTelemetry = json
            EchoBridge.pushDeviceTelemetry(json)
        }
        if (EchoService.isConnected()) EchoBridge.requestComputerTelemetry()
    }

    @JvmStatic
    fun performQuickAction(context: Context, action: String): String {
        val result = when (action) {
            "toggle_do_not_disturb" -> {
                val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
                check(manager.isNotificationPolicyAccessGranted) { "Notification policy access is required for Do Not Disturb" }
                val enabled = manager.currentInterruptionFilter == NotificationManager.INTERRUPTION_FILTER_ALL
                manager.setInterruptionFilter(if (enabled) NotificationManager.INTERRUPTION_FILTER_NONE else NotificationManager.INTERRUPTION_FILTER_ALL)
                if (enabled) "Do Not Disturb enabled" else "Do Not Disturb disabled"
            }
            "cycle_sound_profile" -> cycleSoundProfile(context)
            "toggle_media_controls" -> {
                val audio = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
                audio.dispatchMediaKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE))
                audio.dispatchMediaKeyEvent(KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE))
                "Media play/pause sent"
            }
            "find_my_phone" -> toggleFindPhone(context)
            else -> error("Unknown quick action: $action")
        }
        publishTelemetry(context)
        return result
    }

    private fun soundProfile(context: Context): String = when ((context.getSystemService(Context.AUDIO_SERVICE) as AudioManager).ringerMode) {
        AudioManager.RINGER_MODE_VIBRATE -> "vibrate"
        AudioManager.RINGER_MODE_SILENT -> "silent"
        else -> "normal"
    }

    private fun cycleSoundProfile(context: Context): String {
        val audio = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
        val next = when (audio.ringerMode) {
            AudioManager.RINGER_MODE_NORMAL -> AudioManager.RINGER_MODE_VIBRATE
            AudioManager.RINGER_MODE_VIBRATE -> AudioManager.RINGER_MODE_SILENT
            else -> AudioManager.RINGER_MODE_NORMAL
        }
        audio.ringerMode = next
        return "Sound profile: ${soundProfile(context)}"
    }

    private fun toggleFindPhone(context: Context): String {
        if (ringtone?.isPlaying == true) {
            ringtone?.stop()
            ringtone = null
            return "Phone ringing stopped"
        }
        ringtone = RingtoneManager.getRingtone(
            context.applicationContext,
            RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE),
        ) ?: error("No ringtone is configured")
        ringtone?.play()
        return "Phone is ringing"
    }
}
