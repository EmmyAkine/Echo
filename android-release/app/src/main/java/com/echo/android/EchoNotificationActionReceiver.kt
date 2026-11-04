package com.echo.android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

class EchoNotificationActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            ACTION_STOP_ECHO -> {
                EchoService.stopFromNotification(context)
            }
        }
    }

    companion object {
        const val ACTION_STOP_ECHO = "com.echo.release.action.STOP_ECHO"
    }
}
