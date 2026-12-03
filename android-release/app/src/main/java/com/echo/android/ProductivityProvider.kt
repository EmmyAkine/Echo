package com.echo.android

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.os.Build
import android.provider.CallLog
import android.provider.Telephony
import android.telephony.SubscriptionManager
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import org.json.JSONArray
import org.json.JSONObject

/** Android provider used by the release bridge for phone productivity surfaces. */
object ProductivityProvider {
    private const val PHONE_NOTIFICATION_CHANNEL = "echo_phone_notifications"

    @JvmStatic
    fun showPhoneNotification(
        context: Context,
        id: String,
        appName: String,
        title: String,
        body: String,
    ) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            Log.w("Echo", "desktop notification was not shown because notifications are disabled")
            return
        }

        val notificationManager = context.getSystemService(NotificationManager::class.java)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            notificationManager.createNotificationChannel(
                NotificationChannel(
                    PHONE_NOTIFICATION_CHANNEL,
                    "Echo desktop notifications",
                    NotificationManager.IMPORTANCE_DEFAULT,
                ),
            )
        }

        val contentTitle = when {
            appName.isBlank() -> title.ifBlank { "Echo Desktop" }
            title.isBlank() -> appName
            else -> "$appName · $title"
        }
        val contentBody = body.ifBlank { "New notification from Echo Desktop" }
        val launchIntent = context.packageManager.getLaunchIntentForPackage(context.packageName)
        val contentIntent = launchIntent?.let {
            PendingIntent.getActivity(
                context,
                id.hashCode(),
                it,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
        }

        val builder = NotificationCompat.Builder(context, PHONE_NOTIFICATION_CHANNEL)
        .setSmallIcon(com.echo.android.R.drawable.ic_echo_status_mark)
            .setLargeIcon(BitmapFactory.decodeResource(context.resources, com.echo.android.R.mipmap.ic_echo_installer))
            .setContentTitle(contentTitle)
            .setContentText(contentBody)
            .setStyle(NotificationCompat.BigTextStyle().bigText(contentBody))
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setPriority(NotificationCompat.PRIORITY_DEFAULT)
            .setAutoCancel(true)

        if (contentIntent != null) builder.setContentIntent(contentIntent)
        notificationManager.notify(id.ifBlank { "$appName:$title:$body" }.hashCode(), builder.build())
    }

    @JvmStatic fun invalidateSmsCache() { Log.d("Echo", "SMS provider change observed") }
    @JvmStatic fun invalidateCallLogCache() { Log.d("Echo", "Call-log provider change observed") }
    @JvmStatic
    fun callLog(context: Context, sinceTimestampUnix: Long): String {
        if (ContextCompat.checkSelfPermission(context, android.Manifest.permission.READ_CALL_LOG) != PackageManager.PERMISSION_GRANTED) {
            Log.w("Echo", "call-log query skipped: READ_CALL_LOG is not granted")
            return JSONArray().toString()
        }
        val result = JSONArray()
        val selection = if (sinceTimestampUnix > 0) "${CallLog.Calls.DATE} > ?" else null
        val selectionArgs = if (sinceTimestampUnix > 0) arrayOf(toProviderMillis(sinceTimestampUnix).toString()) else null
        context.contentResolver.query(
            CallLog.Calls.CONTENT_URI,
            arrayOf(CallLog.Calls.NUMBER, CallLog.Calls.CACHED_NAME, CallLog.Calls.DATE, CallLog.Calls.DURATION, CallLog.Calls.TYPE),
            selection,
            selectionArgs,
            "${CallLog.Calls.DATE} DESC",
        )?.use { cursor ->
            while (cursor.moveToNext()) {
                result.put(
                    JSONObject()
                        .put("number", cursor.getString(0).orEmpty())
                        .put("contact_name", cursor.getString(1))
                        .put("timestamp_unix", cursor.getLong(2) / 1000)
                        .put("duration_seconds", cursor.getLong(3).toInt())
                        .put("direction", when (cursor.getInt(4)) {
                            CallLog.Calls.MISSED_TYPE -> "missed"
                            CallLog.Calls.OUTGOING_TYPE -> "outgoing"
                            else -> "incoming"
                        }),
                )
            }
        }
        return result.toString()
    }

    @JvmStatic fun smsThreads(context: Context, sinceTimestampUnix: Long): String = querySmsThreads(context, sinceTimestampUnix)
    @JvmStatic fun smsMessages(context: Context, threadId: String, sinceTimestampUnix: Long): String = querySmsMessages(context, threadId, sinceTimestampUnix)

    @JvmStatic
    fun smsSubscriptions(context: Context): String {
        val manager = context.getSystemService(SubscriptionManager::class.java)
        val defaultId = SubscriptionManager.getDefaultSmsSubscriptionId()
        val result = JSONArray()
        manager.activeSubscriptionInfoList.orEmpty().sortedBy { it.simSlotIndex }.forEach { subscription ->
            result.put(JSONObject().put("subscription_id", subscription.subscriptionId).put("slot_index", subscription.simSlotIndex).put("display_name", subscription.displayName?.toString().orEmpty()).put("carrier_name", subscription.carrierName?.toString().orEmpty()).put("is_default", subscription.subscriptionId == defaultId))
        }
        return result.toString()
    }

    private fun querySmsThreads(context: Context, since: Long): String {
        if (ContextCompat.checkSelfPermission(context, android.Manifest.permission.READ_SMS) != PackageManager.PERMISSION_GRANTED) {
            return JSONArray().toString()
        }
        val rows = linkedMapOf<String, JSONObject>()
        val selection = if (since > 0) "${Telephony.Sms.DATE} > ?" else null
        val args = if (since > 0) arrayOf((since.coerceAtMost(Long.MAX_VALUE / 1000) * 1000).toString()) else null
        context.contentResolver.query(Telephony.Sms.CONTENT_URI, arrayOf(Telephony.Sms.THREAD_ID, Telephony.Sms.ADDRESS, Telephony.Sms.BODY, Telephony.Sms.DATE, Telephony.Sms.READ), selection, args, "${Telephony.Sms.DATE} DESC")?.use { cursor ->
            while (cursor.moveToNext()) {
                val id = cursor.getString(0) ?: continue
                if (rows.containsKey(id)) continue
                rows[id] = JSONObject().put("thread_id", id).put("display_name", cursor.getString(1).orEmpty()).put("last_body", cursor.getString(2).orEmpty()).put("timestamp_unix", cursor.getLong(3) / 1000).put("unread_count", if (cursor.getInt(4) == 0) 1 else 0)
            }
        }
        return JSONArray(rows.values.toList()).toString()
    }

    private fun querySmsMessages(context: Context, threadId: String, since: Long): String {
        if (ContextCompat.checkSelfPermission(context, android.Manifest.permission.READ_SMS) != PackageManager.PERMISSION_GRANTED) {
            return JSONArray().toString()
        }
        val result = JSONArray()
        val selection = if (since > 0) "${Telephony.Sms.THREAD_ID} = ? AND ${Telephony.Sms.DATE} > ?" else "${Telephony.Sms.THREAD_ID} = ?"
        val args = if (since > 0) arrayOf(threadId, (since.coerceAtMost(Long.MAX_VALUE / 1000) * 1000).toString()) else arrayOf(threadId)
        context.contentResolver.query(Telephony.Sms.CONTENT_URI, arrayOf(Telephony.Sms._ID, Telephony.Sms.ADDRESS, Telephony.Sms.BODY, Telephony.Sms.DATE, Telephony.Sms.TYPE), selection, args, "${Telephony.Sms.DATE} ASC")?.use { cursor ->
            while (cursor.moveToNext()) result.put(JSONObject().put("id", cursor.getString(0).orEmpty()).put("address", cursor.getString(1).orEmpty()).put("body", cursor.getString(2).orEmpty()).put("timestamp_unix", cursor.getLong(3) / 1000).put("outgoing", cursor.getInt(4) == Telephony.Sms.MESSAGE_TYPE_SENT))
        }
        return result.toString()
    }

    private fun toProviderMillis(timestampUnix: Long): Long =
        timestampUnix.coerceIn(0, Long.MAX_VALUE / 1000) * 1000
}
