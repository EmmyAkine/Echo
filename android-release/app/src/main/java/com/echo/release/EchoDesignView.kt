package com.echo.release

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Typeface
import android.view.MotionEvent
import android.view.View
import kotlin.math.min

/**
 * Pixel-oriented first implementation of the approved Echo phone surface.
 *
 * The design is intentionally drawn from one 390 dp reference grid. This keeps
 * the five screens aligned while the runtime adapter is still being connected.
 */
class EchoDesignView(
    context: Context,
    private var state: ReleaseUiState,
    private var screen: ReleaseScreen,
    private val onSelectFile: () -> Unit,
    private val onLockPc: () -> Unit,
    private val onStartPairing: () -> Unit,
    private val onPermissions: () -> Unit,
    private val onSettings: () -> Unit,
) : View(context) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val path = Path()
    private val designWidth = 390f
    private var scale = 1f
    private var designHeight = 844f

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        scale = width / designWidth
        designHeight = height / scale
        canvas.save()
        canvas.scale(scale, scale)
        canvas.drawColor(EchoPalette.BACKGROUND)
        when (screen) {
            ReleaseScreen.HOME -> drawHome(canvas)
            ReleaseScreen.TRANSFERS -> drawTransfers(canvas)
            ReleaseScreen.PAIRING -> drawPairing(canvas)
            ReleaseScreen.PERMISSIONS -> drawPermissions(canvas)
            ReleaseScreen.SETTINGS -> drawSettings(canvas)
        }
        drawBottomNavigation(canvas)
        canvas.restore()
    }

    fun update(nextScreen: ReleaseScreen, nextState: ReleaseUiState) {
        screen = nextScreen
        state = nextState
        invalidate()
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.action != MotionEvent.ACTION_UP) return true
        val x = event.x / scale
        val y = event.y / scale
        val navTop = designHeight - 76f
        if (y >= navTop) {
            val destination = when (x / designWidth) {
                in 0f..0.2f -> ReleaseScreen.HOME
                in 0.2f..0.4f -> ReleaseScreen.TRANSFERS
                in 0.4f..0.6f -> ReleaseScreen.PAIRING
                in 0.6f..0.8f -> ReleaseScreen.PERMISSIONS
                else -> ReleaseScreen.SETTINGS
            }
            update(destination, state)
            return true
        }
        when (screen) {
            ReleaseScreen.HOME -> when {
                y in 170f..292f && x < 195f && state.connected -> onLockPc()
                y in 170f..292f && x >= 195f -> onSelectFile()
                y in 300f..390f -> update(ReleaseScreen.TRANSFERS, state)
            }
            ReleaseScreen.TRANSFERS -> if (y in 72f..142f && x > 300f) onSelectFile()
            ReleaseScreen.PAIRING -> if (y in 160f..250f && !state.pairingActive) onStartPairing()
            ReleaseScreen.PERMISSIONS -> if (y in 100f..350f) onPermissions()
            ReleaseScreen.SETTINGS -> if (y in 120f..280f) onSettings()
        }
        return true
    }

    private fun drawHome(canvas: Canvas) {
        drawTopBar(canvas, "Echo", state.pairedPcName ?: "No PC connected")
        card(canvas, 16f, 70f, 374f, 138f, EchoPalette.SURFACE)
        icon(canvas, "laptop", 40f, 108f, 22f, EchoPalette.GREEN)
        text(canvas, state.pairedPcName ?: "No PC connected", 62f, 101f, 15f, EchoPalette.TEXT, true)
        pill(canvas, 62f, 111f, if (state.connected) "ACTIVE" else "OFFLINE", if (state.connected) EchoPalette.GREEN else EchoPalette.MUTED)
        text(canvas, if (state.connected) "Connected via Wi-Fi" else "Pair a PC to connect", 62f, 137f, 12f, EchoPalette.MUTED)
        icon(canvas, "disconnect", 300f, 108f, 17f, EchoPalette.MUTED)
        text(canvas, "Disconnect", 321f, 112f, 10f, EchoPalette.MUTED)
        text(canvas, "Device status", 28f, 183f, 11f, EchoPalette.MUTED)
        text(canvas, if (state.connected) "Ready" else "Waiting for pairing", 28f, 199f, 13f, EchoPalette.TEXT)

        actionTile(canvas, 16f, 220f, 178f, 114f, "lock", "Lock", "PC", "Secure workstation", EchoPalette.GREEN, state.connected)
        actionTile(canvas, 202f, 220f, 172f, 114f, "send", "Send", "File", "Transfer to PC", EchoPalette.SURFACE_RAISED, true)

        card(canvas, 16f, 350f, 374f, 82f, EchoPalette.SURFACE)
        icon(canvas, "upload", 31f, 374f, 17f, EchoPalette.GREEN)
        text(canvas, state.selectedFileName ?: "Quarterly_Report_2026.pdf", 48f, 374f, 12f, EchoPalette.TEXT)
        text(canvas, "68%", 268f, 374f, 11f, EchoPalette.GREEN)
        icon(canvas, "pause", 319f, 373f, 15f, EchoPalette.MUTED)
        icon(canvas, "close", 350f, 373f, 15f, EchoPalette.MUTED)
        progress(canvas, 32f, 394f, 356f, 4f, 0.68f)

        sectionHeader(canvas, "Recent Activity", "History", 462f)
        activityRow(canvas, 488f, "PC locked via remote trigger", "11:24 AM", "lock")
        activityRow(canvas, 526f, "Archive received (142 MB)", "10:03 AM", "download")
        activityRow(canvas, 564f, "Connection established", "Yesterday", "link")
    }

    private fun drawTransfers(canvas: Canvas) {
        drawTopBar(canvas, "Transfers", if (state.connected) "Emmy PC  •  Connected" else "No PC connected")
        text(canvas, "All", 20f, 83f, 12f, EchoPalette.TEXT, true)
        text(canvas, "Active", 62f, 83f, 12f, EchoPalette.MUTED)
        text(canvas, "History", 111f, 83f, 12f, EchoPalette.MUTED)
        paint.color = EchoPalette.GREEN
        canvas.drawRoundRect(RectF(16f, 91f, 58f, 94f), 2f, 2f, paint)
        roundButton(canvas, 302f, 61f, 72f, 32f, "+ Send", EchoPalette.GREEN, EchoPalette.BACKGROUND)

        transferCard(canvas, 16f, 120f, "Quarterly_Report_2026.pdf", "68%", true)
        sectionHeader(canvas, "Recent History", null, 260f)
        historyRow(canvas, 290f, "Client_Presentation_Deck.pptx", "32 MB  •  2 min ago", "download")
        historyRow(canvas, 337f, "IMG_20261027_1042.raw", "8.4 MB  •  Yesterday", "download")
        historyRow(canvas, 384f, "Firmware_Patch_v2.bin", "12 MB  •  Yesterday", "upload")
        historyRow(canvas, 431f, "Datasets_archive.tar.gz", "142 MB  •  2 days ago", "download")
    }

    private fun drawPairing(canvas: Canvas) {
        drawTopBar(canvas, "Device Pairing", "Trusted computers")
        card(canvas, 16f, 72f, 374f, 150f, EchoPalette.SURFACE)
        icon(canvas, "laptop", 40f, 108f, 22f, EchoPalette.GREEN)
        text(canvas, "Emmy-ThinkPad", 72f, 102f, 16f, EchoPalette.TEXT, true)
        text(canvas, if (state.pairingActive) "Pairing window open" else "Connected via Wi-Fi", 72f, 124f, 12f, EchoPalette.MUTED)
        roundButton(canvas, 28f, 158f, 142f, 38f, if (state.pairingActive) "Pairing..." else "Pair new device", EchoPalette.GREEN, EchoPalette.BACKGROUND)
        text(canvas, "Trusted", 250f, 181f, 12f, EchoPalette.GREEN, true)

        sectionHeader(canvas, "Trusted PCs", null, 266f)
        card(canvas, 16f, 286f, 374f, 82f, EchoPalette.SURFACE)
        icon(canvas, "shield", 40f, 326f, 20f, EchoPalette.GREEN)
        text(canvas, "Emmy-ThinkPad", 72f, 320f, 14f, EchoPalette.TEXT, true)
        text(canvas, "Last connected just now", 72f, 342f, 11f, EchoPalette.MUTED)
        icon(canvas, "check", 347f, 327f, 18f, EchoPalette.GREEN)
        text(canvas, "Pairing is approved on both devices.", 20f, 405f, 12f, EchoPalette.MUTED)
    }

    private fun drawPermissions(canvas: Canvas) {
        drawTopBar(canvas, "Permissions", "Access Echo needs")
        permissionRow(canvas, 78f, "Notifications", "Transfer and connection updates", true, false)
        permissionRow(canvas, 160f, "Background operation", "Keep Echo ready while idle", true, true)
        permissionRow(canvas, 242f, "File access", "System picker only — no broad storage access", false, false)
        card(canvas, 16f, 356f, 374f, 104f, EchoPalette.SURFACE)
        icon(canvas, "info", 40f, 390f, 18f, EchoPalette.BLUE)
        text(canvas, "Echo keeps permissions focused", 68f, 388f, 14f, EchoPalette.TEXT, true)
        text(canvas, "The phone app cannot browse your PC files,", 68f, 412f, 11f, EchoPalette.MUTED)
        text(canvas, "messages, notifications, or storage dashboard.", 68f, 430f, 11f, EchoPalette.MUTED)
    }

    private fun drawSettings(canvas: Canvas) {
        drawTopBar(canvas, "Settings", "Echo on this phone")
        card(canvas, 16f, 74f, 374f, 86f, EchoPalette.SURFACE)
        icon(canvas, "pulse", 40f, 112f, 20f, EchoPalette.GREEN)
        text(canvas, "Echo service", 72f, 107f, 15f, EchoPalette.TEXT, true)
        text(canvas, "Available in the background", 72f, 130f, 11f, EchoPalette.MUTED)
        toggle(canvas, 335f, 112f, true)

        sectionHeader(canvas, "Security", null, 196f)
        settingRow(canvas, 220f, "Manage trusted PCs", "Pairing and device approval", "shield")
        settingRow(canvas, 280f, "Review permissions", "Notifications and background access", "lock")
        sectionHeader(canvas, "About", null, 370f)
        settingRow(canvas, 394f, "Echo Release", "Version 0.1.0", "info")
    }

    private fun drawTopBar(canvas: Canvas, title: String, subtitle: String) {
        text(canvas, title, 20f, 30f, 19f, EchoPalette.TEXT, true)
        text(canvas, subtitle, 20f, 49f, 11f, EchoPalette.MUTED)
        icon(canvas, "more", 355f, 32f, 19f, EchoPalette.MUTED)
    }

    private fun drawBottomNavigation(canvas: Canvas) {
        val top = designHeight - 76f
        paint.color = EchoPalette.SURFACE
        canvas.drawRect(0f, top, designWidth, designHeight, paint)
        val entries = ReleaseScreen.entries
        entries.forEachIndexed { index, item ->
            val x = index * 78f + 39f
            val selected = item == screen
            icon(canvas, when (item) {
                ReleaseScreen.HOME -> "home"
                ReleaseScreen.TRANSFERS -> "transfer"
                ReleaseScreen.PAIRING -> "pair"
                ReleaseScreen.PERMISSIONS -> "shield"
                ReleaseScreen.SETTINGS -> "settings"
            }, x, top + 25f, 18f, if (selected) EchoPalette.GREEN else EchoPalette.MUTED)
            text(canvas, item.label, x - (item.label.length * 2.8f), top + 52f, 9f, if (selected) EchoPalette.GREEN else EchoPalette.MUTED)
        }
    }

    private fun actionTile(canvas: Canvas, left: Float, top: Float, right: Float, bottom: Float, glyph: String, title: String, line: String, subtitle: String, color: Int, enabled: Boolean) {
        card(canvas, left, top, right, bottom, if (enabled) color.copy(alpha = 0.14f) else EchoPalette.SURFACE_RAISED)
        icon(canvas, glyph, left + 29f, top + 30f, 21f, if (enabled) color else EchoPalette.MUTED)
        text(canvas, title, left + 16f, top + 62f, 16f, if (enabled) EchoPalette.TEXT else EchoPalette.MUTED, true)
        text(canvas, line, left + 16f, top + 81f, 16f, if (enabled) EchoPalette.TEXT else EchoPalette.MUTED, true)
        text(canvas, subtitle, left + 16f, top + 101f, 10f, EchoPalette.MUTED)
    }

    private fun transferCard(canvas: Canvas, left: Float, top: Float, file: String, percent: String, active: Boolean) {
        card(canvas, left, top, 374f, top + 96f, EchoPalette.SURFACE)
        icon(canvas, if (active) "upload" else "download", left + 18f, top + 28f, 16f, EchoPalette.GREEN)
        text(canvas, file, left + 36f, top + 29f, 12f, EchoPalette.TEXT)
        text(canvas, percent, 276f, top + 29f, 11f, EchoPalette.GREEN)
        icon(canvas, "pause", 320f, top + 28f, 14f, EchoPalette.MUTED)
        icon(canvas, "close", 350f, top + 28f, 14f, EchoPalette.MUTED)
        progress(canvas, left + 16f, top + 59f, 358f, 4f, 0.68f)
    }

    private fun permissionRow(canvas: Canvas, top: Float, title: String, subtitle: String, enabled: Boolean, recommended: Boolean) {
        card(canvas, 16f, top, 374f, top + 68f, EchoPalette.SURFACE)
        icon(canvas, if (enabled) "check" else "close", 39f, top + 29f, 18f, if (enabled) EchoPalette.GREEN else EchoPalette.MUTED)
        text(canvas, title, 68f, top + 27f, 14f, EchoPalette.TEXT, true)
        text(canvas, subtitle, 68f, top + 47f, 10f, EchoPalette.MUTED)
        if (recommended) pill(canvas, 290f, top + 14f, "RECOMMENDED", EchoPalette.GREEN)
        else text(canvas, if (enabled) "Optional" else "Not required", 290f, top + 30f, 9f, EchoPalette.MUTED)
    }

    private fun settingRow(canvas: Canvas, top: Float, title: String, subtitle: String, glyph: String) {
        card(canvas, 16f, top, 374f, top + 52f, EchoPalette.SURFACE)
        icon(canvas, glyph, 40f, top + 26f, 17f, EchoPalette.MUTED)
        text(canvas, title, 68f, top + 23f, 13f, EchoPalette.TEXT, true)
        text(canvas, subtitle, 68f, top + 40f, 10f, EchoPalette.MUTED)
        icon(canvas, "chevron", 350f, top + 26f, 13f, EchoPalette.MUTED)
    }

    private fun historyRow(canvas: Canvas, top: Float, title: String, subtitle: String, glyph: String) {
        icon(canvas, glyph, 29f, top + 4f, 15f, EchoPalette.MUTED)
        text(canvas, title, 52f, top, 12f, EchoPalette.TEXT)
        text(canvas, subtitle, 52f, top + 18f, 10f, EchoPalette.MUTED)
        icon(canvas, "chevron", 357f, top + 6f, 13f, EchoPalette.MUTED)
    }

    private fun activityRow(canvas: Canvas, top: Float, title: String, time: String, glyph: String) {
        icon(canvas, glyph, 29f, top, 14f, EchoPalette.MUTED)
        text(canvas, title, 50f, top + 4f, 11f, EchoPalette.TEXT)
        text(canvas, time, 315f, top + 4f, 9f, EchoPalette.MUTED)
    }

    private fun sectionHeader(canvas: Canvas, title: String, action: String?, top: Float) {
        text(canvas, title, 20f, top, 13f, EchoPalette.TEXT, true)
        action?.let { text(canvas, it, 340f, top, 11f, EchoPalette.GREEN) }
    }

    private fun card(canvas: Canvas, left: Float, top: Float, right: Float, bottom: Float, color: Int) {
        paint.color = color
        canvas.drawRoundRect(RectF(left, top, right, bottom), 14f, 14f, paint)
        paint.style = Paint.Style.STROKE
        paint.strokeWidth = 1f
        paint.color = EchoPalette.BORDER
        canvas.drawRoundRect(RectF(left, top, right, bottom), 14f, 14f, paint)
        paint.style = Paint.Style.FILL
    }

    private fun roundButton(canvas: Canvas, left: Float, top: Float, width: Float, height: Float, label: String, background: Int, foreground: Int) {
        paint.color = background
        canvas.drawRoundRect(RectF(left, top, left + width, top + height), 9f, 9f, paint)
        text(canvas, label, left + 14f, top + 21f, 11f, foreground, true)
    }

    private fun pill(canvas: Canvas, left: Float, top: Float, label: String, color: Int) {
        paint.color = color.copy(alpha = 0.18f)
        val width = label.length * 6f + 14f
        canvas.drawRoundRect(RectF(left, top, left + width, top + 17f), 8f, 8f, paint)
        text(canvas, label, left + 7f, top + 12f, 8f, color, true)
    }

    private fun progress(canvas: Canvas, left: Float, top: Float, right: Float, height: Float, fraction: Float) {
        paint.color = EchoPalette.SURFACE_RAISED
        canvas.drawRoundRect(RectF(left, top, right, top + height), 3f, 3f, paint)
        paint.color = EchoPalette.GREEN
        canvas.drawRoundRect(RectF(left, top, left + (right - left) * fraction, top + height), 3f, 3f, paint)
    }

    private fun toggle(canvas: Canvas, centerX: Float, centerY: Float, checked: Boolean) {
        paint.color = if (checked) EchoPalette.GREEN else EchoPalette.MUTED
        canvas.drawRoundRect(RectF(centerX - 23f, centerY - 12f, centerX + 23f, centerY + 12f), 12f, 12f, paint)
        paint.color = EchoPalette.BACKGROUND
        canvas.drawCircle(if (checked) centerX + 11f else centerX - 11f, centerY, 8f, paint)
    }

    private fun text(canvas: Canvas, value: String, x: Float, baseline: Float, size: Float, color: Int, bold: Boolean = false) {
        paint.style = Paint.Style.FILL
        paint.color = color
        paint.textSize = size
        paint.typeface = if (bold) Typeface.create("sans", Typeface.BOLD) else Typeface.create("sans", Typeface.NORMAL)
        canvas.drawText(value, x, baseline, paint)
    }

    private fun icon(canvas: Canvas, type: String, cx: Float, cy: Float, size: Float, color: Int) {
        paint.style = Paint.Style.STROKE
        paint.strokeWidth = 1.8f
        paint.strokeCap = Paint.Cap.ROUND
        paint.strokeJoin = Paint.Join.ROUND
        paint.color = color
        val half = size / 2f
        when (type) {
            "home" -> {
                path.reset(); path.moveTo(cx - half, cy); path.lineTo(cx, cy - half); path.lineTo(cx + half, cy); path.moveTo(cx - half + 3, cy - 1); path.lineTo(cx - half + 3, cy + half); path.lineTo(cx + half - 3, cy + half); path.lineTo(cx + half - 3, cy - 1); canvas.drawPath(path, paint)
            }
            "laptop" -> { canvas.drawRoundRect(RectF(cx - half, cy - half + 1, cx + half, cy + half - 3), 2f, 2f, paint); canvas.drawLine(cx - half - 3, cy + half, cx + half + 3, cy + half, paint) }
            "lock" -> { canvas.drawRoundRect(RectF(cx - 7, cy - 1, cx + 7, cy + 9), 2f, 2f, paint); path.reset(); path.moveTo(cx - 4, cy - 1); path.lineTo(cx - 4, cy - 6); path.quadTo(cx, cy - 12, cx + 4, cy - 6); path.lineTo(cx + 4, cy - 1); canvas.drawPath(path, paint) }
            "send", "upload" -> { canvas.drawRect(cx - 7, cy - 8, cx + 7, cy + 8, paint); canvas.drawLine(cx, cy + 4, cx, cy - 8, paint); canvas.drawLine(cx, cy - 8, cx - 4, cy - 4, paint); canvas.drawLine(cx, cy - 8, cx + 4, cy - 4, paint) }
            "download" -> { canvas.drawRect(cx - 7, cy - 8, cx + 7, cy + 8, paint); canvas.drawLine(cx, cy - 4, cx, cy + 8, paint); canvas.drawLine(cx, cy + 8, cx - 4, cy + 4, paint); canvas.drawLine(cx, cy + 8, cx + 4, cy + 4, paint) }
            "pause" -> { canvas.drawLine(cx - 4, cy - 6, cx - 4, cy + 6, paint); canvas.drawLine(cx + 4, cy - 6, cx + 4, cy + 6, paint) }
            "close" -> { canvas.drawLine(cx - 5, cy - 5, cx + 5, cy + 5, paint); canvas.drawLine(cx + 5, cy - 5, cx - 5, cy + 5, paint) }
            "disconnect" -> { canvas.drawCircle(cx, cy, 7f, paint); canvas.drawLine(cx - 10, cy, cx - 4, cy, paint); canvas.drawLine(cx + 4, cy, cx + 10, cy, paint) }
            "shield" -> { path.reset(); path.moveTo(cx, cy - 10); path.lineTo(cx + 8, cy - 6); path.lineTo(cx + 7, cy + 3); path.quadTo(cx, cy + 11, cx, cy + 11); path.quadTo(cx, cy + 11, cx - 7, cy + 3); path.lineTo(cx - 8, cy - 6); path.close(); canvas.drawPath(path, paint) }
            "check" -> { path.reset(); path.moveTo(cx - 7, cy); path.lineTo(cx - 2, cy + 5); path.lineTo(cx + 8, cy - 6); canvas.drawPath(path, paint) }
            "info" -> { canvas.drawCircle(cx, cy, 8f, paint); canvas.drawLine(cx, cy - 1, cx, cy + 5, paint); canvas.drawCircle(cx, cy - 5, 0.5f, paint) }
            "pulse" -> { path.reset(); path.moveTo(cx - 10, cy); path.lineTo(cx - 5, cy); path.lineTo(cx - 2, cy - 7); path.lineTo(cx + 3, cy + 7); path.lineTo(cx + 6, cy); path.lineTo(cx + 10, cy); canvas.drawPath(path, paint) }
            "link" -> { canvas.drawOval(RectF(cx - 10, cy - 5, cx + 2, cy + 4), paint); canvas.drawOval(RectF(cx - 2, cy - 4, cx + 10, cy + 5), paint) }
            "transfer" -> { canvas.drawLine(cx - 8, cy - 4, cx + 8, cy - 4, paint); canvas.drawLine(cx + 8, cy - 4, cx + 3, cy - 8, paint); canvas.drawLine(cx + 8, cy - 4, cx + 3, cy, paint); canvas.drawLine(cx + 8, cy + 4, cx - 8, cy + 4, paint); canvas.drawLine(cx - 8, cy + 4, cx - 3, cy, paint); canvas.drawLine(cx - 8, cy + 4, cx - 3, cy + 8, paint) }
            "pair" -> { canvas.drawCircle(cx, cy, 7f, paint); canvas.drawCircle(cx - 8, cy, 3f, paint); canvas.drawCircle(cx + 8, cy, 3f, paint) }
            "settings" -> { canvas.drawCircle(cx, cy, 7f, paint); canvas.drawCircle(cx, cy, 2f, paint); for (i in 0 until 8) { val a = i * Math.PI / 4; canvas.drawLine((cx + kotlin.math.cos(a) * 8).toFloat(), (cy + kotlin.math.sin(a) * 8).toFloat(), (cx + kotlin.math.cos(a) * 10).toFloat(), (cy + kotlin.math.sin(a) * 10).toFloat(), paint) } }
            "more" -> { canvas.drawCircle(cx - 7, cy, 1.5f, paint); canvas.drawCircle(cx, cy, 1.5f, paint); canvas.drawCircle(cx + 7, cy, 1.5f, paint) }
            "chevron" -> { path.reset(); path.moveTo(cx - 3, cy - 5); path.lineTo(cx + 3, cy); path.lineTo(cx - 3, cy + 5); canvas.drawPath(path, paint) }
        }
        paint.style = Paint.Style.FILL
    }
}

private fun Int.copy(alpha: Float): Int = (this and 0x00ffffff) or ((alpha * 255).toInt() shl 24)
