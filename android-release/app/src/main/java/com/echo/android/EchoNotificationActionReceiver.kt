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
            ACTION_START_ECHO -> {
                EchoService.startFromNotification(context)
            }
        }
    }

    companion object {
        const val ACTION_STOP_ECHO = "com.echo.release.action.STOP_ECHO"
        const val ACTION_START_ECHO = "com.echo.release.action.START_ECHO"
    }
}
