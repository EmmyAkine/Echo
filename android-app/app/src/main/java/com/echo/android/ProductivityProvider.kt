package com.echo.android

import android.content.Context
import android.provider.CallLog
import android.provider.Telephony
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject

object ProductivityProvider {
    private val cacheLock = Any()
    private var cachedThreads: String? = null
    private val cachedMessages = mutableMapOf<String, String>()
    private var cachedCallLog: String? = null

    fun invalidateSmsCache() = synchronized(cacheLock) {
        cachedThreads = null
        cachedMessages.clear()
        Log.d("Echo", "SMS provider cache invalidated")
    }

    fun invalidateCallLogCache() = synchronized(cacheLock) {
        cachedCallLog = null
        Log.d("Echo", "Call-log provider cache invalidated")
    }

    @JvmStatic
    fun smsThreads(context: Context): String {
        synchronized(cacheLock) {
            cachedThreads?.let {
                Log.d("Echo", "SMS provider cache hit: threads")
                return it
            }
        }
        val result = querySmsThreads(context)
        synchronized(cacheLock) { cachedThreads = result }
        return result
    }

    @JvmStatic
    fun smsMessages(context: Context, threadId: String): String {
        synchronized(cacheLock) {
            cachedMessages[threadId]?.let {
                Log.d("Echo", "SMS provider cache hit: messages thread=$threadId")
                return it
            }
        }
        val result = querySmsMessages(context, threadId)
        synchronized(cacheLock) { cachedMessages[threadId] = result }
        return result
    }

    @JvmStatic
    fun callLog(context: Context): String {
        synchronized(cacheLock) {
            cachedCallLog?.let {
                Log.d("Echo", "Call-log provider cache hit")
                return it
            }
        }
        val result = queryCallLog(context)
        synchronized(cacheLock) { cachedCallLog = result }
        return result
    }

    private fun querySmsThreads(context: Context): String {
        Log.d("Echo", "SMS provider query started: threads")
        val rows = linkedMapOf<String, JSONObject>()
        context.contentResolver.query(
            Telephony.Sms.CONTENT_URI,
            arrayOf(Telephony.Sms.THREAD_ID, Telephony.Sms.ADDRESS, Telephony.Sms.BODY, Telephony.Sms.DATE, Telephony.Sms.READ),
            null,
            null,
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

    private fun querySmsMessages(context: Context, threadId: String): String {
        Log.d("Echo", "SMS provider query started: messages thread=$threadId")
        val result = JSONArray()
        context.contentResolver.query(
            Telephony.Sms.CONTENT_URI,
            arrayOf(Telephony.Sms._ID, Telephony.Sms.ADDRESS, Telephony.Sms.BODY, Telephony.Sms.DATE, Telephony.Sms.TYPE),
            "${Telephony.Sms.THREAD_ID} = ?",
            arrayOf(threadId),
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

    private fun queryCallLog(context: Context): String {
        Log.d("Echo", "Call-log provider query started")
        val result = JSONArray()
        context.contentResolver.query(
            CallLog.Calls.CONTENT_URI,
            arrayOf(CallLog.Calls.NUMBER, CallLog.Calls.CACHED_NAME, CallLog.Calls.DATE, CallLog.Calls.DURATION, CallLog.Calls.TYPE),
            null,
            null,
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
}
