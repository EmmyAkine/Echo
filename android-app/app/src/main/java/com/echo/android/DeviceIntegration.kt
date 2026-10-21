package com.echo.android

import android.Manifest
import android.app.NotificationManager
import android.bluetooth.BluetoothAdapter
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
import android.util.Log
import android.view.KeyEvent
import androidx.core.content.ContextCompat
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.Executors
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

object DeviceIntegration {
    private val mainHandler = Handler(Looper.getMainLooper())
    private var applicationContext: Context? = null
    private var receiver: BroadcastReceiver? = null
    private var signalPoller: ScheduledExecutorService? = null
    private var clipboardManager: ClipboardManager? = null
    private var clipboardListener: ClipboardManager.OnPrimaryClipChangedListener? = null
    @Volatile private var lastClipboardText: String? = null
    @Volatile private var lastTelemetryJson: String? = null
    private var findPhoneRingtone: Ringtone? = null

    @JvmStatic
    @Synchronized
    fun start(context: Context) {
        if (applicationContext != null) return
        applicationContext = context.applicationContext
        val app = applicationContext ?: return
        receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) = publishTelemetry(context)
        }.also { telemetryReceiver ->
            val filter = IntentFilter().apply {
                addAction(Intent.ACTION_BATTERY_CHANGED)
                addAction(BluetoothAdapter.ACTION_STATE_CHANGED)
            }
            ContextCompat.registerReceiver(
                app,
                telemetryReceiver,
                filter,
                ContextCompat.RECEIVER_NOT_EXPORTED,
            )
        }
        mainHandler.post { setupClipboardListener(app) }
        signalPoller = Executors.newSingleThreadScheduledExecutor().also { executor ->
            executor.scheduleWithFixedDelay({ publishTelemetry(app) }, 0, 5, TimeUnit.SECONDS)
        }
    }

    @JvmStatic
    @Synchronized
    fun stop(context: Context) {
        receiver?.let { runCatching { context.applicationContext.unregisterReceiver(it) } }
        receiver = null
        signalPoller?.shutdownNow()
        signalPoller = null
        mainHandler.post {
            clipboardListener?.let { clipboardManager?.removePrimaryClipChangedListener(it) }
            clipboardListener = null
            clipboardManager = null
        }
        findPhoneRingtone?.stop()
        findPhoneRingtone = null
        applicationContext = null
    }

    private fun setupClipboardListener(context: Context) {
        val manager = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val listener = ClipboardManager.OnPrimaryClipChangedListener {
            clipboardLog("phone clipboard change detected")
            val text = runCatching {
                manager.primaryClip?.getItemAt(0)?.coerceToText(context)?.toString()
            }.onFailure { error ->
                clipboardLog("phone clipboard read failed: ${error.message.orEmpty()}")
            }.getOrNull()?.takeIf { it.isNotEmpty() } ?: run {
                clipboardLog("phone clipboard did not contain text")
                return@OnPrimaryClipChangedListener
            }
            if (text == lastClipboardText) {
                clipboardLog("phone clipboard change suppressed as an Echo write")
                return@OnPrimaryClipChangedListener
            }
            lastClipboardText = text
            clipboardLog("phone clipboard text read; forwarding ${text.length} characters to Rust")
            EchoBridge.pushClipboardText(text)
        }
        clipboardManager = manager
        clipboardListener = listener
        manager.addPrimaryClipChangedListener(listener)
        clipboardLog("phone clipboard listener registered")
        publishCurrentClipboard(context, manager)
    }

    private fun publishCurrentClipboard(context: Context, manager: ClipboardManager) {
        val text = runCatching {
            manager.primaryClip?.getItemAt(0)?.coerceToText(context)?.toString()
        }.onFailure { error ->
            clipboardLog("initial phone clipboard read failed: ${error.message.orEmpty()}")
        }.getOrNull()?.takeIf { it.isNotEmpty() } ?: return
        if (text == lastClipboardText) return
        lastClipboardText = text
        clipboardLog("initial phone clipboard read; forwarding ${text.length} characters to Rust")
        EchoBridge.pushClipboardText(text)
    }

    @JvmStatic
    fun setClipboardText(context: Context, text: String) {
        clipboardLog("desktop clipboard write received; ${text.length} characters")
        if (text == lastClipboardText) {
            clipboardLog("desktop clipboard write already matches phone clipboard")
            return
        }
        val failure = AtomicReference<Throwable?>()
        val complete = CountDownLatch(1)
        val write = Runnable {
            runCatching {
                val manager = context.applicationContext
                    .getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                manager.setPrimaryClip(ClipData.newPlainText("Echo Sync", text))
            }.onSuccess {
                lastClipboardText = text
                clipboardLog("desktop clipboard text written to Android")
            }.onFailure(failure::set)
            complete.countDown()
        }
        if (Looper.myLooper() == Looper.getMainLooper()) write.run() else mainHandler.post(write)
        check(complete.await(2, TimeUnit.SECONDS)) {
            clipboardLog("desktop clipboard write timed out on Android")
            "Android clipboard write timed out"
        }
        failure.get()?.let {
            clipboardLog("desktop clipboard write failed on Android: ${it.message.orEmpty()}")
            throw IllegalStateException("Android clipboard write failed", it)
        }
    }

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
        val bluetoothEnabled = runCatching { bluetooth.adapter?.isEnabled == true }
            .getOrDefault(false)

        return JSONObject()
            .put("battery_level", ((level * 100) / scale).coerceIn(0, 100))
            .put(
                "is_charging",
                status == BatteryManager.BATTERY_STATUS_CHARGING ||
                    status == BatteryManager.BATTERY_STATUS_FULL,
            )
            .put("wifi_connected", capabilities?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true)
            .put("bluetooth_enabled", bluetoothEnabled)
            .put("sim_signals", collectSimSignals(app))
            .put(
                "do_not_disturb_enabled",
                (app.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager)
                    .currentInterruptionFilter != NotificationManager.INTERRUPTION_FILTER_ALL,
            )
            .put("sound_profile", soundProfile(app))
            .put(
                "media_playing",
                (app.getSystemService(Context.AUDIO_SERVICE) as AudioManager).isMusicActive,
            )
            .put("find_phone_active", findPhoneRingtone?.isPlaying == true)
            .toString()
    }

    private fun collectSimSignals(context: Context): JSONArray {
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.READ_PHONE_STATE) !=
            PackageManager.PERMISSION_GRANTED
        ) return JSONArray()
        val subscriptions = context.getSystemService(Context.TELEPHONY_SUBSCRIPTION_SERVICE)
            as SubscriptionManager
        val telephony = context.getSystemService(Context.TELEPHONY_SERVICE) as TelephonyManager
        val result = JSONArray()
        runCatching { subscriptions.activeSubscriptionInfoList.orEmpty() }
            .getOrDefault(emptyList())
            .sortedBy { it.simSlotIndex }
            .forEach { subscription ->
                val signalLevel = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                    runCatching {
                        telephony.createForSubscriptionId(subscription.subscriptionId)
                            .signalStrength?.level ?: 0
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
        if (json == lastTelemetryJson) return
        lastTelemetryJson = json
        EchoBridge.pushDeviceTelemetry(json)
    }

    @JvmStatic
    fun performQuickAction(context: Context, action: String): String {
        val result = when (action) {
            "toggle_do_not_disturb" -> toggleDoNotDisturb(context)
            "cycle_sound_profile" -> cycleSoundProfile(context)
            "toggle_media_controls" -> toggleMediaPlayback(context)
            "find_my_phone" -> toggleFindMyPhone(context)
            else -> error("Unknown quick action: $action")
        }
        publishTelemetry(context)
        return result
    }

    private fun soundProfile(context: Context): String = when (
        (context.getSystemService(Context.AUDIO_SERVICE) as AudioManager).ringerMode
    ) {
        AudioManager.RINGER_MODE_VIBRATE -> "vibrate"
        AudioManager.RINGER_MODE_SILENT -> "silent"
        else -> "normal"
    }

    private fun clipboardLog(message: String) {
        Log.i("EchoClipboard", message)
        EchoLog.report("clipboard: $message")
    }

    private fun toggleDoNotDisturb(context: Context): String {
        val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        check(manager.isNotificationPolicyAccessGranted) {
            "Notification policy access is required for Do Not Disturb"
        }
        val enabling = manager.currentInterruptionFilter == NotificationManager.INTERRUPTION_FILTER_ALL
        manager.setInterruptionFilter(
            if (enabling) NotificationManager.INTERRUPTION_FILTER_NONE
            else NotificationManager.INTERRUPTION_FILTER_ALL,
        )
        return if (enabling) "Do Not Disturb enabled" else "Do Not Disturb disabled"
    }

    private fun cycleSoundProfile(context: Context): String {
        val audio = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
        val next = when (audio.ringerMode) {
            AudioManager.RINGER_MODE_NORMAL -> AudioManager.RINGER_MODE_VIBRATE
            AudioManager.RINGER_MODE_VIBRATE -> AudioManager.RINGER_MODE_SILENT
            else -> AudioManager.RINGER_MODE_NORMAL
        }
        audio.ringerMode = next
        return when (next) {
            AudioManager.RINGER_MODE_VIBRATE -> "Sound profile: vibrate"
            AudioManager.RINGER_MODE_SILENT -> "Sound profile: silent"
            else -> "Sound profile: normal"
        }
    }

    private fun toggleMediaPlayback(context: Context): String {
        val audio = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
        audio.dispatchMediaKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE))
        audio.dispatchMediaKeyEvent(KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE))
        return "Media play/pause sent"
    }

    private fun toggleFindMyPhone(context: Context): String {
        val current = findPhoneRingtone
        if (current?.isPlaying == true) {
            current.stop()
            findPhoneRingtone = null
            return "Phone ringing stopped"
        }
        val uri = RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE)
        val ringtone = RingtoneManager.getRingtone(context.applicationContext, uri)
            ?: error("No ringtone is configured")
        ringtone.play()
        findPhoneRingtone = ringtone
        return "Phone is ringing"
    }
}
