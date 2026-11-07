# Echo

**Secure, local-network sync between your Android phone and Windows PC.**

Echo keeps your devices working together without routing everyday control and
sync traffic through a third-party cloud. Pair a phone and desktop on the same
network, then move files, share clipboard text, view phone notifications, and
use supported phone features from your PC.

![Echo Overview](docs/assets/overview.png)

![Echo Files](docs/assets/files.png)

## Features

- Secure local-network file transfer
- Optional plain-text clipboard sync
- Phone notifications, replies, and supported notification actions
- SMS thread and call-log synchronization
- Desktop quick actions and device telemetry
- Command-line support through the GUI-owned local control channel

## Installation

Download the latest Windows `.exe` installer and Android `.apk` from the
[GitHub Releases page](../../releases).

Install the Windows application, install the Android APK on your phone, then
open Echo on both devices to pair them on the same local network.

## Command Line Usage

The Windows installer provides `echo-cli`; it communicates with the running
Echo desktop application rather than opening a separate device connection.

```powershell
echo-cli --status
echo-cli --push "C:\Users\you\Downloads\photo.jpg"
```

When building from source, the binary is named `desktop-cli` and accepts the
same options.

## For Developers

See [ARCHITECTURE.md](ARCHITECTURE.md) for the IPC and network design, and
[CONTRIBUTING.md](CONTRIBUTING.md) for local setup and contribution guidance.
