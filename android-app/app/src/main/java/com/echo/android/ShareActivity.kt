package com.echo.android

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Environment
import android.provider.OpenableColumns
import android.widget.Toast
import androidx.core.content.ContextCompat
import java.io.File

/**
 * M22 Android Share Sheet entry point.
 *
 * The Rust phone role does not yet expose a JNI command that can stream a
 * content Uri to the paired desktop. For now, shared content is copied into the
 * public Download/EchoShared folder, which the M20 file explorer can browse and
 * pull once the desktop is connected.
 */
class ShareActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val uris = sharedUris(intent)
        if (uris.isEmpty()) {
            Toast.makeText(this, R.string.share_no_file, Toast.LENGTH_SHORT).show()
            finish()
            return
        }

        val targetDir = File(
            Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS),
            "EchoShared"
        )
        targetDir.mkdirs()

        var copied = 0
        for (uri in uris) {
            if (copySharedUri(uri, targetDir)) {
                copied += 1
            }
        }

        if (copied > 0) {
            getSharedPreferences(EchoService.PREFS_NAME, Context.MODE_PRIVATE)
                .edit().putBoolean(EchoService.PREF_ECHO_ENABLED, true).apply()
            ContextCompat.startForegroundService(this, Intent(this, EchoService::class.java))
            Toast.makeText(
                this,
                resources.getQuantityString(R.plurals.share_staged, copied, copied),
                Toast.LENGTH_LONG
            ).show()
        } else {
            Toast.makeText(this, R.string.share_copy_failed, Toast.LENGTH_LONG).show()
        }
        finish()
    }

    @Suppress("DEPRECATION")
    private fun sharedUris(intent: Intent): List<Uri> =
        when (intent.action) {
            Intent.ACTION_SEND -> intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)
                ?.let(::listOf)
                ?: emptyList()
            Intent.ACTION_SEND_MULTIPLE -> intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM)
                ?: emptyList()
            else -> emptyList()
        }

    private fun copySharedUri(uri: Uri, targetDir: File): Boolean {
        return try {
            val name = displayName(uri).ifBlank { "shared-${System.currentTimeMillis()}" }
            val target = uniqueTarget(targetDir, safeFileName(name))
            contentResolver.openInputStream(uri)?.use { input ->
                target.outputStream().use { output -> input.copyTo(output) }
            } ?: return false
            EchoLog.report("share staged: ${target.absolutePath}")
            true
        } catch (e: Exception) {
            EchoLog.report("share failed: ${e.message}")
            false
        }
    }

    private fun displayName(uri: Uri): String {
        contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { cursor ->
                if (cursor.moveToFirst()) {
                    val index = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                    if (index >= 0) return cursor.getString(index) ?: ""
                }
            }
        return uri.lastPathSegment ?: ""
    }

    private fun safeFileName(name: String): String =
        name.replace(Regex("""[\\/:*?"<>|]"""), "_").trim().ifBlank { "shared.bin" }

    private fun uniqueTarget(dir: File, name: String): File {
        var candidate = File(dir, name)
        if (!candidate.exists()) return candidate
        val base = candidate.nameWithoutExtension
        val ext = candidate.extension.takeIf { it.isNotEmpty() }?.let { ".$it" } ?: ""
        var index = 1
        while (candidate.exists()) {
            candidate = File(dir, "$base-$index$ext")
            index += 1
        }
        return candidate
    }
}
