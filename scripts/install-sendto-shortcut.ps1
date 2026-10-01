param(
    [string]$DesktopCliPath = "",
    [string]$ShortcutName = "Echo"
)

$ErrorActionPreference = "Stop"

if ([string]::IsNullOrWhiteSpace($DesktopCliPath)) {
    $repoRoot = Split-Path -Parent $PSScriptRoot
    $DesktopCliPath = Join-Path $repoRoot "target\debug\desktop-cli.exe"
}

$resolvedCli = Resolve-Path -LiteralPath $DesktopCliPath
$sendTo = [Environment]::GetFolderPath("SendTo")
$shortcutPath = Join-Path $sendTo "$ShortcutName.lnk"

$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($shortcutPath)
$shortcut.TargetPath = $resolvedCli.Path
$shortcut.Arguments = "--send-to-phone ""%1"""
$shortcut.WorkingDirectory = Split-Path -Parent $resolvedCli.Path
$shortcut.Description = "Send this file to Echo"
$shortcut.Save()

Write-Host "Installed SendTo shortcut: $shortcutPath"
