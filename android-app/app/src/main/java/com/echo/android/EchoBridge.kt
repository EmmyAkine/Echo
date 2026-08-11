package com.echo.android

import android.util.Log

/**
 * Kotlin front-end for the Rust `crates/android` JNI bridge.
 *
 * Milestone 9: [startEchoService] hands Kotlin's app-private storage path to
 * Rust and spawns a background Rust thread that runs the shared phone-side
 * lifecycle (discovery -> `DeviceInfo` reply -> TCP -> Hello/Pong heartbeat) —
 * the same `transport::phone` code the desktop `--simulate-phone` mode runs.
 * The role keeps running until [stopEchoService] fires Rust's shutdown channel.
 *
 * The JNI symbols these resolve to are
 * `Java_com_echo_android_EchoBridge_startEchoService` /
 * `..._stopEchoService`, in the library named `echo_android`
 * (libecho_android.so).
 */
object EchoBridge {
    private const val TAG = "EchoBridge"

    init {
        System.loadLibrary("echo_android")
        Log.d(TAG, "loaded libecho_android.so")
    }

    /**
     * Start the phone role, persisting the device UUID beneath `storagePath`
     * (typically `filesDir.absolutePath`). Returns immediately; the role runs
     * on its own Rust thread until [stopEchoService] is called.
     */
    external fun startEchoService(storagePath: String)

    /** Stop the running phone role. */
    external fun stopEchoService()
}
