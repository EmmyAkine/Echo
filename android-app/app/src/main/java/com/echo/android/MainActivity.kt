package com.echo.android

import android.content.Intent
import android.os.Bundle
import android.util.Log
import android.widget.Button
import android.widget.CheckBox
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat

/**
 * Dev launcher: Start/Stop the foreground [EchoService] (which owns the phone
 * role), and mirror the phone role's Rust lifecycle lines on screen beneath the
 * buttons — the same lines that go to Logcat.
 */
class MainActivity : AppCompatActivity() {

    private lateinit var logView: TextView
    private var uiListener: ((String) -> Unit)? = null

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

        val stopButton = Button(this).apply {
            text = getString(R.string.stop_echo)
        }
        stopButton.setOnClickListener {
            // Signal Rust (via service onDestroy) and stop the service.
            EchoBridge.stopEchoService()
            stopService(Intent(this, EchoService::class.java))
            appendLine("stopped phone role")
        }

        logView = TextView(this).apply {
            textSize = 12f
            setTextIsSelectable(true)
        }

        val heartbeatCheckBox = CheckBox(this).apply {
            text = getString(R.string.log_heartbeats)
            // Default off matches Rust HEARTBEAT_VISIBLE (heartbeats fire every
            // few seconds and would otherwise flood the on-screen log).
            isChecked = false
            setOnCheckedChangeListener { _, isChecked ->
                EchoBridge.setHeartbeatLogging(isChecked)
                appendLine(if (isChecked) "heartbeat logging: on" else "heartbeat logging: off")
            }
        }

        setContentView(
            LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                addView(
                    LinearLayout(this.context).apply {
                        orientation = LinearLayout.HORIZONTAL
                        addView(startButton)
                        addView(stopButton)
                    }
                )
                addView(heartbeatCheckBox)
                addView(
                    ScrollView(this.context).apply {
                        addView(logView)
                    }
                )
            }
        )

        // Wire the on-screen log to Rust status lines (EchoLog is a singleton,
        // so even lines emitted before this registration get replayed).
        uiListener = { line -> runOnUiThread { appendLine(line) } }
        EchoLog.addListener(uiListener!!)
        setButtonsFromState()
    }

    private fun setButtonsFromState() {
        // Simple dev helper: reflect that the role may already be running.
        // We can't query Rust state here, so we just log a hint.
        appendLine("ready — tap Start Echo")
    }

    private fun appendLine(line: String) {
        logView.append("$line\n")
        // Re-trim the TextView's internal buffer so a long dev session doesn't
        // grow the view unboundedly.
        val maxLines = 300
        if (logView.lineCount > maxLines) {
            val excess = logView.lineCount - maxLines
            val idx = logView.layout.getLineStart(excess)
            logView.text = logView.text.subSequence(idx, logView.text.length)
        }
    }

    override fun onDestroy() {
        uiListener?.let { EchoLog.removeListener(it) }
        uiListener = null
        super.onDestroy()
    }
}

