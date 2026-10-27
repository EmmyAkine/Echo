package com.echo.release

import android.Manifest
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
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
    private lateinit var content: FrameLayout
    private lateinit var navigation: LinearLayout
    private var screen = ReleaseScreen.HOME
    private var state = ReleaseUiState()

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
        renderShell()
    }

    private fun renderShell() {
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(EchoPalette.BACKGROUND)
        }
        content = FrameLayout(this).apply {
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                0,
                1f,
            )
        }
        navigation = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setBackgroundColor(EchoPalette.SURFACE)
        }
        root.addView(content)
        root.addView(navigation)
        setContentView(root)
        render()
    }

    private fun render() {
        content.removeAllViews()
        val body = when (screen) {
            ReleaseScreen.HOME -> buildHomeScreen(this, state, ::navigate, ::confirmLockPc)
            ReleaseScreen.TRANSFERS -> buildTransfersScreen(this, state) {
                filePicker.launch(arrayOf("*/*"))
            }
            ReleaseScreen.PAIRING -> buildPairingScreen(this, state) {
                state = state.copy(pairingActive = true)
                render()
            }
            ReleaseScreen.PERMISSIONS -> buildPermissionsScreen(
                this,
                onNotifications = ::openNotificationSettings,
                onBackground = ::openBatterySettings,
            )
            ReleaseScreen.SETTINGS -> buildSettingsScreen(
                this,
                onPairing = { navigate(ReleaseScreen.PAIRING) },
                onPermissions = { navigate(ReleaseScreen.PERMISSIONS) },
            )
        }
        content.addView(ScrollView(this).apply {
            isFillViewport = true
            addView(body)
        })
        navigation.removeAllViews()
        ReleaseScreen.entries.forEach { destination ->
            navigation.addView(navButton(destination, destination == screen) {
                navigate(destination)
            }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        }
    }

    private fun navigate(destination: ReleaseScreen) {
        screen = destination
        render()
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
