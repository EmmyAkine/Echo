package com.echo.android

import android.content.Context
import android.provider.CallLog
import android.provider.Telephony
import android.telephony.SubscriptionManager
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject

object ProductivityProvider {
    fun invalidateSmsCache() {
        Log.d("Echo", "SMS provider change observed")
    }

    fun invalidateCallLogCache() {
        Log.d("Echo", "Call-log provider change observed")
    }

    @JvmStatic
    fun smsThreads(context: Context, sinceTimestampUnix: Long): String {
        return querySmsThreads(context, sinceTimestampUnix)
    }

    @JvmStatic
    fun smsMessages(context: Context, threadId: String, sinceTimestampUnix: Long): String {
        return querySmsMessages(context, threadId, sinceTimestampUnix)
    }

    @JvmStatic
    fun callLog(context: Context, sinceTimestampUnix: Long): String {
        return queryCallLog(context, sinceTimestampUnix)
    }

    @JvmStatic
    fun smsSubscriptions(context: Context): String {
        val manager = context.getSystemService(SubscriptionManager::class.java)
        val defaultId = SubscriptionManager.getDefaultSmsSubscriptionId()
        val result = JSONArray()
        manager.activeSubscriptionInfoList.orEmpty()
            .sortedBy { it.simSlotIndex }
            .forEach { subscription ->
                result.put(JSONObject()
                    .put("subscription_id", subscription.subscriptionId)
                    .put("slot_index", subscription.simSlotIndex)
                    .put("display_name", subscription.displayName?.toString().orEmpty())
                    .put("carrier_name", subscription.carrierName?.toString().orEmpty())
                    .put("is_default", subscription.subscriptionId == defaultId))
            }
        return result.toString()
    }

    private fun querySmsThreads(context: Context, sinceTimestampUnix: Long): String {
        Log.d("Echo", "SMS provider query started: threads since=$sinceTimestampUnix")
        val rows = linkedMapOf<String, JSONObject>()
        val selection = if (sinceTimestampUnix > 0) "${Telephony.Sms.DATE} > ?" else null
        val selectionArgs = if (sinceTimestampUnix > 0) {
            arrayOf(toProviderMillis(sinceTimestampUnix).toString())
        } else {
            null
        }
        context.contentResolver.query(
            Telephony.Sms.CONTENT_URI,
            arrayOf(Telephony.Sms.THREAD_ID, Telephony.Sms.ADDRESS, Telephony.Sms.BODY, Telephony.Sms.DATE, Telephony.Sms.READ),
            selection,
            selectionArgs,
            "${Telephony.Sms.DATE} DESC"
        )?.use { cursor ->
            while (cursor.moveToNext()) {
                val threadId = cursor.getString(0) ?: continue
                if (rows.containsKey(threadId)) continue
                rows[threadId] = JSONObject()
                    .put("thread_id", threadId)
                    .put("display_name", cursor.getString(1).orEmpty())
                    .put("last_body", cursor.getString(2).orEmpty())
                    .put("timestamp_unix", cursor.getLong(3) / 1000)
                    .put("unread_count", if (cursor.getInt(4) == 0) 1 else 0)
            }
        }
        Log.d("Echo", "SMS provider query finished: threads=${rows.size}")
        return JSONArray(rows.values.toList()).toString()
    }

    private fun querySmsMessages(
        context: Context,
        threadId: String,
        sinceTimestampUnix: Long
    ): String {
        Log.d("Echo", "SMS provider query started: messages thread=$threadId since=$sinceTimestampUnix")
        val result = JSONArray()
        val selection = if (sinceTimestampUnix > 0) {
            "${Telephony.Sms.THREAD_ID} = ? AND ${Telephony.Sms.DATE} > ?"
        } else {
            "${Telephony.Sms.THREAD_ID} = ?"
        }
        val selectionArgs = if (sinceTimestampUnix > 0) {
            arrayOf(threadId, toProviderMillis(sinceTimestampUnix).toString())
        } else {
            arrayOf(threadId)
        }
        context.contentResolver.query(
            Telephony.Sms.CONTENT_URI,
            arrayOf(Telephony.Sms._ID, Telephony.Sms.ADDRESS, Telephony.Sms.BODY, Telephony.Sms.DATE, Telephony.Sms.TYPE),
            selection,
            selectionArgs,
            "${Telephony.Sms.DATE} ASC"
        )?.use { cursor ->
            while (cursor.moveToNext()) {
                result.put(JSONObject()
                    .put("id", cursor.getString(0).orEmpty())
                    .put("address", cursor.getString(1).orEmpty())
                    .put("body", cursor.getString(2).orEmpty())
                    .put("timestamp_unix", cursor.getLong(3) / 1000)
                    .put("outgoing", cursor.getInt(4) == Telephony.Sms.MESSAGE_TYPE_SENT))
            }
        }
        Log.d("Echo", "SMS provider query finished: messages=${result.length()}")
        return result.toString()
    }

    private fun queryCallLog(context: Context, sinceTimestampUnix: Long): String {
        Log.d("Echo", "Call-log provider query started since=$sinceTimestampUnix")
        val result = JSONArray()
        val selection = if (sinceTimestampUnix > 0) "${CallLog.Calls.DATE} > ?" else null
        val selectionArgs = if (sinceTimestampUnix > 0) {
            arrayOf(toProviderMillis(sinceTimestampUnix).toString())
        } else {
            null
        }
        context.contentResolver.query(
            CallLog.Calls.CONTENT_URI,
            arrayOf(CallLog.Calls.NUMBER, CallLog.Calls.CACHED_NAME, CallLog.Calls.DATE, CallLog.Calls.DURATION, CallLog.Calls.TYPE),
            selection,
            selectionArgs,
            "${CallLog.Calls.DATE} DESC"
        )?.use { cursor ->
            while (cursor.moveToNext()) {
                result.put(JSONObject()
                    .put("number", cursor.getString(0).orEmpty())
                    .put("contact_name", cursor.getString(1))
                    .put("timestamp_unix", cursor.getLong(2) / 1000)
                    .put("duration_seconds", cursor.getLong(3).toInt())
                    .put("direction", when (cursor.getInt(4)) {
                        CallLog.Calls.MISSED_TYPE -> "missed"
                        CallLog.Calls.OUTGOING_TYPE -> "outgoing"
                        else -> "incoming"
                    }))
            }
        }
        Log.d("Echo", "Call-log provider query finished: entries=${result.length()}")
        return result.toString()
    }

    private fun toProviderMillis(timestampUnix: Long): Long {
        return timestampUnix.coerceIn(0, Long.MAX_VALUE / 1000) * 1000
    }
}
