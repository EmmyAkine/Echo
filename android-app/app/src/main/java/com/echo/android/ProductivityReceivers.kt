package com.echo.android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.provider.Telephony
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.telephony.TelephonyManager

class EchoNotificationListenerService : NotificationListenerService() {
    override fun onNotificationPosted(sbn: StatusBarNotification?) {
        val notification = sbn?.notification ?: return
        val extras = notification.extras
        val title = extras.getCharSequence("android.title")?.toString().orEmpty()
        val body = extras.getCharSequence("android.text")?.toString().orEmpty()
        EchoLog.report("notification posted: ${sbn.packageName}: $title $body")
    }

    override fun onNotificationRemoved(sbn: StatusBarNotification?) {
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
