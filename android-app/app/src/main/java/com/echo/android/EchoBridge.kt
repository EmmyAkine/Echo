package com.echo.android

import android.util.Log

/**
 * Kotlin front-end for the Rust `crates/android` JNI bridge.
 *
 * Milestone 8: [startDiscoveryListener] BLOCKS — it is a Rust function driven
 * by real UDP traffic — so it MUST be called off the main/UI thread.
 *
 * The JNI symbol this resolves to is
 * `Java_com_echo_android_EchoBridge_startDiscoveryListener`, and it loads the
 * library named `echo_android` (the `[lib] name` of the Rust crate), i.e.
 * libecho_android.so.
 */
object EchoBridge {
    private const val TAG = "EchoBridge"

    init {
        System.loadLibrary("echo_android")
        Log.d(TAG, "loaded libecho_android.so")
    }

    /**
     * Blocks until a discovery request arrives on the UDP discovery port, then
     * returns the requester's IP string ("" on any error).
     */
    external fun startDiscoveryListener(): String

}