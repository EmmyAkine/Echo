package com.echo.release

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import android.widget.Toast
import androidx.core.content.ContextCompat
import com.echo.android.EchoLog
import com.echo.android.EchoBridge
import com.echo.android.EchoShareLocation
import com.echo.android.EchoService
import java.io.File

/** Android Share-sheet entry point for the existing desktop pull interface. */
class ShareActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val uris = sharedUris(intent)
        if (uris.isEmpty()) {
            Toast.makeText(this, "No shared file found", Toast.LENGTH_SHORT).show()
            finish()
            return
        }
        if (!EchoService.isRunning() || !EchoService.isConnected()) {
            Toast.makeText(this, "Connect a PC before sharing through Echo", Toast.LENGTH_LONG).show()
            finish()
            return
        }
        val targetDir = EchoShareLocation.directory(this)
        targetDir.mkdirs()
        var copied = 0
        uris.forEach { if (copySharedUri(it, targetDir)) copied++ }
        if (copied > 0) {
            Toast.makeText(this, "$copied file(s) queued for the connected PC", Toast.LENGTH_LONG).show()
        } else {
            Toast.makeText(this, "Echo could not stage the shared file", Toast.LENGTH_LONG).show()
        }
        finish()
    }

    @Suppress("DEPRECATION")
    private fun sharedUris(intent: Intent): List<Uri> = when (intent.action) {
        Intent.ACTION_SEND -> intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)?.let(::listOf).orEmpty()
        Intent.ACTION_SEND_MULTIPLE -> intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty()
        else -> emptyList()
    }

    private fun copySharedUri(uri: Uri, targetDir: File): Boolean = runCatching {
        val name = displayName(uri).ifBlank { "shared-${System.currentTimeMillis()}" }
        val target = uniqueTarget(targetDir, safeFileName(name))
        contentResolver.openInputStream(uri)?.use { input -> target.outputStream().use { output -> input.copyTo(output) } } ?: error("input unavailable")
        EchoBridge.requestSharePull(EchoShareLocation.remotePath(target))
        EchoLog.onStatus("share pull requested: ${target.absolutePath}")
    }.isSuccess

    private fun displayName(uri: Uri): String = contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
        if (cursor.moveToFirst()) cursor.getString(0).orEmpty() else ""
    } ?: uri.lastPathSegment.orEmpty()

    private fun safeFileName(name: String): String = name.replace(Regex("[\\\\/:*?\"<>|]"), "_").trim().ifBlank { "shared.bin" }

    private fun uniqueTarget(dir: File, name: String): File {
        var candidate = File(dir, name)
        if (!candidate.exists()) return candidate
        val base = candidate.nameWithoutExtension
        val extension = candidate.extension.takeIf { it.isNotEmpty() }?.let { ".${it}" }.orEmpty()
        var index = 1
        while (candidate.exists()) { candidate = File(dir, "$base-$index$extension"); index++ }
        return candidate
    }
}
