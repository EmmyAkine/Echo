# Echo Architecture

This guide is for contributors who want to understand Echo's IPC boundary and
local-network connection lifecycle.

## Workspace architecture

- `crates/protocol` defines the versioned wire packets shared by every peer.
- `crates/transport` owns discovery, mutual TLS, pairing/trust, connections,
  reconnection, and transfer transport.
- `crates/desktop-core` provides the shared desktop application API, persistent
  identity/key storage, and authenticated local control protocol.
- `crates/desktop-cli` is the terminal client. It uses the GUI-owned loopback
  control channel during normal desktop operation.
- `crates/desktop-gui` is the Tauri 2 + React/Fluent UI desktop application.
  It owns the desktop connection lifecycle and loopback control server.
- `crates/android` is the Rust JNI bridge used by the Android applications.
- `android-release` is the Compose-based Android release application;
  `android-app` remains the development harness.

## Local networking

- UDP discovery: port `7421`
- Echo TLS/TCP connection: port `7420`
- Bulk file transfer: TCP port `7422`
- Local desktop GUI-to-CLI control: `127.0.0.1:7430`

Echo creates a device-local Ed25519 identity and derives its self-signed TLS
certificate at runtime. Runtime identity, key, and trust files are intentionally
excluded from version control.
