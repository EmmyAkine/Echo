package com.echo.release

import android.content.Context
import android.view.View
import android.widget.Switch

/** Builds service, diagnostics, trusted-device, and about settings. */
fun buildSettingsScreen(
    context: Context,
    onPairing: () -> Unit,
    onPermissions: () -> Unit,
): View = context.verticalLayout(20).apply {
    addView(context.heading("Settings", "Control how Echo behaves on this phone."))
    addView(context.card().apply {
        addView(context.label("SERVICE"))
        addView(context.body("Echo service"))
        addView(Switch(context).apply {
            text = "Keep Echo available in the background"
            isChecked = true
            setTextColor(EchoPalette.TEXT)
        })
    })
    addView(context.card().apply {
        addView(context.label("SECURITY"))
        addView(context.outlineButton("Manage trusted PCs", onClick = onPairing))
        addView(context.outlineButton("Review permissions", onClick = onPermissions))
    })
    addView(context.card().apply {
        addView(context.label("ABOUT"))
        addView(context.body("Echo Release"))
        addView(context.body("Version 0.1.0").apply { setTextColor(EchoPalette.MUTED) })
    })
}
