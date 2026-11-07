# Contributing to Echo

Thanks for helping improve Echo. Please keep changes focused, test the surfaces
affected, and do not commit generated identity, key, trust, or build files.

## Prerequisites

- Rust stable toolchain
- Node.js and npm
- Tauri v2 CLI (provided by the desktop frontend's npm dependencies)
- Java 17
- Android SDK Platform 36

## Building the Desktop Client

The desktop GUI packages the CLI as a companion executable, so build and stage
the CLI before starting the Tauri build.

From the repository root on Windows PowerShell:

```powershell
cargo build --release -p desktop-cli
Copy-Item target\release\desktop-cli.exe target\release\echo-cli-x86_64-pc-windows-msvc.exe
Set-Location crates\desktop-gui\frontend
npm ci
npm run tauri build
```

The packaged GUI is built by Tauri, while the installed `echo-cli` uses the
GUI-owned local control channel. For a faster Rust-only validation, run:

```powershell
cargo check -p desktop-gui
```

## Building the Android Client

Use `android-release`, not the older `android-app` development harness.

```powershell
Set-Location android-release
.\gradlew.bat assembleDebug
# or
.\gradlew.bat assembleRelease
```

## Pull Requests

- Create a focused branch, such as `feature/short-description` or
  `fix/short-description`.
- Run the relevant desktop or Android build locally before pushing.
- Explain user-visible behavior, validation performed, and any untested
  hardware-dependent steps in the pull request.
- Do not stage generated output or unrelated formatting changes.
