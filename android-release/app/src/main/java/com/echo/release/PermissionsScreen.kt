package com.echo.release

import android.content.Context
import android.view.View

/** Explains only permissions relevant to the release app's real responsibilities. */
fun buildPermissionsScreen(
    context: Context,
    onNotifications: () -> Unit,
    onBackground: () -> Unit,
): View = context.verticalLayout(20).apply {
    addView(context.heading("Permissions", "Echo asks only for access it needs."))
    addView(context.card().apply {
        addView(context.label("NOTIFICATIONS"))
        addView(context.body("Optional"))
        addView(context.body("Allow Echo to show transfer and connection updates.").apply {
            setTextColor(EchoPalette.MUTED)
        })
        addView(context.outlineButton("Review notification access", onClick = onNotifications))
    })
    addView(context.card().apply {
        addView(context.label("BACKGROUND OPERATION"))
        addView(context.body("Recommended"))
        addView(context.body("Allow Echo to remain available while the phone is idle.").apply {
            setTextColor(EchoPalette.MUTED)
        })
        addView(context.outlineButton("Review battery settings", onClick = onBackground))
    })
    addView(context.card().apply {
        addView(context.label("FILES"))
        addView(context.body("No broad storage permission required"))
        addView(context.body("Echo uses Android’s system file picker instead of browsing all phone or PC storage.").apply {
            setTextColor(EchoPalette.MUTED)
        })
    })
}
