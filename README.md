<p align="center">
  <img src="crates/desktop-gui/frontend/src/assets/echo-logo.png" alt="Echo logo" width="112">
</p>

<h1 align="center">Echo</h1>

<p align="center">
  A private, local-first companion for your Android phone and Windows PC.
</p>

<p align="center">
  Pair once, stay connected, and keep everyday phone activity close to your desktop.
</p>

Echo connects an Android phone and a Windows PC directly over a reachable local
network. It is designed for people who want useful phone surfaces on their
desktop without making a cloud service the normal path for their device data.

The first public preview is version **0.1.0**. It includes secure pairing,
file transfers, SMS and call history, notification support, device controls,
optional clipboard synchronization, a Windows desktop application, an Android
companion, and the <code>echo-cli</code> command-line client.

## What Echo does

### Connects your devices directly

Echo discovers the Android phone and Windows PC on the same local network,
establishes an encrypted connection, and keeps trying to recover when the
network briefly disappears. Pairing is an intentional trust decision: both
devices show a comparison code and the peer identity before the first
connection is accepted.

After pairing, Echo remembers the trusted device identity. A new or changed
identity is not silently accepted as the old device.

### Moves files wirelessly

The desktop Files view lets you browse the phone's accessible storage and move
files in either direction:

- Push files from the PC to the phone.
- Pull files from the phone to the PC.
- Browse folders and inspect file metadata.
- See live transfer progress.
- Pause, resume, or cancel supported transfers.
- Accept or reject incoming file offers.
- Choose where received files are written on the PC.
- Avoid accidental overwrites with collision-safe destinations.
- Use the Windows **Send to** integration or the Android share sheet.

### Keeps messages and calls visible

The Messages view displays SMS conversations and message history from the
phone. Depending on the permissions and SIM information exposed by Android,
you can browse threads, search, compose, send messages, and select the SIM used
for sending.

The Calls view displays call history, including incoming, outgoing, and missed
calls. Contact names are shown when Android provides them. Echo 0.1.0 does not
route phone-call audio through the PC; call-log visibility is the supported
scope.

### Brings phone notifications to the desktop

When Android notification access is enabled, Echo can show phone notifications
with their application name, title, body, timestamp, and available icon. Where
Android exposes the capability, Echo can also dismiss notifications, run
supported actions, and send inline replies.

Notification behavior remains subject to Android and manufacturer policy. Echo
does not invent actions that the original notification did not expose.

### Provides useful device controls

The desktop connection card can show phone status such as battery and charging
state, Wi-Fi and Bluetooth availability, SIM information, Do Not Disturb state,
sound profile, and media state when Android exposes those values.

Supported quick actions include:

- Toggle Do Not Disturb.
- Change the phone sound profile.
- Play or pause phone media.
- Ring the phone through Find My Phone.

The phone's Android version, permissions, and manufacturer battery policy can
limit which values and controls are available.

### Gives you an optional clipboard bridge

Clipboard synchronization can be enabled or disabled in Echo settings. It is
not an invisible requirement for using the rest of the product. Disable it when
you are working with sensitive text or want the devices to remain independent.

Android may restrict background clipboard access, and Echo does not bypass those
operating-system restrictions.

### Keeps activity useful and quiet

Recent activity is limited to user-relevant events:

- Messages and call-history updates.
- File-transfer lifecycle changes.
- Pairing and connection changes.
- Errors.
- User-triggered actions.

Individual activity entries and the complete activity list can be cleared. The
activity view is not intended to become a continuously repeating device-status
log.

## Requirements

- A Windows PC for the desktop application.
- An Android phone running Android 7.0 or later for the 0.1.0 release.
- A reachable local network shared by the PC and phone.
- Permission to install the Windows application and Android APK.
- The Echo desktop application running when using <code>echo-cli</code>.

Echo is not an internet relay. Guest-network isolation, router client
isolation, VPN routing, firewall rules, or restrictive hotspot settings can
prevent discovery or direct communication even when both devices appear to be
connected to Wi-Fi.

## Installation

Download the Windows installer and Android APK from the project's
[GitHub Releases](../../releases) page.

1. Install Echo on Windows.
2. Install the Android APK on the phone.
3. Connect the phone and PC to the same reachable local network.
4. Open Echo on both devices.
5. Start pairing from the desktop Settings page.
6. Choose nearby discovery or display a QR code and scan it from Android.
7. Compare the six-digit code shown on both devices.
8. Confirm the pairing only when the codes match.
9. Grant Android access only for the features you want to use.

Once the first pairing is confirmed, the trusted identity is stored and normal
reconnections do not require repeating the comparison step.

## Permissions and access

Echo keeps optional features permission-gated. You can use the core connection
and unrelated features when a permission is unavailable.

| Android access | Used for |
| --- | --- |
| Notification access | Mirroring phone notifications and handling supported actions or replies |
| Post-notification permission | Showing Echo's own Android notifications on newer Android versions |
| Files or all-files access | Browsing phone storage and staging file transfers |
| SMS permissions | Reading conversations, receiving new messages, and sending SMS |
| Call-log permission | Reading call history |
| Background-service and battery access | Keeping the companion available on devices that restrict background work |
| Clipboard Sync setting | Opting into clipboard synchronization |

The Android Permissions and Access screens show which capabilities are currently
available. Android manufacturers may use different names for the same access
or place battery controls in different settings pages.

## Command line usage

The Windows installer provides <code>echo-cli</code>. It is a local-control
client for the running Echo desktop application; it does not create a second
normal connection to the phone and does not own pairing.

~~~powershell
echo-cli --status
echo-cli --list "/storage/emulated/0"
echo-cli --push "C:\Users\you\Downloads\photo.jpg"
echo-cli --pull "/storage/emulated/0/photo.jpg"
echo-cli --notify "Build complete" "The desktop build finished."
~~~

Transfers wait for completion by default. Add <code>--background</code> to return
a transfer ID immediately:

~~~powershell
echo-cli --push "C:\Users\you\Downloads\photo.jpg" --background
echo-cli --transfer-status <transfer-id>
echo-cli --transfer-pause <transfer-id>
echo-cli --transfer-resume <transfer-id>
echo-cli --transfer-cancel <transfer-id>
~~~

Other useful modes include:

~~~powershell
echo-cli --json --status
echo-cli --shell
echo-cli --simulate-phone
~~~

The interactive shell accepts quoted paths and transfer commands such as:

~~~text
list "/storage/emulated/0/My Photos"
push "C:\Users\you\photo.jpg" "/Download/photo.jpg"
transfer status <transfer-id>
transfer cancel <transfer-id>
notify "Echo test" "Hello from the desktop"
~~~

The complete CLI reference, control protocol notes, exit codes, and source
validation commands are in
[crates/desktop-cli/README.md](crates/desktop-cli/README.md).

## Troubleshooting

### The devices cannot find each other

Confirm that both devices are on the same reachable network. Temporarily check
VPNs, guest Wi-Fi, router client isolation, Windows firewall rules, and hotspot
settings. Echo needs direct local reachability; it cannot use a remote relay to
work around an isolated network.

### Pairing is waiting or the code does not match

Close stale pairing dialogs and start a new pairing attempt from the desktop.
Only confirm when the six-digit codes match on both devices. If the phone or PC
was reinstalled, or its identity changed, treat the prompt as a new trust
decision rather than accepting it automatically.

### The phone disconnects in the background

Open the Android battery settings for Echo and allow the level of background
activity required by your device. Some manufacturers stop foreground services,
restrict Wi-Fi activity, or suspend apps after the screen is off. Reopen Echo
after changing the setting and confirm that the Android service is running.

### A feature is missing or empty

Check the Android Permissions and Access screen. SMS, call history, files,
notifications, and clipboard features have separate access requirements. Also
check whether the phone's Android version or manufacturer policy exposes the
underlying capability.

### The CLI says that the desktop is unavailable

Start Echo Desktop first, confirm that it has finished loading, and then run
<code>echo-cli --status</code>. The CLI talks to the GUI's authenticated local
control endpoint, so it cannot operate as a standalone replacement for the
desktop connection lifecycle.

The desktop Settings page also includes detailed guides for pairing and
connection, file transfers, notifications, SMS and calls, background operation,
and the CLI.

## Privacy and security model

Echo is built around a local-first connection model:

- Normal phone-to-PC control and synchronization traffic stays on the local
  network path between the paired devices.
- An Echo cloud account is not required for the companion connection.
- Each device creates and stores its own Ed25519 identity.
- The peer connection uses TLS and an explicit pairing trust decision.
- A new or changed peer is not silently promoted to a trusted device.
- Capability negotiation limits feature traffic to what the connected endpoint
  advertises.
- The desktop CLI uses an authenticated loopback control channel at
  <code>127.0.0.1:7430</code>.
- Optional phone data remains controlled by Android permissions and Echo
  settings.

The local-first design reduces the normal data path, but it does not remove the
need to protect the devices and network themselves. Keep the PC and phone
updated, use a network you trust, and review pairing prompts carefully.

For security-sensitive reports, follow [SECURITY.md](SECURITY.md) instead of
posting private data or trust material in a public issue.

## Project layout

| Path | Purpose |
| --- | --- |
| crates/protocol | Versioned packets shared by the desktop and Android peers |
| crates/transport | Discovery, TLS, pairing, trust, reconnection, and transfer transport |
| crates/desktop-core | Desktop identity, persistence, and authenticated local control |
| crates/desktop-gui | Tauri desktop application, settings, views, and packaged resources |
| crates/desktop-cli | The Rust package behind the installed echo-cli client |
| crates/android | Rust JNI bridge used by Android applications |
| android-release | Compose-based Android release application |
| android-app | Android development and transport-testing harness |
| docs | Release notes and product documentation |
| scripts | Release and third-party notice generation helpers |

The normal network ports are:

| Port | Purpose |
| ---: | --- |
| 7421/UDP | Local device discovery |
| 7420/TCP | Echo encrypted connection |
| 7422/TCP | Bulk file transfer |
| 127.0.0.1:7430 | Desktop GUI-to-CLI control |

## Build from source

### Prerequisites

- Rust stable toolchain.
- Node.js and npm.
- Java 17.
- Android SDK Platform 36 for Android builds.
- The Tauri v2 CLI installed through the desktop frontend dependencies.

### Desktop build

From the repository root in Windows PowerShell:

~~~powershell
cargo build --release -p desktop-cli
Copy-Item target\release\desktop-cli.exe target\release\echo-cli-x86_64-pc-windows-msvc.exe

Set-Location crates\desktop-gui\frontend
npm ci
npm run build
npm run tauri build
~~~

The Tauri package expects the release CLI companion to be staged before the
desktop bundle is built. The installer is produced under the Tauri release
bundle directory, normally
crates/desktop-gui/target/release/bundle/nsis/ or the equivalent target
directory for the current workspace configuration.

For a faster Rust-only validation:

~~~powershell
cargo check --workspace
cargo test --workspace
~~~

### Android build

Build the supported release application from android-release:

~~~powershell
Set-Location android-release
.\gradlew.bat assembleDebug
# or
.\gradlew.bat assembleRelease
~~~

The older android-app project is a development harness for transport and
device testing. It is not the production Android package.

## Documentation and notices

- [Release notes](docs/RELEASE_NOTES_0.1.0.md) — detailed 0.1.0 feature and limitation notes.
- [Architecture](ARCHITECTURE.md) — workspace boundaries, lifecycle ownership, and network ports.
- [Desktop CLI guide](crates/desktop-cli/README.md) — commands, shell mode, JSON output, and control protocol.
- [Contributing](CONTRIBUTING.md) — prerequisites, build commands, and contribution expectations.
- [Security policy](SECURITY.md) — private reporting guidance.
- [MIT License](LICENSE) — the governing license for Echo source code.
- [Third-party notices](crates/desktop-gui/resources/licence/THIRD_PARTY_NOTICES.md) — generated dependency attribution archive.

The desktop application's Settings > About section also contains the Echo
Software Licence Terms, Services Agreement, Privacy Statement, release notes,
and a short third-party notice overview. The complete generated notice archive
is installed with the desktop application and can be opened from that screen.

## Known limitations in 0.1.0

This is a public preview, and behavior can differ across Android versions and
manufacturers. The following boundaries are intentional or platform-dependent:

- Echo requires a reachable local network; there is no cloud relay or remote
  internet connection mode.
- Android battery policies can delay or stop background work.
- Notification actions depend on what the original Android notification
  exposes.
- SMS and call history depend on permissions, SIM support, device policy, and
  the phone's provider data.
- Call history is supported; PC-routed voice calls are not part of this release.
- RCS-specific messaging behavior is not promised; the messaging surface is
  based on Android's SMS provider.
- Screen mirroring, Android app streaming, webcam use, hotspot control, and
  full hands-free calling are not included in 0.1.0.
- Android file providers, notification behavior, share sheets, and battery
  controls differ between manufacturers.

## License

Echo source code is distributed under the [MIT License](LICENSE). Echo also
includes third-party open-source components with their own notices and license
terms. The generated attribution archive is available in
[crates/desktop-gui/resources/licence](crates/desktop-gui/resources/licence)
and through the desktop application's About section.
