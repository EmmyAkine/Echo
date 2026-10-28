package com.echo.android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.core.content.ContextCompat

class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        if (intent?.action != Intent.ACTION_BOOT_COMPLETED) return
        val prefs = context.getSharedPreferences(EchoService.PREFS_NAME, Context.MODE_PRIVATE)
        if (prefs.getBoolean(EchoService.PREF_ECHO_ENABLED, false)) {
            ContextCompat.startForegroundService(context, Intent(context, EchoService::class.java))
        }
    }
}
