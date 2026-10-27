package com.echo.release

/** State exposed by the release UI until the production Echo runtime is wired in. */
data class ReleaseUiState(
    val connected: Boolean = false,
    val pairedPcName: String? = null,
    val pairingActive: Boolean = false,
    val selectedFileName: String? = null,
)

enum class ReleaseScreen(val label: String) {
    HOME("Home"),
    TRANSFERS("Transfers"),
    PAIRING("Pairing"),
    PERMISSIONS("Permissions"),
    SETTINGS("Settings"),
}
