package com.echo.android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.app.RemoteInput
import android.os.Bundle
import android.graphics.Bitmap
import android.graphics.Canvas
import android.provider.Telephony
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.telephony.TelephonyManager
import android.util.Log
import android.util.Base64
import org.json.JSONArray
import java.io.ByteArrayOutputStream

class EchoNotificationListenerService : NotificationListenerService() {
    companion object {
        @Volatile private var activeInstance: EchoNotificationListenerService? = null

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
        Log.i("EchoNotifications", "notification listener connected")
        EchoLog.report("notification listener connected")
        activeNotifications?.forEach { onNotificationPosted(it) }
    }

    override fun onListenerDisconnected() {
        activeInstance = null
        Log.w("EchoNotifications", "notification listener disconnected")
        EchoLog.report("notification listener disconnected")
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
        Log.i("EchoNotifications", "notification posted callback package=${sbn.packageName} key=${sbn.key}")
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
        val appName = runCatching {
            packageManager.getApplicationLabel(packageManager.getApplicationInfo(sbn.packageName, 0)).toString()
        }.getOrDefault(sbn.packageName)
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
            appName,
            title,
            body,
            sbn.postTime / 1000L,
            appIconBase64(sbn.packageName),
            canReply,
            actions.toString(),
        )
        Log.i("EchoNotifications", "notification forwarded to Rust package=${sbn.packageName}")
        EchoLog.report("notification posted: ${sbn.packageName}: $title $body")
    }

    private fun appIconBase64(targetPackage: String): String = runCatching {
        val drawable = packageManager.getApplicationIcon(targetPackage)
        val size = 48
        val bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        drawable.setBounds(0, 0, size, size)
        drawable.draw(canvas)
        ByteArrayOutputStream().use { output ->
            bitmap.compress(Bitmap.CompressFormat.PNG, 90, output)
            Base64.encodeToString(output.toByteArray(), Base64.NO_WRAP)
        }
    }.getOrDefault("")

    override fun onNotificationRemoved(sbn: StatusBarNotification?) {
        if (sbn?.packageName == packageName) return
        Log.i("EchoNotifications", "notification removed callback package=${sbn?.packageName.orEmpty()} key=${sbn?.key.orEmpty()}")
        sbn?.key?.let(EchoBridge::dismissNotification)
        EchoLog.report("notification removed: ${sbn?.packageName.orEmpty()}")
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
