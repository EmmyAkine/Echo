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
import android.util.Base64
import android.util.Log
import androidx.annotation.WorkerThread
import org.json.JSONArray
import java.io.ByteArrayOutputStream
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors

/** Bridges Android notifications and their actions to the trusted desktop. */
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
        activeNotifications.orEmpty().forEach(::enqueueNotification)
    }

    override fun onListenerDisconnected() {
        activeInstance = null
        super.onListenerDisconnected()
    }

    override fun onDestroy() {
        if (activeInstance === this) activeInstance = null
        notificationExecutor.shutdownNow()
        super.onDestroy()
    }

    override fun onNotificationPosted(sbn: StatusBarNotification?) {
        enqueueNotification(sbn)
    }

    private val notificationExecutor = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "EchoNotificationWorker")
    }

    private fun enqueueNotification(sbn: StatusBarNotification?) {
        if (sbn == null || sbn.packageName == packageName) return
        val notification = sbn.notification ?: return
        if (notification.flags and Notification.FLAG_GROUP_SUMMARY != 0) return

        runCatching {
            notificationExecutor.execute { processNotification(sbn, notification) }
        }.onFailure { error ->
            Log.e("EchoNotifications", "failed to queue notification ${sbn.key}", error)
        }
    }

    @WorkerThread
    private fun processNotification(sbn: StatusBarNotification, notification: Notification) {
        val extras = notification.extras
        val title = extras.getCharSequence("android.title")?.toString().orEmpty()
        val body = extras.getCharSequence("android.text")?.toString().orEmpty()
        val metadata = resolveAppMetadata(sbn, notification)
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
            metadata.appName,
            title,
            body,
            sbn.postTime / 1000L,
            metadata.iconBase64,
            canReply,
            actions.toString(),
        )
        EchoLog.report("notification received: ${metadata.appName} - ${title.ifEmpty { "untitled" }}")
    }

    @WorkerThread
    private fun resolveAppMetadata(sbn: StatusBarNotification, notification: Notification): AppMetadata {
        val cacheKey = "${sbn.user}:${sbn.packageName}"
        appMetadataCache[cacheKey]?.let { cached ->
            if (cached.iconBase64.isNotEmpty()) return cached
            return cached.copy(iconBase64 = notificationIconBase64(sbn.packageName, notification))
        }

        val info = try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                packageManager.getApplicationInfo(
                    sbn.packageName,
                    android.content.pm.PackageManager.ApplicationInfoFlags.of(0),
                )
            } else {
                @Suppress("DEPRECATION")
                packageManager.getApplicationInfo(sbn.packageName, 0)
            }
        } catch (error: Exception) {
            val channel = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                notification.channelId
            } else {
                "<pre-O>"
            }
            Log.e(
                "EchoNotifications",
                "getApplicationInfo failed " +
                    "package=${sbn.packageName} " +
                    "sbnUser=${sbn.user} " +
                    "listenerUser=${android.os.Process.myUserHandle()} " +
                    "uid=${sbn.uid} " +
                    "id=${sbn.id} " +
                    "tag=${sbn.tag} " +
                    "key=${sbn.key} " +
                    "channel=$channel " +
                    "sdk=${Build.VERSION.SDK_INT} " +
                    "device=${Build.MANUFACTURER} ${Build.MODEL}",
                error,
            )
            return AppMetadata(sbn.packageName, notificationIconBase64(sbn.packageName, notification))
        }

        val resolved = try {
            AppMetadata(
                appName = packageManager.getApplicationLabel(info).toString(),
                iconBase64 = drawableBase64(packageManager.getApplicationIcon(info)),
            )
        } catch (error: Exception) {
            Log.e(
                "EchoNotifications",
                "application label/icon resolution failed package=${sbn.packageName} key=${sbn.key}",
                error,
            )
            null
        }

        if (resolved != null) {
            appMetadataCache[cacheKey] = resolved
            if (resolved.iconBase64.isNotEmpty()) return resolved
            return resolved.copy(iconBase64 = notificationIconBase64(sbn.packageName, notification))
        }
        return AppMetadata(sbn.packageName, notificationIconBase64(sbn.packageName, notification))
    }

    private fun notificationIconBase64(packageName: String, notification: Notification): String {
        val iconContext = runCatching {
            createPackageContext(packageName, CONTEXT_IGNORE_SECURITY)
        }.getOrNull() ?: return ""
        val drawable = runCatching {
            notification.getLargeIcon()?.loadDrawable(iconContext)
                ?: notification.smallIcon?.loadDrawable(iconContext)
        }.getOrNull() ?: return ""
        return drawableBase64(drawable)
    }

    private fun drawableBase64(drawable: Drawable): String = runCatching {
        val bitmap = Bitmap.createBitmap(48, 48, Bitmap.Config.ARGB_8888)
        Canvas(bitmap).also {
            drawable.setBounds(0, 0, 48, 48)
            drawable.draw(it)
        }
        ByteArrayOutputStream().use { output ->
            bitmap.compress(Bitmap.CompressFormat.PNG, 90, output)
            Base64.encodeToString(output.toByteArray(), Base64.NO_WRAP)
        }
    }.getOrDefault("")

    private data class AppMetadata(val appName: String, val iconBase64: String)

    override fun onNotificationRemoved(sbn: StatusBarNotification?) {
        if (sbn?.packageName == packageName) return
        sbn?.key?.let(EchoBridge::dismissNotification)
    }
}

class SmsReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Telephony.Sms.Intents.SMS_RECEIVED_ACTION) return
        ProductivityProvider.invalidateSmsCache()
        Telephony.Sms.Intents.getMessagesFromIntent(intent).forEach { message ->
            EchoLog.report("sms received: ${message.originatingAddress.orEmpty()}: ${message.messageBody.orEmpty()}")
        }
    }
}

class CallStateReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != TelephonyManager.ACTION_PHONE_STATE_CHANGED) return
        val state = intent.getStringExtra(TelephonyManager.EXTRA_STATE).orEmpty()
        if (state == TelephonyManager.EXTRA_STATE_IDLE) ProductivityProvider.invalidateCallLogCache()
        EchoLog.report("call state: $state")
    }
}
