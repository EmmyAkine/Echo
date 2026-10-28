package com.echo.android

import android.content.Context
import android.provider.Telephony
import android.telephony.SubscriptionManager
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject

/** Android provider used by the release bridge for the desktop SMS surface. */
object ProductivityProvider {
    @JvmStatic fun invalidateSmsCache() { Log.d("Echo", "SMS provider change observed") }
    @JvmStatic fun invalidateCallLogCache() { Log.d("Echo", "Call-log provider change observed") }
    @JvmStatic fun callLog(context: Context, sinceTimestampUnix: Long): String = JSONArray().toString()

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
        val result = JSONArray()
        val selection = if (since > 0) "${Telephony.Sms.THREAD_ID} = ? AND ${Telephony.Sms.DATE} > ?" else "${Telephony.Sms.THREAD_ID} = ?"
        val args = if (since > 0) arrayOf(threadId, (since.coerceAtMost(Long.MAX_VALUE / 1000) * 1000).toString()) else arrayOf(threadId)
        context.contentResolver.query(Telephony.Sms.CONTENT_URI, arrayOf(Telephony.Sms._ID, Telephony.Sms.ADDRESS, Telephony.Sms.BODY, Telephony.Sms.DATE, Telephony.Sms.TYPE), selection, args, "${Telephony.Sms.DATE} ASC")?.use { cursor ->
            while (cursor.moveToNext()) result.put(JSONObject().put("id", cursor.getString(0).orEmpty()).put("address", cursor.getString(1).orEmpty()).put("body", cursor.getString(2).orEmpty()).put("timestamp_unix", cursor.getLong(3) / 1000).put("outgoing", cursor.getInt(4) == Telephony.Sms.MESSAGE_TYPE_SENT))
        }
        return result.toString()
    }
}
