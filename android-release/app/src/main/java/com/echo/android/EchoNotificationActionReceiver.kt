package com.echo.android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.core.content.ContextCompat

class EchoNotificationActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            ACTION_DISCONNECT -> {
                EchoBridge.stopEchoService()
                context.stopService(Intent(context, EchoService::class.java))
            }
            ACTION_CONNECT -> {
                if (!EchoService.isRunning()) {
                    ContextCompat.startForegroundService(context, Intent(context, EchoService::class.java))
                }
                open(context, "PAIRING")
            }
            ACTION_MANAGE -> open(context, "SETTINGS")
        }
    }

    private fun open(context: Context, destination: String) {
        context.startActivity(Intent(context, Class.forName("com.echo.release.MainActivity")).apply {
            putExtra("echo_destination", destination)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        })
    }

    companion object {
        const val ACTION_CONNECT = "com.echo.release.action.CONNECT"
        const val ACTION_DISCONNECT = "com.echo.release.action.DISCONNECT"
        const val ACTION_MANAGE = "com.echo.release.action.MANAGE"
    }
}
