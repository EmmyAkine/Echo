package com.echo.release

import android.content.Context
import android.view.View
import android.widget.LinearLayout

/** Builds the connection-first home screen. */
fun buildHomeScreen(
    context: Context,
    state: ReleaseUiState,
    onNavigate: (ReleaseScreen) -> Unit,
    onLockPc: () -> Unit,
): View = context.verticalLayout(20).apply {
    addView(context.heading("Echo", "Your phone’s trusted companion for the PC."))

    addView(context.card().apply {
        addView(context.label("CONNECTED PC"))
        addView(context.body(state.pairedPcName ?: "No PC connected").apply {
            textSize = 20f
            typeface = android.graphics.Typeface.DEFAULT_BOLD
        })
        addView(context.body(if (state.connected) "Secure connection active" else "Pair a PC to get started").apply {
            setTextColor(if (state.connected) EchoPalette.GREEN else EchoPalette.MUTED)
        })
        addView(context.spacer(10))
        addView(context.primaryButton("Lock PC", state.connected, onLockPc))
        if (!state.connected) {
            addView(context.outlineButton("Pair a PC") { onNavigate(ReleaseScreen.PAIRING) })
        }
    })

    addView(context.card().apply {
        addView(context.label("TRANSFERS"))
        addView(context.body("No active transfers"))
        addView(context.outlineButton("View transfers") { onNavigate(ReleaseScreen.TRANSFERS) })
    })

    addView(context.card().apply {
        addView(context.label("PHONE STATUS"))
        addView(context.body("Network connection available"))
        addView(context.body("Echo service is ready"))
        addView(context.body("Storage browsing is not required").apply {
            setTextColor(EchoPalette.MUTED)
        })
    })
}
