package com.echo.release

import android.Manifest
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import android.widget.Toast
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AlertDialog
import androidx.appcompat.app.AppCompatActivity

/**
 * Production phone UI entrypoint. The test harness remains in android-app;
 * this separate project owns the release information architecture and visual
 * surface while its runtime adapter is integrated independently.
 */
class MainActivity : AppCompatActivity() {
    private var screen = ReleaseScreen.HOME
    private var state = ReleaseUiState(connected = true, pairedPcName = "Emmy-ThinkPad")
    private lateinit var designView: EchoDesignView

    private val filePicker = registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri ?: return@registerForActivityResult
        val name = uri.lastPathSegment?.substringAfterLast('/') ?: "Selected file"
        state = state.copy(selectedFileName = name)
        render()
        Toast.makeText(this, "File selected for Echo", Toast.LENGTH_SHORT).show()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.statusBarColor = EchoPalette.BACKGROUND
        window.navigationBarColor = EchoPalette.BACKGROUND
        designView = EchoDesignView(
            context = this,
            state = state,
            screen = screen,
            onSelectFile = { filePicker.launch(arrayOf("*/*")) },
            onLockPc = ::confirmLockPc,
            onStartPairing = {
                state = state.copy(pairingActive = true)
                render()
            },
            onPermissions = ::openNotificationSettings,
            onSettings = { navigate(ReleaseScreen.SETTINGS) },
        )
        setContentView(designView)
    }

    private fun navigate(destination: ReleaseScreen) {
        screen = destination
        render()
    }

    private fun render() {
        designView.update(screen, state)
    }

    private fun confirmLockPc() {
        val pcName = state.pairedPcName ?: "your PC"
        AlertDialog.Builder(this)
            .setTitle("Lock $pcName?")
            .setMessage("Echo will send a lock command to the connected PC.")
            .setNegativeButton("Cancel", null)
            .setPositiveButton("Lock PC") { _, _ ->
                Toast.makeText(this, "PC lock command is ready for the Echo connection", Toast.LENGTH_LONG).show()
            }
            .show()
    }

    private fun openNotificationSettings() {
        startActivity(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).apply {
            putExtra(Settings.EXTRA_APP_PACKAGE, packageName)
        })
    }

    private fun openBatterySettings() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS).apply {
                data = Uri.parse("package:$packageName")
            })
        } else {
            startActivity(Intent(Settings.ACTION_SETTINGS))
        }
    }
}
