package com.echo.release

import android.content.Context
import android.view.View

/** Builds pairing and trusted-PC management states. */
fun buildPairingScreen(
    context: Context,
    state: ReleaseUiState,
    onStartPairing: () -> Unit,
): View = context.verticalLayout(20).apply {
    addView(context.heading("Pairing", "Connect Echo to a trusted PC."))
    addView(context.card().apply {
        addView(context.label("ADD A PC"))
        addView(context.body(if (state.pairingActive) "Pairing window open" else "Open pairing mode from Echo Desktop."))
        addView(context.body("Pairing is time-limited and requires approval on both devices.").apply {
            setTextColor(EchoPalette.MUTED)
        })
        addView(context.primaryButton(if (state.pairingActive) "Pairing active" else "Start pairing", !state.pairingActive, onStartPairing))
    })
    addView(context.card().apply {
        addView(context.label("TRUSTED PCS"))
        addView(context.body("No trusted PCs yet"))
        addView(context.body("Trusted devices will appear here after pairing.").apply {
            setTextColor(EchoPalette.MUTED)
        })
    })
}
