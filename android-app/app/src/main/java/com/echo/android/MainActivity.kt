package com.echo.android

import android.os.Bundle
import android.util.Log
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import androidx.appcompat.app.AppCompatActivity
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Milestone 8 proof: tap the button, then run the desktop discoverer on the
 * same LAN. The Rust JNI function receives the real UDP discovery request and
 * returns the desktop's IP to Kotlin, which logs it and shows it on screen.
 */
class MainActivity : AppCompatActivity() {

    private lateinit var status: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val startButton = Button(this).apply {
            text = getString(R.string.start_echo)
        }
        status = TextView(this).apply {
            text = getString(R.string.initial_status)
            textSize = 14f
        }

        setContentView(
            LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                addView(startButton)
                addView(status)
            }
        )

        startButton.setOnClickListener {
            status.text = getString(R.string.listening)
            // JNI call blocks — run it on the IO dispatcher, never the main thread.
            lifecycleScope.launch(Dispatchers.IO) {
                val ip = EchoBridge.startDiscoveryListener()
                val message = getString(R.string.discovered_from, ip)
                withContext(Dispatchers.Main) {
                    status.text = message
                }
                Log.d("Echo", message)
            }
        }
    }
}