package com.echo.android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

class EchoNotificationActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            ACTION_STOP_ECHO -> {
                context.getSharedPreferences(EchoService.PREFS_NAME, Context.MODE_PRIVATE)
                    .edit()
                    .putBoolean(EchoService.PREF_ECHO_ENABLED, false)
                    .apply()
                EchoBridge.stopEchoService()
                context.stopService(Intent(context, EchoService::class.java))
            }
        }
    }

    companion object {
        const val ACTION_STOP_ECHO = "com.echo.release.action.STOP_ECHO"
    }
}
