package com.echo.android

import android.content.Intent
import android.os.Bundle
import android.util.Log
import android.widget.Button
import android.widget.LinearLayout
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat

/**
 * Minimal Milestone 9 launcher: a single button starts the foreground
 * [EchoService], which owns the phone-side Echo lifecycle.
 */
class MainActivity : AppCompatActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val startButton = Button(this).apply {
            text = getString(R.string.start_echo)
        }
        startButton.setOnClickListener {
            // ContextCompat.startForegroundService handles the API-26
            // requirement internally (falls back to startService on 24-25),
            // so this compiles and runs with minSdk = 24.
            ContextCompat.startForegroundService(this, Intent(this, EchoService::class.java))
            Log.d("Echo", "requested to start EchoService")
        }

        setContentView(
            LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                addView(startButton)
            }
        )
    }
}
