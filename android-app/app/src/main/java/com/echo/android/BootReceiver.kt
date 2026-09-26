package com.echo.android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.core.content.ContextCompat

/**
 * Milestone 16: boot-persistent, self-healing Android service.
 *
 * Registered in the manifest for `android.intent.action.BOOT_COMPLETED`. On
 * boot it starts [EchoService] — via [ContextCompat.startForegroundService] —
 * but *only if* the user's persisted `echo_enabled` preference is still `true`.
 * That flag is set to `true` when the user taps Start (or next boot via this
 * receiver once already enabled) and cleared on a deliberate Stop, so a
 * deliberate "Stop Echo" is never silently undone at the next reboot while the
 * living-room scenario still gets zero-manual-step startup after a reboot.
 */
class BootReceiver : BroadcastReceiver() {

    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_BOOT_COMPLETED) return
        val enabled = context.getSharedPreferences(EchoService.PREFS_NAME, Context.MODE_PRIVATE)
            .getBoolean(EchoService.PREF_ECHO_ENABLED, false)
        Log.d("Echo", "boot received; echo_enabled=$enabled")
        if (!enabled) return
        Log.d("Echo", "boot: starting EchoService")
        ContextCompat.startForegroundService(context, Intent(context, EchoService::class.java))
    }
}