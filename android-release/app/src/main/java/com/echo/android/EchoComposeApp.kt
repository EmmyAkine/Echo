package com.echo.android

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowForward
import androidx.compose.material.icons.automirrored.filled.HelpOutline
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.input.pointer.pointerInput
import kotlinx.coroutines.delay
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.time.Duration.Companion.milliseconds

private data class EchoPalette(
    val primary: Color,
    val background: Color,
    val surface: Color,
    val connectionCardEnd: Color,
    val surfaceHigh: Color,
    val outline: Color,
    val textPrimary: Color,
    val textMuted: Color,
    val error: Color,
)

private val DarkPalette = EchoPalette(Color(0xFF4EDEA3), Color(0xFF0D0F12), Color(0xFF15181D), Color(0xFF162322), Color(0xFF1A1D23), Color(0xFF232832), Color(0xFFE2E2E6), Color(0xFF8E96A3), Color(0xFFF87171))
private val LightPalette = EchoPalette(Color(0xFF079B70), Color(0xFFF5F7F9), Color(0xFFFFFFFF), Color(0xFFEEF2F5), Color(0xFFEEF2F5), Color(0xFFD6DDE5), Color(0xFF17202A), Color(0xFF637181), Color(0xFFC62828))
private val LocalEchoPalette = staticCompositionLocalOf { DarkPalette }
private val Primary: Color @Composable get() = LocalEchoPalette.current.primary
private val Background: Color @Composable get() = LocalEchoPalette.current.background
private val Surface: Color @Composable get() = LocalEchoPalette.current.surface
private val ConnectionCardEnd: Color @Composable get() = LocalEchoPalette.current.connectionCardEnd
private val SurfaceHigh: Color @Composable get() = LocalEchoPalette.current.surfaceHigh
private val Outline: Color @Composable get() = LocalEchoPalette.current.outline
private val TextPrimary: Color @Composable get() = LocalEchoPalette.current.textPrimary
private val TextMuted: Color @Composable get() = LocalEchoPalette.current.textMuted
private val Error: Color @Composable get() = LocalEchoPalette.current.error

@Composable
fun EchoComposeApp(
    screen: ReleaseScreen,
    state: ReleaseUiState,
    onNavigate: (ReleaseScreen) -> Unit,
    onSelectFile: () -> Unit,
    onLock: () -> Unit,
    onPermissions: () -> Unit,
    onUnavailableAction: () -> Unit = {},
    onRequestNotifications: () -> Unit = {},
    onNotificationAccessSettings: () -> Unit = {},
    onFileAccess: () -> Unit = {},
    onBatterySettings: () -> Unit = {},
    onClipboardSyncChanged: (Boolean) -> Unit = {},
    onSmsChanged: (Boolean) -> Unit = {},
    onCallLogAccess: () -> Unit = {},
    onStartService: () -> Unit = {},
    onStopEcho: () -> Unit = {},
    onStartPairing: () -> Unit = {},
    onScanQr: () -> Unit = {},
    onAcceptPairing: () -> Unit = {},
    onConfirmPairing: () -> Unit = {},
    onRejectPairing: () -> Unit = {},
    onForgetTrustedPc: (TrustedPc) -> Unit = {},
    onAutoStartChanged: (Boolean) -> Unit = {},
    onDarkModeChanged: (Boolean) -> Unit = {},
    onClearTransferHistory: () -> Unit = {},
    onOpenReceivedFile: (ReceivedFile) -> Unit = {},
    onOpenReceivedFileLocation: (ReceivedFile) -> Unit = {},
    onShareReceivedFile: (ReceivedFile) -> Unit = {},
    onPrivacyPolicy: () -> Unit = {},
) {
    val palette = if (state.darkMode) DarkPalette else LightPalette
    CompositionLocalProvider(LocalEchoPalette provides palette) {
        MaterialTheme(colorScheme = if (state.darkMode) darkColorScheme(primary = palette.primary, background = palette.background, surface = palette.surface) else lightColorScheme(primary = palette.primary, background = palette.background, surface = palette.surface)) {
            Scaffold(
                containerColor = Background,
                bottomBar = { BottomNav(screen, onNavigate) },
            ) { padding ->
                ScreenPage(
                    modifier = Modifier.padding(padding),
                    onSwipe = { direction ->
                        val currentIndex = ReleaseScreen.entries.indexOf(screen)
                        val targetIndex = (currentIndex + direction).coerceIn(0, ReleaseScreen.entries.lastIndex)
                        if (targetIndex != currentIndex) onNavigate(ReleaseScreen.entries[targetIndex])
                    },
                ) {
                    AnimatedContent(
                        targetState = screen,
                        transitionSpec = {
                            val direction = if (ReleaseScreen.entries.indexOf(targetState) >= ReleaseScreen.entries.indexOf(initialState)) 1 else -1
                            (slideInHorizontally { width -> width * direction } + fadeIn()) togetherWith
                                (slideOutHorizontally { width -> -width * direction } + fadeOut())
                        },
                        label = "tab transition",
                    ) { destination ->
                        Column(
                            Modifier.fillMaxWidth(),
                            verticalArrangement = Arrangement.spacedBy(20.dp),
                        ) {
                            when (destination) {
                                ReleaseScreen.HOME -> Home(state, onSelectFile, onLock, onUnavailableAction, onNavigate, onStartService, onStopEcho, onOpenReceivedFile, onOpenReceivedFileLocation, onShareReceivedFile)
                                ReleaseScreen.TRANSFERS -> Transfers(state, onSelectFile, onUnavailableAction, onClearTransferHistory, onOpenReceivedFile, onOpenReceivedFileLocation, onShareReceivedFile)
                                ReleaseScreen.PAIRING -> Pairing(state, onStartPairing, onScanQr, onAcceptPairing, onConfirmPairing, onRejectPairing, onForgetTrustedPc)
                                ReleaseScreen.PERMISSIONS -> Permissions(state, onPermissions, onRequestNotifications, onNotificationAccessSettings, onFileAccess, onBatterySettings, onClipboardSyncChanged, onSmsChanged, onCallLogAccess)
                                ReleaseScreen.SETTINGS -> Settings(state, onAutoStartChanged, onDarkModeChanged, onManageTrustedPcs = { onNavigate(ReleaseScreen.PAIRING) }, onPrivacyPolicy)
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ScreenPage(modifier: Modifier, onSwipe: (Int) -> Unit, content: @Composable ColumnScope.() -> Unit) {
    Box(
        modifier
            .fillMaxSize()
            .pointerInput(onSwipe) {
                var dragDistance = 0f
                detectHorizontalDragGestures(
                    onDragStart = { dragDistance = 0f },
                    onHorizontalDrag = { change, dragAmount ->
                        dragDistance += dragAmount
                        change.consume()
                    },
                    onDragEnd = {
                        if (abs(dragDistance) >= 80f) onSwipe(if (dragDistance < 0f) 1 else -1)
                    },
                )
            },
        contentAlignment = Alignment.TopCenter,
    ) {
        Column(
            Modifier.fillMaxWidth().widthIn(max = 480.dp).verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp, vertical = 18.dp),
            verticalArrangement = Arrangement.spacedBy(20.dp),
            content = content,
        )
    }
}

@Composable
private fun BottomNav(selected: ReleaseScreen, onNavigate: (ReleaseScreen) -> Unit) {
    Column(Modifier.fillMaxWidth().background(Background).navigationBarsPadding()) {
        HorizontalDivider(color = Outline)
        Row(Modifier.fillMaxWidth().height(63.dp).padding(horizontal = 4.dp)) {
            ReleaseScreen.entries.forEach { destination ->
                val isSelected = selected == destination
                Column(
                    Modifier.weight(1f).fillMaxHeight().clickable { onNavigate(destination) },
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.Center,
                ) {
                    Icon(destination.icon(), null, modifier = Modifier.size(22.dp), tint = if (isSelected) Primary else TextMuted)
                    Text(if (destination == ReleaseScreen.PERMISSIONS) "Access" else destination.label, color = if (isSelected) Primary else TextMuted, fontSize = 10.sp, fontWeight = if (isSelected) FontWeight.Medium else FontWeight.Normal, modifier = Modifier.padding(top = 3.dp))
                }
            }
        }
    }
}

@Composable
private fun Home(state: ReleaseUiState, onSelectFile: () -> Unit, onLock: () -> Unit, onUnavailableAction: () -> Unit, onNavigate: (ReleaseScreen) -> Unit, onStartService: () -> Unit, onStopEcho: () -> Unit, onOpenReceivedFile: (ReceivedFile) -> Unit, onOpenReceivedFileLocation: (ReceivedFile) -> Unit, onShareReceivedFile: (ReceivedFile) -> Unit) {
    var showConnectionInfo by remember { mutableStateOf(false) }
    var selectedHistoryFile by remember { mutableStateOf<ReceivedFile?>(null) }
    AppHeader(connectedPcLabel(state), statusColor = if (state.connected) Primary else TextMuted, onInfo = { showConnectionInfo = true }, onManage = { onNavigate(ReleaseScreen.SETTINGS) })
    ConnectionCard(state, onAction = { if (!state.serviceRunning) onStartService() else onStopEcho() })
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        ActionTile(Modifier.weight(1f), Icons.Default.Lock, "Lock PC", "Secure workstation", true, onClick = { if (state.connected) onLock() else onUnavailableAction() })
        ActionTile(Modifier.weight(1f), Icons.Default.UploadFile, "Send File", "Transfer to PC", false, onClick = { if (state.connected) onSelectFile() else onUnavailableAction() })
    }
    state.selectedFileName?.let { TransferCard(it, state.transferProgress, state.transferActive, compact = true) }
    Row(Modifier.fillMaxWidth().padding(horizontal = 2.dp), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) { Text("Recent Activity", color = TextMuted, fontSize = 12.sp); Text("History", color = Primary, fontSize = 11.sp, modifier = Modifier.clickable { onNavigate(ReleaseScreen.TRANSFERS) }) }
    SurfaceCard {
        if (state.transferHistory.isEmpty()) {
            Text("No recent activity", color = TextMuted, fontSize = 12.sp, modifier = Modifier.padding(16.dp))
        } else {
            Column(Modifier.padding(horizontal = 16.dp)) { state.transferHistory.take(3).forEach { ReceivedFileRow(it) { selectedHistoryFile = it } } }
        }
    }
    if (showConnectionInfo) {
        AlertDialog(
            onDismissRequest = { showConnectionInfo = false },
            title = { Text("Connection details") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(connectedPcLabel(state), fontWeight = FontWeight.SemiBold)
                    Text(if (state.connected) "Connected over local Wi-Fi" else "No active connection", color = TextMuted)
                    Text(if (state.connected) "Echo is ready for remote controls and file transfers." else "Connect a trusted PC to enable remote controls and transfers.", color = TextMuted)
                }
            },
            confirmButton = { TextButton(onClick = { showConnectionInfo = false }) { Text("Done") } },
        )
    }
    selectedHistoryFile?.let { file ->
        ReceivedFileActionsSheet(
            file = file,
            onDismiss = { selectedHistoryFile = null },
            onOpen = { onOpenReceivedFile(file); selectedHistoryFile = null },
            onOpenLocation = { onOpenReceivedFileLocation(file); selectedHistoryFile = null },
            onShare = { onShareReceivedFile(file); selectedHistoryFile = null },
        )
    }
}

@Composable
private fun ConnectionCard(state: ReleaseUiState, onAction: () -> Unit) {
    val shape = RoundedCornerShape(28.dp)
    Column(
        Modifier.fillMaxWidth().clip(shape)
            .background(Brush.horizontalGradient(listOf(Surface, ConnectionCardEnd)))
            .border(1.dp, Outline, shape)
            .padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            IconBox(Icons.Default.LaptopMac, filled = false)
            Column(Modifier.weight(1f).padding(start = 14.dp)) {
                OneShotOverflowText(state.pairedPcName ?: if (state.connected) "Connected PC" else "No PC connected", Modifier.fillMaxWidth(), TextPrimary, MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold))
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 6.dp)) { Dot(if (state.connected) Primary else TextMuted); Text(if (state.connected) "Connected" else "Disconnected", color = if (state.connected) Primary else TextMuted, fontSize = 13.sp, modifier = Modifier.padding(start = 7.dp)) }
            }
            OutlinedButton(onClick = onAction, contentPadding = PaddingValues(horizontal = 12.dp), modifier = Modifier.height(38.dp)) { Icon(if (!state.serviceRunning) Icons.Default.PlayArrow else Icons.Default.Stop, null, Modifier.size(17.dp)); Spacer(Modifier.width(5.dp)); Text(if (!state.serviceRunning) "Start Echo" else "Stop Echo", fontSize = 12.sp) }
        }
        Row(
            Modifier.fillMaxWidth().background(SurfaceHigh.copy(alpha = .7f), RoundedCornerShape(22.dp)).padding(horizontal = 14.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Icon(Icons.Default.Wifi, null, tint = if (state.pcWifiConnected) Primary else TextMuted, modifier = Modifier.size(19.dp))
            Text(
                state.pcWifiLinkMbps?.let { "Wi-Fi ${it} Mbps" }
                    ?: if (state.pcWifiConnected) "Local Wi-Fi" else "Wi-Fi unavailable",
                color = TextPrimary,
                fontSize = 12.sp,
            )
            Text("•", color = TextMuted)
            if (state.pcBatteryLevel != null) {
                Icon(Icons.Default.BatteryStd, null, tint = TextMuted, modifier = Modifier.size(16.dp))
                Text("${state.pcBatteryLevel}%", color = TextMuted, fontSize = 12.sp)
                Text("•", color = TextMuted)
            }
            Text(if (state.pcOnAcPower) "AC Power" else if (state.connected) "Link active" else "Link unavailable", color = TextMuted, fontSize = 12.sp)
        }
    }
}

@Composable
private fun OneShotOverflowText(text: String, modifier: Modifier = Modifier, color: Color, style: TextStyle) {
    var textWidth by remember(text) { mutableIntStateOf(0) }
    var availableWidth by remember { mutableIntStateOf(0) }
    val offset = remember(text) { Animatable(0f) }
    val density = LocalDensity.current
    Box(
        modifier.clipToBounds().onSizeChanged { availableWidth = it.width },
    ) {
        LaunchedEffect(text, textWidth, availableWidth) {
            offset.snapTo(0f)
            if (textWidth > availableWidth) {
                delay(650.milliseconds)
                offset.animateTo(-(textWidth - availableWidth + with(density) { 8.dp.toPx() }), tween(1100))
            }
        }
        Text(text, color = color, style = style, maxLines = 1, softWrap = false, overflow = TextOverflow.Clip, modifier = Modifier.offset { IntOffset(offset.value.roundToInt(), 0) }.onSizeChanged { textWidth = it.width })
    }
}

@Composable
private fun AppHeader(subtitle: String?, statusColor: Color = Primary, onInfo: () -> Unit = {}, onManage: () -> Unit = {}) {
    Row(Modifier.fillMaxWidth().padding(bottom = 2.dp), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
        Column {
            Text("Echo", color = TextPrimary, fontSize = 21.sp, fontWeight = FontWeight.SemiBold)
            if (subtitle != null) Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 4.dp)) { Dot(statusColor); Text(subtitle, color = TextMuted, fontSize = 11.sp, modifier = Modifier.padding(start = 6.dp)) }
        }
        Row { IconButton(onClick = onInfo) { Icon(Icons.Default.Info, "Connection details", tint = TextMuted) }; IconButton(onClick = onManage) { Icon(Icons.Default.Settings, "Open settings", tint = TextMuted) } }
    }
}

@Composable
private fun PageHeader(title: String, subtitle: String, statusColor: Color = Primary, action: (@Composable () -> Unit)? = null) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
        Column { Text(title, fontSize = 22.sp, fontWeight = FontWeight.SemiBold); Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 4.dp)) { Dot(statusColor); Text(subtitle, color = TextMuted, fontSize = 11.sp, modifier = Modifier.padding(start = 6.dp)) } }
        action?.invoke()
    }
}

@Composable
private fun SurfaceCard(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Column(modifier.fillMaxWidth().background(Surface, RoundedCornerShape(16.dp)).border(1.dp, Outline, RoundedCornerShape(16.dp)), content = content)
}

@Composable
private fun IconBox(icon: ImageVector, filled: Boolean = true) {
    Box(Modifier.size(42.dp).background(if (filled) Primary else SurfaceHigh, RoundedCornerShape(12.dp)).border(1.dp, if (filled) Primary else Outline, RoundedCornerShape(12.dp)), contentAlignment = Alignment.Center) { Icon(icon, null, modifier = Modifier.size(22.dp), tint = if (filled) Background else Primary) }
}

@Composable
private fun StatusPill(text: String) { Text(text, color = Primary, fontSize = 9.sp, fontWeight = FontWeight.Medium, maxLines = 1, modifier = Modifier.widthIn(min = 48.dp).background(Primary.copy(alpha = .1f), RoundedCornerShape(4.dp)).border(1.dp, Primary.copy(alpha = .2f), RoundedCornerShape(4.dp)).padding(horizontal = 6.dp, vertical = 2.dp)) }
@Composable
private fun Dot(color: Color) { Box(Modifier.size(6.dp).background(color, RoundedCornerShape(50))) }

@Composable
private fun ActionTile(modifier: Modifier, icon: ImageVector, title: String, subtitle: String, primary: Boolean, onClick: () -> Unit) {
    Column(modifier.clickable(onClick = onClick).background(if (primary) Primary.copy(alpha = .12f) else Surface, RoundedCornerShape(16.dp)).border(1.dp, if (primary) Primary.copy(alpha = .3f) else Outline, RoundedCornerShape(16.dp)).padding(16.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) { IconBox(icon, primary); Icon(if (primary) Icons.Default.ChevronRight else Icons.Default.Add, null, modifier = Modifier.size(19.dp), tint = TextMuted) }
        Column { Text(title, fontWeight = FontWeight.SemiBold, fontSize = 15.sp); Text(subtitle, color = TextMuted, fontSize = 11.sp, modifier = Modifier.padding(top = 3.dp)) }
    }
}

@Composable
private fun TransferCard(file: String, progress: Int, active: Boolean, compact: Boolean = false) {
    SurfaceCard { Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(9.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) { Icon(if (active) Icons.Default.ArrowUpward else Icons.Default.CheckCircle, null, modifier = Modifier.size(19.dp), tint = Primary); Column(Modifier.weight(1f).padding(horizontal = 10.dp)) { Text(file, fontSize = 12.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis); Text(if (active) "$progress%" else "Complete", color = if (active) Primary else TextMuted, fontSize = 11.sp) } }
        LinearProgressIndicator(progress = { progress / 100f }, modifier = Modifier.fillMaxWidth().height(4.dp), color = Primary, trackColor = SurfaceHigh)
        if (!compact && active) Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) { Text("$progress%", color = Primary, fontSize = 11.sp); Text("Transferring", color = TextMuted, fontSize = 11.sp) }
    } }
}

private fun connectedPcLabel(state: ReleaseUiState): String =
    state.pairedPcName ?: if (state.connected) "Connected PC" else "No PC paired"

private fun formatFileSize(sizeBytes: Long): String = when {
    sizeBytes < 1_024L -> "$sizeBytes B"
    sizeBytes < 1_024L * 1_024L -> "${sizeBytes / 1_024L} KB"
    else -> String.format("%.1f MB", sizeBytes / (1_024f * 1_024f))
}

@Composable
private fun ReceivedFileRow(file: ReceivedFile, onMore: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Default.InsertDriveFile, contentDescription = null, tint = TextMuted, modifier = Modifier.size(24.dp))
        Column(Modifier.weight(1f).padding(start = 12.dp)) {
            Text(file.displayName, color = TextPrimary, fontSize = 13.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text("Received • ${formatFileSize(file.sizeBytes)}", color = TextMuted, fontSize = 10.sp, modifier = Modifier.padding(top = 2.dp))
        }
        IconButton(onClick = onMore, modifier = Modifier.size(34.dp)) {
            Icon(Icons.Default.MoreVert, contentDescription = "File options", tint = TextMuted, modifier = Modifier.size(20.dp))
        }
    }
}

@Composable
@OptIn(ExperimentalMaterial3Api::class)
private fun ReceivedFileActionsSheet(file: ReceivedFile, onDismiss: () -> Unit, onOpen: () -> Unit, onOpenLocation: () -> Unit, onShare: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss, containerColor = Surface, contentColor = TextPrimary) {
        Column(Modifier.fillMaxWidth().padding(bottom = 20.dp)) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Default.InsertDriveFile, contentDescription = null, tint = TextMuted, modifier = Modifier.size(30.dp))
                Column(Modifier.padding(start = 14.dp)) {
                    Text(file.displayName, fontSize = 16.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text("Received • ${formatFileSize(file.sizeBytes)}", color = TextMuted, fontSize = 12.sp, modifier = Modifier.padding(top = 3.dp))
                }
            }
            HorizontalDivider(color = Outline)
            ListItem(
                headlineContent = { Text("Open") },
                leadingContent = { Icon(Icons.Default.OpenInNew, contentDescription = null) },
                modifier = Modifier.clickable(onClick = onOpen),
            )
            ListItem(
                headlineContent = { Text("Open file location") },
                leadingContent = { Icon(Icons.Default.FolderOpen, contentDescription = null) },
                modifier = Modifier.clickable(onClick = onOpenLocation),
            )
            ListItem(
                headlineContent = { Text("Share") },
                leadingContent = { Icon(Icons.Default.Share, contentDescription = null) },
                modifier = Modifier.clickable(onClick = onShare),
            )
        }
    }
}

@Composable
private fun Transfers(state: ReleaseUiState, onSelectFile: () -> Unit, onUnavailableAction: () -> Unit, onClearTransferHistory: () -> Unit, onOpenReceivedFile: (ReceivedFile) -> Unit, onOpenReceivedFileLocation: (ReceivedFile) -> Unit, onShareReceivedFile: (ReceivedFile) -> Unit) {
    var selectedTab by remember { mutableStateOf("All") }
    var selectedHistoryFile by remember { mutableStateOf<ReceivedFile?>(null) }
    PageHeader("Transfers", "${connectedPcLabel(state)}  •  ${if (state.connected) "Connected" else "Disconnected"}", statusColor = if (state.connected) Primary else TextMuted) { Button(onClick = { if (state.connected) onSelectFile() else onUnavailableAction() }, contentPadding = PaddingValues(horizontal = 14.dp), modifier = Modifier.height(34.dp)) { Icon(Icons.Default.Add, null, Modifier.size(15.dp)); Spacer(Modifier.width(4.dp)); Text("Send", fontSize = 12.sp) } }
    Row(Modifier.fillMaxWidth().padding(bottom = 8.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        listOf("All", "Active", "History").forEach { tab ->
            Text(tab, color = if (selectedTab == tab) TextPrimary else TextMuted, modifier = Modifier.clickable { selectedTab = tab }.background(if (selectedTab == tab) Surface else Color.Transparent, RoundedCornerShape(6.dp)).padding(horizontal = 12.dp, vertical = 7.dp), fontSize = 13.sp)
        }
    }
    HorizontalDivider(color = Outline)
    if (selectedTab != "History") {
        Text("ACTIVE TRANSFERS", color = TextMuted, fontSize = 11.sp, fontWeight = FontWeight.Medium)
        if (state.selectedFileName != null && (selectedTab == "All" || state.transferActive)) TransferCard(state.selectedFileName, state.transferProgress, state.transferActive)
        else SurfaceCard { Text("No active transfers", color = TextMuted, fontSize = 12.sp, modifier = Modifier.padding(16.dp)) }
    }
    if (selectedTab != "Active") {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) { Text("RECENT HISTORY", color = TextMuted, fontSize = 11.sp, fontWeight = FontWeight.Medium); TextButton(onClick = onClearTransferHistory, contentPadding = PaddingValues(0.dp)) { Text("Clear", color = if (state.transferHistory.isEmpty()) TextMuted else Primary, fontSize = 11.sp) } }
        SurfaceCard {
            if (state.transferHistory.isEmpty()) {
                Text("No received files yet", color = TextMuted, fontSize = 12.sp, modifier = Modifier.padding(16.dp))
            } else {
                Column(Modifier.padding(horizontal = 16.dp)) { state.transferHistory.take(5).forEach { ReceivedFileRow(it) { selectedHistoryFile = it } } }
            }
        }
    }
    Text("Tip: Send files anytime using the Android Share menu.", color = TextMuted.copy(alpha = .65f), fontSize = 11.sp, modifier = Modifier.fillMaxWidth().padding(top = 12.dp), textAlign = androidx.compose.ui.text.style.TextAlign.Center)
    selectedHistoryFile?.let { file ->
        ReceivedFileActionsSheet(
            file = file,
            onDismiss = { selectedHistoryFile = null },
            onOpen = { onOpenReceivedFile(file); selectedHistoryFile = null },
            onOpenLocation = { onOpenReceivedFileLocation(file); selectedHistoryFile = null },
            onShare = { onShareReceivedFile(file); selectedHistoryFile = null },
        )
    }
}

@Composable
private fun Pairing(state: ReleaseUiState, onStartPairing: () -> Unit, onScanQr: () -> Unit, onAcceptPairing: () -> Unit, onConfirmPairing: () -> Unit, onRejectPairing: () -> Unit, onForgetTrustedPc: (TrustedPc) -> Unit) {
    var helpOpen by remember { mutableStateOf(false) }
    PageHeader("Manage Trusted PCs", connectedPcLabel(state), statusColor = if (state.connected) Primary else TextMuted) {
        IconButton(onClick = { helpOpen = true }) { Icon(Icons.AutoMirrored.Filled.HelpOutline, contentDescription = "Pairing help", tint = TextMuted) }
    }
    when {
        state.pairingActive && state.pairingConfirmationOpen -> PairingConfirmationCard(state, onScanQr, onConfirmPairing, onRejectPairing)
        state.pairingActive -> FoundPcCard(state, onScanQr, onAcceptPairing, onRejectPairing)
        state.pairingModeOpen -> ScanningCard(state.pairingScanCycle, state.qrPairingTargetFingerprint != null, onStartPairing, onScanQr)
        else -> DiscoveryIdleCard(state.qrPairingTargetFingerprint != null, onStartPairing, onScanQr)
    }
    Row(Modifier.fillMaxWidth().padding(horizontal = 2.dp), horizontalArrangement = Arrangement.SpaceBetween) { Text("TRUSTED DEVICES", color = TextMuted, fontSize = 11.sp, fontWeight = FontWeight.Bold) }
    if (state.trustedPcs.isEmpty()) SurfaceCard {
        Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 28.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            Box(Modifier.size(42.dp).background(SurfaceHigh, RoundedCornerShape(12.dp)).border(1.dp, Outline, RoundedCornerShape(12.dp)), contentAlignment = Alignment.Center) {
                Icon(Icons.Default.DesktopWindows, contentDescription = null, tint = TextMuted, modifier = Modifier.size(22.dp))
            }
            Text("No trusted PCs yet", fontSize = 14.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(top = 14.dp))
            Text("Trusted computers will appear here", color = TextMuted, fontSize = 12.sp, modifier = Modifier.padding(top = 6.dp))
        }
    }
    else state.trustedPcs.forEach { pc -> TrustedDevice(pc, pc.displayName == state.pairedPcName && state.connected, onForgetTrustedPc) }
    Text("🔒  Direct peer-to-peer", color = TextMuted, fontSize = 11.sp, modifier = Modifier.fillMaxWidth(), textAlign = androidx.compose.ui.text.style.TextAlign.Center)
    if (helpOpen) {
        AlertDialog(
            onDismissRequest = { helpOpen = false },
            title = { Text("Pairing help") },
            text = { Text("Keep Echo Desktop open on the same Wi-Fi, then scan for nearby PCs. Select a discovered PC, compare the six-digit code on both devices, and confirm only when the codes match. QR pairing narrows discovery to the PC encoded by the scanned code.") },
            confirmButton = { TextButton(onClick = { helpOpen = false }) { Text("Got it") } },
        )
    }
}

@Composable
private fun PairingTabs(qrSelected: Boolean, onScanQr: () -> Unit) {
    Row(Modifier.fillMaxWidth().height(48.dp).background(Background, RoundedCornerShape(12.dp)).border(1.dp, Outline, RoundedCornerShape(12.dp)).padding(4.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Box(
            Modifier.weight(1f).fillMaxHeight().clip(RoundedCornerShape(9.dp)).background(if (!qrSelected) SurfaceHigh else Color.Transparent),
            contentAlignment = Alignment.Center,
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(7.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Default.Wifi, null, tint = if (!qrSelected) Primary else TextMuted, modifier = Modifier.size(16.dp))
                Text("Scan Network", color = if (!qrSelected) TextPrimary else TextMuted, fontSize = 12.sp, fontWeight = if (!qrSelected) FontWeight.Medium else FontWeight.Normal)
            }
        }
        Box(
            Modifier.weight(1f).fillMaxHeight().clip(RoundedCornerShape(9.dp)).background(if (qrSelected) SurfaceHigh else Color.Transparent).clickable(onClick = onScanQr),
            contentAlignment = Alignment.Center,
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(7.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Default.QrCodeScanner, null, tint = if (qrSelected) Primary else TextMuted, modifier = Modifier.size(16.dp))
                Text("Scan QR", color = if (qrSelected) TextPrimary else TextMuted, fontSize = 12.sp, fontWeight = if (qrSelected) FontWeight.Medium else FontWeight.Normal)
            }
        }
    }
}

@Composable
private fun DiscoveryIdleCard(qrSelected: Boolean, onStartPairing: () -> Unit, onScanQr: () -> Unit) {
    SurfaceCard { Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        CardTitle("NEW CONNECTION", "Add New PC", Icons.Default.LaptopMac, Primary)
        PairingTabs(qrSelected, onScanQr)
        SurfaceCard(Modifier.background(Background, RoundedCornerShape(12.dp))) { Row(Modifier.padding(14.dp), verticalAlignment = Alignment.Top) { Icon(Icons.Default.Info, null, tint = Primary, modifier = Modifier.size(20.dp)); Column(Modifier.padding(start = 10.dp)) { Text("How discovery works", fontSize = 12.sp, fontWeight = FontWeight.SemiBold); Text("Ensure Echo Desktop is running on the same Wi-Fi. Scan listens for nearby peers without cloud relays.", color = TextMuted, fontSize = 11.sp, lineHeight = 16.sp, modifier = Modifier.padding(top = 4.dp)) } } }
        Button(onStartPairing, Modifier.fillMaxWidth().height(48.dp)) { Icon(Icons.Default.Search, null, Modifier.size(18.dp)); Spacer(Modifier.width(8.dp)); Text("Scan for Nearby PCs") }
    } }
}

@Composable
private fun ScanningCard(scanCycle: Int, qrSelected: Boolean, onStartPairing: () -> Unit, onScanQr: () -> Unit) {
    var scanExpired by remember { mutableStateOf(false) }
    LaunchedEffect(scanCycle) {
        scanExpired = false
        delay(120_000.milliseconds)
        scanExpired = true
    }
    SurfaceCard(Modifier.border(1.dp, Primary.copy(alpha = .35f), RoundedCornerShape(16.dp))) { Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        CardTitle("SCANNING ACTIVE", "Add New PC", Icons.Default.Sync, Primary)
        PairingTabs(qrSelected, onScanQr)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) { Row(verticalAlignment = Alignment.CenterVertically) { Dot(Primary); Text("Listening on local Wi-Fi…", color = TextMuted, fontSize = 11.sp, modifier = Modifier.padding(start = 8.dp)) }; Text("Scanning", color = Primary, fontSize = 11.sp) }
        SurfaceCard { Column(Modifier.padding(18.dp), horizontalAlignment = Alignment.CenterHorizontally) { CircularProgressIndicator(color = Primary, modifier = Modifier.size(30.dp), strokeWidth = 2.dp); Text("Searching for Echo Desktop", fontSize = 13.sp, fontWeight = FontWeight.Medium, modifier = Modifier.padding(top = 12.dp)); Text("Found devices will appear here", color = TextMuted, fontSize = 11.sp, modifier = Modifier.padding(top = 4.dp)) } }
        if (scanExpired) OutlinedButton(onClick = onStartPairing, Modifier.fillMaxWidth()) { Text("Keep scanning") }
    } }
}

@Composable
private fun FoundPcCard(state: ReleaseUiState, onScanQr: () -> Unit, onAcceptPairing: () -> Unit, onRejectPairing: () -> Unit) {
    SurfaceCard(Modifier.border(1.dp, Primary.copy(alpha = .35f), RoundedCornerShape(16.dp))) { Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        CardTitle("DEVICE FOUND", "Add New PC", Icons.Default.LaptopMac, Primary)
        PairingTabs(state.qrPairingTargetFingerprint != null, onScanQr)
        Row(Modifier.fillMaxWidth().background(Background, RoundedCornerShape(12.dp)).border(1.dp, Primary.copy(alpha = .4f), RoundedCornerShape(12.dp)).padding(14.dp), verticalAlignment = Alignment.CenterVertically) { IconBox(Icons.Default.Computer, false); Column(Modifier.weight(1f).padding(start = 12.dp)) { Text(state.pairedPcName ?: "New PC", fontSize = 14.sp, fontWeight = FontWeight.SemiBold); Text("Nearby  •  Connection request", color = TextMuted, fontSize = 11.sp, modifier = Modifier.padding(top = 4.dp)) }; Button(onAcceptPairing, contentPadding = PaddingValues(horizontal = 12.dp), modifier = Modifier.height(36.dp)) { Text("Accept", fontSize = 12.sp); Icon(Icons.AutoMirrored.Filled.ArrowForward, null, Modifier.size(15.dp).padding(start = 3.dp)) } }
        Text("Accept to review the secure six-digit verification code before trusting this PC.", color = TextMuted, fontSize = 11.sp, modifier = Modifier.fillMaxWidth(), textAlign = androidx.compose.ui.text.style.TextAlign.Center)
        TextButton(onClick = onRejectPairing, modifier = Modifier.align(Alignment.CenterHorizontally)) { Text("Reject request", color = Error, fontSize = 11.sp) }
    } }
}

@Composable
private fun PairingConfirmationCard(state: ReleaseUiState, onScanQr: () -> Unit, onConfirmPairing: () -> Unit, onRejectPairing: () -> Unit) {
    SurfaceCard { Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        CardTitle("SECURITY CHECK", "Add New PC", Icons.Default.VerifiedUser, Color(0xFFFFC857), state.pairedPcName ?: "Target PC")
        PairingTabs(state.qrPairingTargetFingerprint != null, onScanQr)
        SurfaceCard { Column(Modifier.padding(16.dp), horizontalAlignment = Alignment.CenterHorizontally) { Text("COMPARE PAIRING DIGITS", color = TextMuted, fontSize = 11.sp, fontWeight = FontWeight.Bold); Text("Verify this code matches Echo Desktop.", color = TextMuted, fontSize = 11.sp, modifier = Modifier.padding(top = 6.dp)); Text(formatPairingCode(state.pairingCode), color = Primary, fontSize = 27.sp, fontWeight = FontWeight.Bold, letterSpacing = 4.sp, modifier = Modifier.padding(vertical = 14.dp)); Row(verticalAlignment = Alignment.CenterVertically) { Icon(Icons.Default.Lock, null, tint = Primary, modifier = Modifier.size(14.dp)); Text("Direct P2P encrypted session", color = TextMuted, fontSize = 11.sp, modifier = Modifier.padding(start = 5.dp)) } } }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) { OutlinedButton(onRejectPairing, Modifier.weight(1f).height(46.dp)) { Icon(Icons.Default.Close, null, modifier = Modifier.size(17.dp), tint = Error); Spacer(Modifier.width(5.dp)); Text("Reject", fontSize = 12.sp) }; Button(onConfirmPairing, Modifier.weight(1f).height(46.dp)) { Icon(Icons.Default.Check, null, modifier = Modifier.size(17.dp)); Spacer(Modifier.width(5.dp)); Text("Confirm & Trust", fontSize = 12.sp) } }
    } }
}

@Composable
private fun CardTitle(label: String, title: String, icon: ImageVector, tint: Color, target: String? = null) { Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) { Column { Text(label, color = tint, fontSize = 10.sp, fontWeight = FontWeight.Bold); Text(title, fontSize = 17.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(top = 3.dp)); target?.let { Text(it, color = TextMuted, fontSize = 11.sp, modifier = Modifier.padding(top = 3.dp)) } }; IconBox(icon, false) } }
private fun formatPairingCode(code: String?): String = code?.let { if (it.length == 6) "${it.take(3)} · ${it.drop(3)}" else it } ?: "— — — · — — —"

@Composable
private fun TrustedDevice(pc: TrustedPc, active: Boolean, onForget: (TrustedPc) -> Unit) { SurfaceCard { Row(Modifier.padding(14.dp), verticalAlignment = Alignment.CenterVertically) { IconBox(if (active) Icons.Default.DesktopWindows else Icons.Default.Computer, false); Column(Modifier.weight(1f).padding(start = 12.dp)) { Row(verticalAlignment = Alignment.CenterVertically) { Text(pc.displayName, fontSize = 12.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis); Text(if (active) "  • Active" else "  • Trusted", color = if (active) Primary else TextMuted, fontSize = 10.sp) }; Text("Fingerprint ${pc.fingerprint.take(12)}…", color = TextMuted, fontSize = 11.sp, modifier = Modifier.padding(top = 4.dp)) }; IconButton({ onForget(pc) }) { Icon(Icons.Default.DeleteOutline, null, tint = TextMuted) } } } }

@Composable
private fun Permissions(state: ReleaseUiState, onPermissions: () -> Unit, onRequestNotifications: () -> Unit, onNotificationAccessSettings: () -> Unit, onFileAccess: () -> Unit, onBatterySettings: () -> Unit, onClipboardSyncChanged: (Boolean) -> Unit, onSmsChanged: (Boolean) -> Unit, onCallLogAccess: () -> Unit) {
    PageHeader("Permissions", state.pairedPcName ?: "No PC paired", statusColor = if (state.connected) Primary else TextMuted)
    Text("Echo only asks for what it needs to transfer files and keep connections alive.", color = TextMuted, fontSize = 13.sp, lineHeight = 19.sp)
    val activeCount = listOf(state.batteryOptimizationIgnored, state.fileAccessGranted, state.notificationsGranted, state.notificationSyncEnabled, state.clipboardSyncEnabled, state.smsEnabled && state.smsPermissionsGranted, state.callLogPermissionGranted).count { it }
    SurfaceCard { Row(Modifier.padding(horizontal = 16.dp, vertical = 13.dp), verticalAlignment = Alignment.CenterVertically) { Dot(if (activeCount == 7) Primary else TextMuted); Text("$activeCount of 7 active", fontSize = 12.sp, fontWeight = FontWeight.Medium, modifier = Modifier.padding(start = 10.dp)); Spacer(Modifier.weight(1f)); LinearProgressIndicator(progress = { activeCount / 7f }, modifier = Modifier.width(96.dp).height(6.dp), color = Primary, trackColor = SurfaceHigh) } }
    SurfaceCard { Column { PermissionItem(Icons.Default.BatterySaver, "Background Service & Battery", if (state.batteryOptimizationIgnored) "Echo can stay active when the screen is off" else "Allow Echo to keep the connection alive", state.batteryOptimizationIgnored, onBatterySettings); HorizontalDivider(color = Outline); PermissionItem(Icons.Default.FolderOpen, "File access", "Allow Echo to browse shared folders for your PC", state.fileAccessGranted, onFileAccess); HorizontalDivider(color = Outline); PermissionItem(Icons.Default.Notifications, "Notifications", "Show Echo status and desktop notifications in the notification shade", state.notificationsGranted, onRequestNotifications); HorizontalDivider(color = Outline); PermissionItem(Icons.Default.NotificationsActive, "Notification Access", "Mirror your phone notifications to the trusted PC", state.notificationSyncEnabled, onNotificationAccessSettings); HorizontalDivider(color = Outline); PermissionItem(Icons.Default.ContentPaste, "Clipboard Sync", "Keep copied text available across your trusted devices", state.clipboardSyncEnabled, toggle = onClipboardSyncChanged); HorizontalDivider(color = Outline); PermissionItem(Icons.Default.Sms, "SMS Companion", if (state.smsPermissionsGranted) "Read and send SMS through Echo" else "Allow SMS access to enable this companion", state.smsEnabled && state.smsPermissionsGranted, toggle = onSmsChanged); HorizontalDivider(color = Outline); PermissionItem(Icons.Default.Call, "Call history", if (state.callLogPermissionGranted) "Read recent calls on your trusted PC" else "Allow Echo to display recent calls on your trusted PC", state.callLogPermissionGranted, onCallLogAccess); HorizontalDivider(color = Outline); PermissionItem(Icons.Default.Call, "Call Companion", "Calling controls are planned for a future release", false, statusText = "Coming soon") } }
    OutlinedButton(onPermissions, Modifier.fillMaxWidth().height(46.dp)) { Icon(Icons.Default.Settings, null, Modifier.size(17.dp)); Spacer(Modifier.width(8.dp)); Text("Open Android App Settings", fontSize = 12.sp) }
    Text("Echo sends selected files, clipboard text, enabled SMS data, and call history only to your trusted PC over the local connection. No cloud relay or advertising data is used.", color = TextMuted.copy(alpha = .7f), fontSize = 11.sp, lineHeight = 17.sp, modifier = Modifier.fillMaxWidth(), textAlign = androidx.compose.ui.text.style.TextAlign.Center)
}

@Composable
private fun PermissionItem(icon: ImageVector, title: String, subtitle: String, granted: Boolean, onClick: (() -> Unit)? = null, statusText: String? = null, toggle: ((Boolean) -> Unit)? = null) {
    Row(Modifier.fillMaxWidth().clickable(enabled = onClick != null) { onClick?.invoke() }.padding(16.dp), verticalAlignment = Alignment.Top) {
        Box(Modifier.size(32.dp).background(SurfaceHigh, RoundedCornerShape(9.dp)), contentAlignment = Alignment.Center) { Icon(icon, null, modifier = Modifier.size(18.dp), tint = TextMuted) }
        Column(Modifier.weight(1f).padding(start = 12.dp)) {
            Text(title, fontSize = 13.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(subtitle, color = TextMuted, fontSize = 11.sp, lineHeight = 16.sp, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 3.dp))
        }
        if (toggle != null) {
            Switch(checked = granted, onCheckedChange = toggle, modifier = Modifier.padding(start = 8.dp))
        } else {
            Text(statusText ?: if (granted) "✓  Granted" else "Enable", color = if (granted || statusText == "Available") Primary else Color(0xFFFFC857), fontSize = 11.sp, fontWeight = FontWeight.Medium, textAlign = androidx.compose.ui.text.style.TextAlign.End, modifier = Modifier.widthIn(min = 72.dp).padding(start = 8.dp))
        }
    }
}

@Composable
private fun Settings(state: ReleaseUiState, onAutoStartChanged: (Boolean) -> Unit, onDarkModeChanged: (Boolean) -> Unit, onManageTrustedPcs: () -> Unit, onPrivacyPolicy: () -> Unit) {
    PageHeader("Settings", state.pairedPcName ?: "No PC paired", statusColor = if (state.connected) Primary else TextMuted)
    SurfaceCard { Column(Modifier.padding(16.dp)) { Row(verticalAlignment = Alignment.CenterVertically) { IconBox(Icons.Default.Bolt, false); Column(Modifier.weight(1f).padding(start = 12.dp)) { Row(verticalAlignment = Alignment.CenterVertically) { Text("Background Service", fontSize = 15.sp, fontWeight = FontWeight.SemiBold); Spacer(Modifier.width(8.dp)); StatusPill(if (state.autoStartEnabled) "RUNNING" else "STOPPED") }; Text("Keep Echo available after leaving the app", color = TextMuted, fontSize = 11.sp, modifier = Modifier.padding(top = 4.dp)) }; Switch(checked = state.autoStartEnabled, onCheckedChange = onAutoStartChanged) }; HorizontalDivider(Modifier.padding(vertical = 14.dp), color = Outline); Text(if (state.serviceRunning) "Runtime active — use Home to stop Echo" else "Runtime stopped — use Home to start Echo", color = TextMuted, fontSize = 11.sp); if (!state.batteryOptimizationIgnored) Text("Enable Background Service & Battery in Access before turning this on.", color = Color(0xFFFFC857), fontSize = 11.sp, lineHeight = 16.sp, modifier = Modifier.padding(top = 8.dp)); Text("For reliable background persistence, also allow Echo in Settings → Apps → Auto-start or Background start. The exact name varies by phone.", color = TextMuted, fontSize = 11.sp, lineHeight = 16.sp, modifier = Modifier.padding(top = 8.dp)) } }
    SettingsGroup("UI") { SettingToggle(Icons.Default.DarkMode, state.darkMode, onDarkModeChanged) }
    SettingsGroup("BEHAVIOR") { SettingRow(Icons.Default.Devices, "Manage Trusted PCs", if (state.trustedPcs.isEmpty()) "None" else "${state.trustedPcs.size} linked", onManageTrustedPcs) }
    val context = LocalContext.current
    val versionName = runCatching {
        context.packageManager.getPackageInfo(context.packageName, 0).versionName
    }.getOrNull() ?: "0.1.0"
    SettingsGroup("ABOUT") { SettingRow(Icons.Default.Info, "Privacy & Data", "How Echo handles data", onPrivacyPolicy); SettingRow(Icons.Default.Info, "Version", versionName) }
}

@Composable private fun SettingsGroup(title: String, content: @Composable ColumnScope.() -> Unit) { Column(verticalArrangement = Arrangement.spacedBy(7.dp)) { Text(title, color = TextMuted, fontSize = 10.sp, fontWeight = FontWeight.Medium, modifier = Modifier.padding(horizontal = 4.dp)); SurfaceCard(content = content) } }
@Composable private fun SettingToggle(icon: ImageVector?, checked: Boolean, onCheckedChange: (Boolean) -> Unit) { Row(Modifier.fillMaxWidth().padding(14.dp), verticalAlignment = Alignment.CenterVertically) { icon?.let { Icon(it, null, modifier = Modifier.size(19.dp), tint = TextMuted) }; Column(Modifier.weight(1f).padding(start = if (icon == null) 0.dp else 10.dp)) { Text("Dark mode", fontSize = 14.sp); Text("Use Echo's dark appearance", color = TextMuted, fontSize = 11.sp, modifier = Modifier.padding(top = 3.dp)) }; Switch(checked, onCheckedChange) } }
@Composable private fun SettingRow(icon: ImageVector, title: String, value: String, onClick: (() -> Unit)? = null) { Row(Modifier.fillMaxWidth().clickable(enabled = onClick != null) { onClick?.invoke() }.padding(14.dp), verticalAlignment = Alignment.CenterVertically) { Icon(icon, null, modifier = Modifier.size(19.dp), tint = TextMuted); Text(title, fontSize = 14.sp, modifier = Modifier.weight(1f).padding(start = 10.dp)); Text(value, color = TextMuted, fontSize = 11.sp); if (onClick != null || value.isEmpty()) Icon(Icons.Default.ChevronRight, null, modifier = Modifier.size(17.dp), tint = TextMuted) } }

private fun ReleaseScreen.icon() = when (this) { ReleaseScreen.HOME -> Icons.Default.Shield; ReleaseScreen.TRANSFERS -> Icons.Default.SwapVert; ReleaseScreen.PAIRING -> Icons.Default.Devices; ReleaseScreen.PERMISSIONS -> Icons.Default.VerifiedUser; ReleaseScreen.SETTINGS -> Icons.Default.Settings }

private val previewState = ReleaseUiState(true, "Emmy-ThinkPad-X1", selectedFileName = "Quarterly_Report_2026.pdf")
@Preview(name = "Home", showBackground = true, widthDp = 412, heightDp = 915) @Composable fun HomePreview() { EchoComposeApp(ReleaseScreen.HOME, previewState, {}, {}, {}, {}) }
@Preview(name = "Transfers", showBackground = true, widthDp = 412, heightDp = 915) @Composable fun TransfersPreview() { EchoComposeApp(ReleaseScreen.TRANSFERS, previewState, {}, {}, {}, {}) }
@Preview(name = "Pairing", showBackground = true, widthDp = 412, heightDp = 915) @Composable fun PairingPreview() { EchoComposeApp(ReleaseScreen.PAIRING, previewState, {}, {}, {}, {}) }
@Preview(name = "Pairing - Scanning", showBackground = true, widthDp = 412, heightDp = 915) @Composable fun PairingScanningPreview() { EchoComposeApp(ReleaseScreen.PAIRING, previewState.copy(pairingModeOpen = true), {}, {}, {}, {}) }
@Preview(name = "Pairing - Confirm Code", showBackground = true, widthDp = 412, heightDp = 915) @Composable fun PairingConfirmationPreview() { EchoComposeApp(ReleaseScreen.PAIRING, previewState.copy(pairingActive = true, pairingConfirmationOpen = true, pairingCode = "492108"), {}, {}, {}, {}) }
@Preview(name = "Permissions", showBackground = true, widthDp = 412, heightDp = 915) @Composable fun PermissionsPreview() { EchoComposeApp(ReleaseScreen.PERMISSIONS, previewState, {}, {}, {}, {}) }
@Preview(name = "Settings", showBackground = true, widthDp = 412, heightDp = 915) @Composable fun SettingsPreview() { EchoComposeApp(screen = ReleaseScreen.SETTINGS, state = previewState, onNavigate = {}, onSelectFile = {}, onLock = {}, onPermissions = {}) }
