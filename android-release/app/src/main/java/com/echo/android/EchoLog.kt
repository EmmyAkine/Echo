package com.echo.android

import java.util.concurrent.CopyOnWriteArrayList

object EchoLog : EchoStatusListener {
    private val listeners = CopyOnWriteArrayList<(String) -> Unit>()
    private val history = ArrayDeque<String>()
    private const val maxLines = 200

    fun addListener(listener: (String) -> Unit) {
        synchronized(this) { history.forEach(listener); listeners.add(listener) }
    }

    fun removeListener(listener: (String) -> Unit) { listeners.remove(listener) }

    override fun onStatus(line: String) {
        synchronized(this) {
            history.addLast(line)
            while (history.size > maxLines) history.removeFirst()
        }
        listeners.forEach { it(line) }
    }

    fun report(line: String) = onStatus(line)
}
