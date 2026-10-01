package com.echo.android

import java.util.concurrent.CopyOnWriteArrayList

/**
 * Shared dev-UI sink for the phone role's Rust-side status lines.
 *
 * [EchoService] passes this object to Rust as the [EchoStatusListener]; Rust
 * calls `onStatus` from its background threads and `EchoLog` fans each line
 * out to whatever UI listeners registered via [addListener]. This decouples the
 * service (which owns the JNI call) from the activity (which owns the TextView).
 */
object EchoLog : EchoStatusListener {

    private val listeners = CopyOnWriteArrayList<(String) -> Unit>()

    /** Keep a bounded ring so the on-screen log doesn't grow forever. */
    private val history = ArrayDeque<String>()
    private const val MAX_LINES = 200

    fun addListener(l: (String) -> Unit) {
        // Replay already-seen lines so a newly created TextView isn't blank.
        synchronized(this) {
            history.forEach(l)
            listeners.add(l)
        }
    }

    fun removeListener(l: (String) -> Unit) {
        listeners.remove(l)
    }

    fun report(line: String) {
        onStatus(line)
    }

    override fun onStatus(line: String) {
        synchronized(this) {
            history.addLast(line)
            while (history.size > MAX_LINES) history.removeFirst()
        }
        listeners.forEach { it(line) }
    }
}
