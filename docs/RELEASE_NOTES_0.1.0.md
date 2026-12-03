# Echo 0.1.0 — Public Preview

**Release date:** December 3, 2026  
**Platforms:** Windows desktop and Android 7.0+  
**Release type:** First public preview

## Your devices, quietly connected

Echo 0.1.0 is the first public release of Echo: a local-network companion that
connects an Android phone and a Windows PC so they can work together without
putting everyday sync traffic through a third-party cloud service.

Echo is an independent project with its own local-first transport, pairing
model, storage choices, and user interface. Pair once, keep the connection
available, and handle more of the phone's everyday work from the PC.

This release is the result of the first complete Echo development cycle. The
initial connection prototype has grown into a packaged Windows application, a
production Android companion, a secure pairing flow, file transfer, messaging,
notifications, device controls, and a command-line surface for automation.

## Release highlights

### A direct, local connection between your devices

Echo discovers the phone and desktop on the same local network, establishes an
encrypted connection, and keeps working when the network briefly disappears.
The desktop shows the connection state as it moves through discovery,
connection, reconnection, and connected states, while the phone provides a
foreground service and background controls for keeping the companion available.

Once a phone is paired, Echo remembers the trusted device identity. You do not
need to approve the same phone on every reconnect, and a clean disconnect does
not require manually rebuilding the session.

### Pairing designed for an intentional first connection

Echo supports two convenient ways to start pairing:

- Scan nearby devices over the local network.
- Show a desktop QR code and scan it from the Android app.

The first connection still requires a deliberate confirmation. Echo displays a
six-digit comparison code and the peer fingerprint so you can confirm that the
phone and desktop are talking to each other. Only confirm when the code shown
on both devices matches.

After confirmation, the peer is stored in the trust store. Untrusted devices
are rejected, and a previously trusted device presenting a different identity
is treated as a possible key change instead of being silently accepted.

### File Explorer and wireless transfers

The Files experience turns the phone's accessible storage into a browsable
desktop surface. You can navigate folders, move back up the directory tree,
inspect file metadata, and open photo-heavy folders in a visual grid.

Transfers include the feedback needed for large files rather than treating the
operation as a single opaque action:

- Push files from the PC to the phone.
- Pull files from the phone to the PC.
- See transfer progress while bytes are moving.
- Pause, resume, or cancel an active transfer where supported.
- Accept or reject an incoming file offer before the transfer begins.
- Configure where received files are written on the desktop.
- Avoid accidental overwrites with collision-safe destination handling.

Echo also supports the fast paths people use outside the main window. Windows
can send a file through the Echo entry in the system **Send to** menu, and the
Android companion can receive files through the Android share sheet. These
shortcuts use the same transfer flow as the Files experience.

### Notifications on the desktop

With Android notification access enabled, notifications from the phone can
appear in Echo on the desktop with their app name, title, body, timestamp, and
available app icon. The notification center supports the actions exposed by the
original notification where Android permits them, including:

- Dismissing one notification.
- Clearing notifications where supported.
- Replying to notifications that expose an inline reply action.
- Running supported notification actions from the desktop.

Notification state is synchronized so that a notification removed on the phone
does not remain indefinitely in the desktop view. The desktop can also send
selected notifications back to the phone through Echo's local control path.

### SMS and conversation history

The Messages view brings SMS threads and message history from the phone to the
desktop. It includes the core actions needed for an everyday conversation:

- Browse existing SMS threads.
- Open a thread and read its message history.
- Search and compose from the desktop.
- Send messages through the phone.
- Select the appropriate SIM when the phone exposes multiple subscriptions.
- Receive new SMS activity without relying on a manual refresh.

Echo keeps the opened-thread state stable across normal restarts, while new
message evidence can still mark a thread as unread. SMS access and sending are
permission-gated on Android; declining those permissions leaves the rest of
the companion available.

### Call history without pretending to be a phone replacement

The Calls view provides the phone's call history, including incoming, outgoing,
and missed calls. Where Android has a cached contact name, Echo displays it
alongside the number. New call activity can invalidate and refresh the desktop
history.

This release does **not** route phone-call audio through the PC and does not
turn the desktop into a full hands-free dialer. The scope of 0.1.0 is call-log
visibility, not PC voice calling.

### Clipboard sync you can turn on or off

Optional clipboard synchronization keeps text copied on one device available
on the other. The feature is controlled from Echo's settings rather than being
an invisible always-on data path. Disable it when you are handling sensitive
content or when you want the devices to remain independent.

Clipboard synchronization is intentionally subject to the operating system's
foreground and privacy rules. Android may limit background clipboard access,
and Echo does not bypass those platform restrictions.

### Device status and quick actions

The desktop connection card provides a quick view of the paired phone and its
available telemetry, including:

- Battery level and charging state.
- Wi-Fi and Bluetooth status.
- SIM availability and signal information where Android exposes it.
- Do Not Disturb state.
- Current sound profile.
- Media playback state.

When the phone and its permissions support the action, the desktop can also:

- Toggle Do Not Disturb.
- Cycle the phone's sound profile.
- Play or pause phone media.
- Ring the phone through Find My Phone.

Each action reports whether the request was accepted or failed rather than
leaving the user to guess whether anything happened.

### A command-line companion for power users

The Windows installer includes echo-cli. It communicates with the running Echo
desktop application through its authenticated local control channel instead of
creating a second network connection to the phone. This makes it suitable for
scripts, shell workflows, and quick actions such as:

~~~powershell
echo-cli --status
echo-cli --push "C:\Users\you\Downloads\photo.jpg"
~~~

The CLI can report structured results and transfer progress while the GUI stays
the owner of the live device connection. When building from source, the
development binary is named desktop-cli.

## Android companion

The production Android app is separate from the older android-app development
harness. It provides a Compose-based phone experience with:

- Start Echo and Stop Echo controls.
- Connection and pairing status.
- QR-based pairing from the phone.
- Permission and access controls for optional features.
- File selection, received-file history, open, share, and delete actions.
- Background-service and battery guidance for devices that restrict long-lived
  connections.
- Light and dark appearance support.

The Android app can remain useful as a basic paired companion even when optional
permissions such as SMS, call history, notification access, or storage access
have not been granted.

## Privacy and security

Echo is built around a local-first connection model:

- Everyday control and sync traffic goes directly between the phone and PC on
  the local network.
- Echo does not require an Echo cloud account for the companion connection.
- Each device creates and persists its own Ed25519 identity.
- The connection uses TLS and a trust decision made during pairing.
- A new or changed peer is not silently promoted to a trusted device.
- Capability negotiation limits feature traffic to what the connected endpoint
  advertises.
- Optional data surfaces remain controlled by Android permissions and Echo
  settings.

The local-network design is deliberate: it keeps the normal path simple and
private, but it also means Echo is not an internet relay. The phone and PC need
to be able to reach each other on the same network, and some guest networks,
router isolation modes, VPNs, and restrictive hotspots can prevent discovery or
direct connections.

## Permissions and access

Echo asks for access when a feature needs it. The exact prompts vary by Android
version and device manufacturer, but the main access categories are:

| Access | Used for |
| --- | --- |
| Notification access | Mirroring phone notifications and handling supported replies/actions |
| Post-notification permission | Showing Echo's own Android notifications on newer Android versions |
| Files or all-files access | Browsing phone storage and staging transfers |
| SMS permissions | Reading threads, receiving new messages, and sending SMS |
| Call-log permission | Reading call history |
| Background-service and battery access | Keeping the paired service available on devices that restrict background work |
| Clipboard Sync setting | Opting into clipboard synchronization |

You can leave a permission disabled and continue using unrelated Echo features.
The Android Permissions and Access surfaces show which capabilities are
currently available.

## Getting started

1. Install the Echo Windows installer and the Echo Android APK from the same
   release.
2. Open Echo on both devices and connect the phone and PC to the same local
   network.
3. On the desktop, open Settings and choose **Pair new device**, then either
   choose nearby discovery or display the QR code.
4. On Android, choose **Add new PC** or **Scan QR**, depending on the method you
   selected.
5. Compare the six-digit code shown on both devices. Confirm only if the codes
   match.
6. Grant only the Android permissions needed for the features you want to use.
7. Return to the desktop and confirm that the device card reports **Connected**.

After the first pairing, Echo stores the trusted identity and reconnects using
the normal discovery and recovery flow. If Android stops the service because of
an OEM battery policy, use the in-app background or battery guidance before
trying to diagnose the network connection.

## Known limitations in 0.1.0

This is a public preview, not a claim of identical behavior across every
Android manufacturer. The following boundaries are intentional or
platform-dependent:

- Echo requires a reachable local network; there is no cloud relay or remote
  internet connection mode.
- Android OEM battery policies can delay or stop background work.
- Notification actions depend on what the original Android notification exposes.
- SMS and call-log features depend on Android permissions, device policy, SIM
  support, and the phone's provider data.
- Call history is supported; PC-routed voice calls are not part of this release.
- RCS-specific messaging features are not promised; the messaging surface is
  based on Android's SMS provider.
- Screen mirroring, Android app streaming, webcam use, hotspot control, and
  full hands-free calling are not included in 0.1.0.
- The Android share sheet, file providers, notification behavior, and battery
  controls can differ between manufacturers.
- The Android production app is the supported release app; android-app is a
  development harness for transport and device testing.

## For developers and testers

The release contains a Rust workspace for the protocol, transport, desktop
core, desktop GUI, desktop CLI, and Android JNI bridge. The desktop product is
packaged with Tauri and an NSIS installer. The Android product is built from
the android-release project; it is separate from the development harness.

The project keeps the transport, pairing, trust, and feature surfaces in
versioned protocol and capability layers so the desktop and phone can evolve
without making every feature a new connection type. Real-device testing remains
important: successful compilation proves that the package builds, but it does
not prove that a particular Android manufacturer permits background service,
notification, SMS, call-log, storage, or clipboard behavior in the same way.

## Feedback

For ordinary bugs and feature feedback, use the project's issue tracker and
include the Echo version, Windows and Android versions, device model, the
feature involved, and whether the phone and PC were on the same network.

Do not post security reports publicly. Issues involving pairing, trust, the
local control channel, notifications, SMS, call history, clipboard contents, or
the Echo network listener should follow the private reporting guidance in
SECURITY.md.

Thank you for trying Echo. This first public preview establishes the foundation
for a private, direct, and useful phone-to-PC companion: connect once, keep the
important parts of the phone close at hand, and stay in your flow.
