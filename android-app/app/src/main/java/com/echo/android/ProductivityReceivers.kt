package com.echo.android

import android.app.Notification
import android.app.RemoteInput
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.drawable.Drawable
import android.os.Build
import android.provider.Telephony
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.telephony.TelephonyManager
import android.util.Log
import android.util.Base64
import org.json.JSONArray
import java.io.ByteArrayOutputStream
import java.util.concurrent.ConcurrentHashMap

class EchoNotificationListenerService : NotificationListenerService() {
    companion object {
        @Volatile private var activeInstance: EchoNotificationListenerService? = null
        private val appMetadataCache = ConcurrentHashMap<String, AppMetadata>()

        @JvmStatic
        fun handleRemoteAction(id: String, actionType: String, payload: String?): Boolean {
            val service = activeInstance ?: return false
            return runCatching {
                when (actionType) {
                    "DISMISS" -> service.cancelNotification(id)
                    "DISMISS_ALL" -> service.cancelAllNotifications()
                    "REPLY" -> {
                        val sbn = service.activeNotifications?.firstOrNull { it.key == id } ?: return false
                        val action = sbn.notification.actions?.firstOrNull {
                            it.remoteInputs?.any { input -> input.allowFreeFormInput } == true
                        } ?: return false
                        val inputs = action.remoteInputs ?: return false
                        val intent = Intent()
                        val results = Bundle()
                        inputs.forEach { results.putCharSequence(it.resultKey, payload.orEmpty()) }
                        RemoteInput.addResultsToIntent(inputs, intent, results)
                        action.actionIntent.send(service, 0, intent)
                    }
                    "ACTION" -> {
                        val sbn = service.activeNotifications?.firstOrNull { it.key == id } ?: return false
                        val index = payload?.toIntOrNull() ?: return false
                        val action = sbn.notification.actions?.getOrNull(index) ?: return false
                        action.actionIntent.send(service, 0, Intent())
                    }
                    else -> return false
                }
                true
            }.getOrElse {
                Log.e("EchoNotifications", "remote notification action failed", it)
                false
            }
        }
    }

    override fun onListenerConnected() {
        super.onListenerConnected()
        activeInstance = this
        Log.i("EchoNotifications", "notification listener connected; synchronizing active notifications")
        activeNotifications?.forEach { onNotificationPosted(it) }
    }

    override fun onListenerDisconnected() {
        activeInstance = null
        Log.w("EchoNotifications", "notification listener disconnected")
        super.onListenerDisconnected()
    }

    override fun onDestroy() {
        if (activeInstance === this) activeInstance = null
        super.onDestroy()
    }

    override fun onNotificationPosted(sbn: StatusBarNotification?) {
        if (sbn == null) {
            Log.w("EchoNotifications", "notification posted callback had null status bar notification")
            return
        }
        val notification = sbn.notification ?: run {
            Log.w("EchoNotifications", "notification callback had no notification payload")
            return
        }
        if (sbn.packageName == packageName) {
            Log.d("EchoNotifications", "ignoring Echo's own notification")
            return
        }
        val extras = notification.extras
        val title = extras.getCharSequence("android.title")?.toString().orEmpty()
        val body = extras.getCharSequence("android.text")?.toString().orEmpty()
        val isGroupSummary = notification.flags and Notification.FLAG_GROUP_SUMMARY != 0
        if (isGroupSummary) {
            Log.d(
                "EchoNotifications",
                "ignoring group summary package=${sbn.packageName} key=${sbn.key} groupKey=${sbn.groupKey}"
            )
            return
        }
        val appMetadata = resolveAppMetadata(sbn, notification)
        var canReply = false
        val actions = JSONArray()
        notification.actions?.forEachIndexed { index, action ->
            if (action.remoteInputs?.any { it.allowFreeFormInput } == true) {
                canReply = true
            } else {
                actions.put(JSONArray().put(index.toString()).put(action.title?.toString().orEmpty()))
            }
        }
        EchoBridge.postNotification(
            sbn.key,
            sbn.packageName,
            appMetadata.appName,
            title,
            body,
            sbn.postTime / 1000L,
            appMetadata.iconBase64,
            canReply,
            actions.toString(),
        )
        Log.d(
            "EchoNotifications",
            "forwarded notification package=${sbn.packageName} key=${sbn.key} actions=${notification.actions?.size ?: 0} canReply=$canReply"
        )
        EchoLog.report("notification received: ${appMetadata.appName} - ${title.ifEmpty { "untitled" }}")
    }

    private fun resolveAppMetadata(
        sbn: StatusBarNotification,
        notification: Notification,
    ): AppMetadata {
        val userKey = sbn.user.toString()
        val cacheKey = "$userKey:${sbn.packageName}"
        appMetadataCache[cacheKey]?.let { cached ->
            if (cached.iconBase64.isNotEmpty()) return cached
            return cached.copy(iconBase64 = notificationIconBase64(notification))
        }

        val resolved = runCatching {
            val manager = packageManager
            val info = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                manager.getApplicationInfo(
                    sbn.packageName,
                    android.content.pm.PackageManager.ApplicationInfoFlags.of(0),
                )
            } else {
                @Suppress("DEPRECATION")
                manager.getApplicationInfo(sbn.packageName, 0)
            }
            AppMetadata(
                appName = manager.getApplicationLabel(info).toString(),
                iconBase64 = drawableBase64(manager.getApplicationIcon(info)),
            )
        }.onFailure { error ->
            Log.w(
                "EchoNotifications",
                "app metadata lookup failed package=${sbn.packageName} user=$userKey",
                error,
            )
        }.getOrNull()

        if (resolved != null) {
            appMetadataCache[cacheKey] = resolved
            if (resolved.iconBase64.isNotEmpty()) return resolved
            return resolved.copy(iconBase64 = notificationIconBase64(notification))
        }

        return AppMetadata(
            appName = sbn.packageName,
            iconBase64 = notificationIconBase64(notification),
        )
    }

    private fun notificationIconBase64(notification: Notification): String {
        val drawable = runCatching {
            notification.getLargeIcon()?.loadDrawable(this)
                ?: notification.smallIcon?.loadDrawable(this)
        }.onFailure { error ->
            Log.w("EchoNotifications", "notification icon fallback failed", error)
        }.getOrNull() ?: return ""
        return drawableBase64(drawable)
    }

    private fun drawableBase64(drawable: Drawable): String = runCatching {
        val size = 48
        val bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        drawable.setBounds(0, 0, size, size)
        drawable.draw(canvas)
        ByteArrayOutputStream().use { output ->
            bitmap.compress(Bitmap.CompressFormat.PNG, 90, output)
            Base64.encodeToString(output.toByteArray(), Base64.NO_WRAP)
        }
    }.onFailure { error ->
        Log.w("EchoNotifications", "notification icon encoding failed", error)
    }.getOrDefault("")

    private data class AppMetadata(
        val appName: String,
        val iconBase64: String,
    )

    override fun onNotificationRemoved(sbn: StatusBarNotification?) {
        if (sbn?.packageName == packageName) return
        Log.d("EchoNotifications", "notification removed package=${sbn?.packageName.orEmpty()} key=${sbn?.key.orEmpty()}")
        sbn?.key?.let(EchoBridge::dismissNotification)
    }
}

class SmsReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Telephony.Sms.Intents.SMS_RECEIVED_ACTION) return
        ProductivityProvider.invalidateSmsCache()
        val messages = Telephony.Sms.Intents.getMessagesFromIntent(intent)
        for (message in messages) {
            EchoLog.report(
                "sms received: ${message.originatingAddress.orEmpty()}: ${message.messageBody.orEmpty()}"
            )
        }
    }
}

class CallStateReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != TelephonyManager.ACTION_PHONE_STATE_CHANGED) return
        val state = intent.getStringExtra(TelephonyManager.EXTRA_STATE).orEmpty()
        val number = intent.getStringExtra(TelephonyManager.EXTRA_INCOMING_NUMBER).orEmpty()
        if (state == TelephonyManager.EXTRA_STATE_IDLE) {
            ProductivityProvider.invalidateCallLogCache()
        }
        EchoLog.report("call state: $state $number")
    }
}
