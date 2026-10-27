package com.echo.release

import android.content.Context
import android.view.View

/** Builds transfer activity without pretending to browse the PC filesystem. */
fun buildTransfersScreen(
    context: Context,
    state: ReleaseUiState,
    onSelectFile: () -> Unit,
): View = context.verticalLayout(20).apply {
    addView(context.heading("Transfers", "Send files through Echo without browsing the PC."))
    addView(context.card().apply {
        addView(context.label("SEND A FILE"))
        addView(context.body(state.selectedFileName ?: "Choose a file from this phone to begin."))
        addView(context.primaryButton("Choose file", onClick = onSelectFile))
    })
    addView(context.card().apply {
        addView(context.label("RECENT ACTIVITY"))
        addView(context.body("No recent transfers"))
        addView(context.body("Transfer progress will appear here when Echo is connected.").apply {
            setTextColor(EchoPalette.MUTED)
        })
    })
}
