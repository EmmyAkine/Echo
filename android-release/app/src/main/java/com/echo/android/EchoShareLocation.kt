package com.echo.android

import android.content.Context
import java.io.File

/** The phone-side location used by the desktop's existing remote pull. */
object EchoShareLocation {
    fun directory(context: Context): File = context.cacheDir.resolve("echo-share")

    fun remotePath(file: File): String = file.absolutePath
}
