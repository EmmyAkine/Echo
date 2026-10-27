package com.echo.release

import android.content.Context
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView

/** Echo's restrained dark palette from the approved phone design. */
object EchoPalette {
    val BACKGROUND = Color.rgb(17, 19, 21)
    val SURFACE = Color.rgb(29, 32, 35)
    val SURFACE_RAISED = Color.rgb(39, 43, 47)
    val BORDER = Color.rgb(67, 73, 78)
    val TEXT = Color.rgb(244, 246, 247)
    val MUTED = Color.rgb(158, 166, 172)
    val GREEN = Color.rgb(98, 232, 132)
    val BLUE = Color.rgb(72, 157, 232)
    val RED = Color.rgb(235, 108, 108)
}

fun Context.dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()

fun Context.verticalLayout(padding: Int = 0): LinearLayout = LinearLayout(this).apply {
    orientation = LinearLayout.VERTICAL
    setPadding(dp(padding), dp(padding), dp(padding), dp(padding))
}

fun Context.card(): LinearLayout = verticalLayout(16).apply {
    background = GradientDrawable().apply {
        setColor(EchoPalette.SURFACE)
        setStroke(dp(1), EchoPalette.BORDER)
        cornerRadius = dp(16).toFloat()
    }
    layoutParams = LinearLayout.LayoutParams(
        ViewGroup.LayoutParams.MATCH_PARENT,
        ViewGroup.LayoutParams.WRAP_CONTENT,
    ).apply { setMargins(0, dp(8), 0, dp(8)) }
}

fun Context.heading(title: String, subtitle: String? = null): LinearLayout = verticalLayout().apply {
    addView(TextView(context).apply {
        text = title
        textSize = 28f
        setTextColor(EchoPalette.TEXT)
        typeface = android.graphics.Typeface.DEFAULT_BOLD
    })
    subtitle?.let {
        addView(TextView(context).apply {
            text = it
            textSize = 14f
            setTextColor(EchoPalette.MUTED)
            setPadding(0, dp(4), 0, dp(12))
        })
    }
}

fun Context.label(text: String): TextView = TextView(this).apply {
    this.text = text
    textSize = 13f
    setTextColor(EchoPalette.MUTED)
}

fun Context.body(text: String): TextView = TextView(this).apply {
    this.text = text
    textSize = 16f
    setTextColor(EchoPalette.TEXT)
    setPadding(0, dp(4), 0, dp(4))
}

fun Context.primaryButton(text: String, enabled: Boolean = true, onClick: (() -> Unit)? = null): Button = Button(this).apply {
    this.text = text
    isAllCaps = false
    isEnabled = enabled
    setTextColor(EchoPalette.BACKGROUND)
    setBackgroundColor(EchoPalette.GREEN)
    minHeight = dp(48)
    onClick?.let { setOnClickListener { it() } }
}

fun Context.outlineButton(text: String, enabled: Boolean = true, onClick: (() -> Unit)? = null): Button = Button(this).apply {
    this.text = text
    isAllCaps = false
    isEnabled = enabled
    setTextColor(EchoPalette.TEXT)
    setBackgroundColor(EchoPalette.SURFACE_RAISED)
    minHeight = dp(48)
    onClick?.let { setOnClickListener { it() } }
}

fun Context.spacer(height: Int): View = View(this).apply {
    layoutParams = LinearLayout.LayoutParams(1, dp(height))
}

fun Context.navButton(screen: ReleaseScreen, selected: Boolean, onClick: () -> Unit): TextView = TextView(this).apply {
    text = screen.label
    gravity = Gravity.CENTER
    textSize = 11f
    setTextColor(if (selected) EchoPalette.GREEN else EchoPalette.MUTED)
    setPadding(dp(4), dp(12), dp(4), dp(12))
    isClickable = true
    setOnClickListener { onClick() }
}
