# Echo — Project Development Summary

> A cross-platform transport layer for a device-to-device "companion" protocol,
> built in Rust and exposed to Android via JNI. This document summarises **every
> milestone completed so far (M0 → M9)**, the architecture, the real environment
> it runs on, the issues hit and fixed along the way, and how to reproduce the
> working state.

**Status snapshot:** Milestone 9 complete and verified end-to-end on a real
device. The desktop's `desktop.exe` successfully discovers, connects to, and
heartbeats with a physical **Echo Phone** (Android) over Wi-Fi, and reconnects
automatically when the phone's Wi-Fi is toggled or the desktop process is
restarted. Git tags `milestone-0` … `milestone-9` mark each verified state.

### Resuming in a fresh Cline instance
This document is written to be a full context handoff. In a new instance,
point Cline at this repo and use a first message like:

> Read `PROJECT_SUMMARY.md`, then the workspace layout under `crates/` and
> `android-app/`. Milestone 9 (desktop ⇄ Android discovery, connect,
> heartbeat, and reconnection) is complete and verified. Confirm you
> understand the architecture in §2 and the environment in §6 before
> suggesting the next milestone (§8 lists the candidates).

The doc plus the live source is enough to resume without the old conversation:
every milestone, environment detail, build command, and known issue is here,
and the code itself remains the ground truth for signatures and constants.

---

## 1. Project layout

Cargo workspace with four crates + one Android Studio app.

```
Echo/
├── Cargo.toml                    # workspace root (protocol, transport, desktop, android)
├── .cargo/config.toml            # NDK linker paths for aarch64-linux-android
├── echo-milestone-roadmap-v2.md  # original milestone specification
├── crates/
│   ├── protocol/                 # wire contract: Packet, framing codec, capabilities
│   │   └── src/lib.rs
│   ├── transport/                # actor that owns the socket + lifecycle
│   │   └── src/
│   │       ├── lib.rs            # Connection, Event, IdentityStore, ports
│   │       ├── discovery.rs      # UDP discover/reply helpers
│   │       ├── manager.rs        # ConnectionManager: discover→connect→heartbeat→reconnect
│   │       └── phone.rs          # shared "phone role" (M9)
│   ├── desktop/
│   │   └── src/
│   │       ├── main.rs           # unified lifecycle mode + --simulate-phone
│   │       └── identity.rs       # FileIdentityStore
│   └── android/
│       └── src/
│           ├── lib.rs            # JNI bridge (EchoBridge)
│           └── logcat.rs         # Rust tracing → Android Logcat
└── android-app/                  # dev/companion harness (Echo Test)
    └── app/src/main/
        ├── AndroidManifest.xml
        ├── java/com/echo/android/
        │   ├── MainActivity.kt   # Start / Stop buttons + on-screen status log
        │   ├── EchoService.kt    # foreground service owning the phone role
        │   ├── EchoBridge.kt     # external JNI declarations + EchoStatusListener
        │   └── EchoLog.kt        # on-screen UI sink (singleton)
        └── res/values/
            ├── strings.xml
            └── themes.xml        # Theme.Echo (AppCompat) for the Activity
```

### Key constants
| Name | Value | Meaning |
| --- | --- | --- |
| `TCP_PORT` | `7420` | Echo TCP connections (advertised in `DeviceInfo`) |
| `DISCOVERY_PORT` | `7421` | UDP discovery |
| `DISCOVERY_MAGIC` | `ECHO_DISCOVER_V1` | raw UDP probe bytes |
| `PROTOCOL_VERSION` | `1` | wire protocol version |
| `MAX_FRAME_SIZE` | `16 MiB` | frames bigger than this are rejected pre-read |
| Heartbeat interval | 5 s | Ping every 5 s; 10 s without proof ⇒ dead |

---

## 2. Architecture overview

The design has a clean layering seam that grew milestone by milestone:

```
┌────────────────────────────────────────────────────────────┐
│  App layer (desktop main.rs / Android EchoService+JNI)     │
│  reacts to Events only — never touches sockets or packets  │
└───────────────────────────────┬────────────────────────────┘
                                │ Event (broadcast channel)
┌───────────────────────────────▼────────────────────────────┐
│  Transport layer                                             │
│   • Connection          — actor owning one TcpStream         │
│   • ConnectionManager   — lifecycle: discover→connect→…      │
│   • phone::run_phone    — passive side (M9, shared)          │
│   • discovery           — UDP probe/reply                    │
└───────────────────────────────┬────────────────────────────┘
                                │ Packet (framed codec)
┌───────────────────────────────▼────────────────────────────┐
│  Protocol layer (protocol crate)                            │
│   • Packet enum, encode_frame / decode_frame                │
│   • Capabilities bitflags, Platform, PROTOCOL_VERSION       │
└────────────────────────────────────────────────────────────┘
```

- **`protocol`** has no sockets and no I/O — a device's protocol compliance is
  proven entirely by these types and their round-trip tests.
- **`transport`** owns the socket and translates every received `Packet` into an
  `Event`, fanned out over a broadcast channel. Applications consume events.
- **`IdentityStore`** (trait) persists a stable device UUID so advertisements
  identify a device consistently across restarts — implemented for desktop
  (`FileIdentityStore`) and Android (`AndroidIdentityStore` in app-private files).

### The two roles
| Role | Who runs it | Behaviour |
| --- | --- | --- |
| **Manager** | desktop unified mode | broadcasts discovery, collects replies, dials TCP, sends `Hello`, heartbeats, reconnects on drop |
| **Phone** | Android device **and** desktop `--simulate-phone` | listens for discovery, replies `DeviceInfo`, accepts TCP, sends `Hello`, answers `Ping→Pong`, sends `Goodbye` on shutdown |

> **M9 dedup (option a):** both the Android device and the desktop
> `--simulate-phone` mode run the *identical* `transport::phone::run_phone`, so
> the simulator and the real device can never drift apart.

---

## 3. Milestones M0 → M7 (transport & desktop)

### M0 — Workspace scaffold
Created the cargo workspace with four crates (`protocol`, `transport`,
`desktop`, `android`). Tag: `milestone-0`.

### M1 — Protocol crate
`Packet` enum (`Hello`, `Goodbye`, `Ping`, `Pong`, `DeviceInfo`, `Error`),
`Capabilities` bitflags (`CLIPBOARD, FILE_TRANSFER, NOTIFICATIONS, SMS,
BATTERY, CAMERA, SCREEN_SHARE`), `Platform` enum, `PROTOCOL_VERSION`,
`MAX_FRAME_SIZE`, and the `encode_frame` / `decode_frame` framing codec
(fixed wire layout `length | version | type | bincode payload`). Extensive
unit tests cover round-trips, truncation, oversize frames, bad protocol
version, unknown packet type, and type-byte mismatch. Tag: `milestone-1`.

### M2 — Connection actor
`transport::Connection::from_stream` splits a TCP stream into read/write
tasks: the read loop decodes frames and emits events; the write loop encodes
and writes queued packets in order. Proved over loopback TCP. Tag:
`milestone-2`.

### M3 — Event layer seam
Every received packet is translated into an `Event` (`Connected`,
`Disconnected`, `PingReceived`, `PongReceived`, `DeviceInfoReceived`,
`ErrorReceived`, plus manager-emitted `StateChanged` / `ReconnectAttempt`) and
fanned out over a `broadcast::channel`. Feature logic now reacts to `Event`s,
never raw packets or sockets — the architectural seam of the whole project.
Tag: `milestone-3`.

### M4 — Persistent identity
Introduced the `IdentityStore` trait and `FileIdentityStore` for the desktop
(persists a UUID in `./echo_device_id`; on invalid contents it regenerates).
The loaded ID is logged at startup, giving every `DeviceInfo` a stable
identity across restarts. Tag: `milestone-4`.

### M5 — UDP discovery
`transport::discovery`: a bare `ECHO_DISCOVER_V1` magic probe as the
connectionless request, and a **framed `DeviceInfo` reply** (carrying
`device_id`, `name`, `platform`, `protocol_version`, `tcp_port`,
`capabilities`). `broadcast_discovery`, `listen_for_discovery`, and
`send_device_info` handle each side. Tag: `milestone-5`.

### M6 — Full lifecycle: discovery → clean disconnect
Introduced `ConnectionManager` composing discovery + connection. Subscribing
desktop observes state transitions, connects, and (via the manager) drives the
`Idle → Discovering → Connecting → Connected` path, then a session loop where
a manager-sent `Hello` completes the handshake and a clean `Goodbye` ends the
lifecycle. The desktop binary's default (unified) mode runs it. Tag:
`milestone-6`.

### M7 — Automatic reconnection
`ConnectionManager` treats a clean `Goodbye` as **terminal** (never
reconnects) but anything else (heartbeat timeout / socket error) triggers the
reconnect loop (`Connected → Reconnecting → … → Connected`) with
**exponential backoff capped at 30 s plus ±20% jitter** (`backoff_delay`),
emitting `ReconnectAttempt` before each wait. Added `Default` impl. Tag:
`milestone-7`.

---

## 4. Milestones M8 → M9 (Android / JNI)

### M8 — Raw JNI bridge
First Android integration. A single exported JNI function
`Java_com_echo_android_EchoBridge_startDiscoveryListener(env, _class) -> jstring`
blocked on the UDP discovery port (reusing M5's `listen_for_discovery`) and
returned the requester's IP to Kotlin. Exposed via `EchoBridge` (Kotlin object
with `System.loadLibrary("echo_android")`) and a `MainActivity` button. Wrapped
in `catch_unwind` so a panic never unwinds across FFI. Tag: `milestone-8`.

**M8 field fixes (needed to get it building/launching):**
- **NDK cross-compile config** — `.cargo/config.toml` pointed at the installed
  NDK `30.0.15729638` clang linker for `aarch64-linux-android`.
- **Kotlin init order** — `TAG` was declared *after* the `init` block used it;
  moved it above the block so property initialization order is valid.
- **AppCompat theme** — `AppCompatActivity` threw
  `IllegalStateException: You need to use a Theme.AppCompat theme`; added
  `res/values/themes.xml` (`Theme.Echo` parented to
  `Theme.AppCompat.DayNight.DarkActionBar`) and pointed the manifest at it.

**M8 verification:** real desktop UDP probe received, desktop IP returned across
JNI to Kotlin and logged (`Discovered desktop from IP: 192.168.1.183`), the
`.so` loaded cleanly.

### M9 — Shared phone lifecycle in a foreground service
The big one. Option (a) **deduplication**: created the shared
`transport::phone` module holding the entire passive "phone role" — answer UDP
discovery with a `DeviceInfo` reply, accept the manager-initiated TCP
connection, send `Hello`, answer `Ping→Pong`, send `Goodbye` on clean shutdown,
and return to listening after a disconnect. The desktop `--simulate-phone` mode
now calls the **same** `run_phone`, so simulator and device share one
implementation.

Android side:
- **`AndroidIdentityStore`** persists the device UUID to app-private storage
  (`filesDir/echo_device_id`) — Rust can't call `Context.getFilesDir()` itself,
  so Kotlin supplies the path via JNI parameter.
- **JNI surface changed** to `startEchoService(storagePath, listener)` and
  `stopEchoService()` — Rust spawns a background thread (`echo-phone-role`) that
  runs `run_phone`, plus an optional `EchoStatusListener` callback so the same
  lifecycle lines surface in the UI.
- **Foreground `Service`** (`EchoService`) with a low-priority notification and
  `android:foregroundServiceType="dataSync"`.
- **Manifest** gained `FOREGROUND_SERVICE` +
  `FOREGROUND_SERVICE_DATA_SYNC` permissions.
- **`MainActivity`** is now a minimal dev launcher: **Start Echo** / **Stop
  Echo** buttons plus a scrollable **on-screen status log** beneath them
  (mirrors the Rust lifecycle lines, bounded ~300 lines).
- **Observability** — `crates/android/src/logcat.rs` bridges Rust `tracing`
  events into Android Logcat under the `Echo` tag (previously every Rust log on
  the device was silently dropped; Android has no console).

**M9 verification (real device):**
- Phone Logcat (`tag Echo`) showed the full conversation:
  `phone role ready` → `received discovery request`
  `requester=192.168.1.183:64690` → `sent DeviceInfo reply` → `accepted TCP
  connection` → `manager handshake complete` → `received Ping; replying Pong`
  (every 5 s).
- Desktop console showed the matching manager side: discovered `Echo Phone`
  (`device_id=88976df8-…`, `platform=Android`, `tcp_port=7420`, caps
  `CLIPBOARD | NOTIFICATIONS`), `connected`, then ongoing heartbeat
  `sent Ping` / `pong received` (5 s cadence). Two-way link proven.

---

## 5. Development environment

| Item | Value |
| --- | --- |
| Host OS | Windows 11 |
| Android Studio | **Koala Feature Drop 2024.1.2** (Build #AI-241.18034.62, JBR 17.0.11) |
| Rust targets | host (Windows) + `aarch64-linux-android` |
| NDK | `30.0.15729638` (installed via SDK Manager) |
| SDK platforms | `android-34`, `android-35` |
| Build-tools | `34.0.0`, `35.0.0` |
| AGP / Gradle | AGP `8.2.2` / Gradle wrapper `8.7` |
| Android Gradle config | `compileSdk 34`, `minSdk 24`, `targetSdk 34`, Java/Kotlin 11 |
| Key Rust deps | `jni 0.21`, `tokio 1` (rt-multi-thread/net/sync), `uuid`, `bincode`, `serde`, `bitflags`, `tracing`/`tracing-subscriber`, `rand`, `log` |

> One SDK root, two platforms and two build-tools — *not* two separate SDKs.
> The occasional "SDK XML file of version 4" warning from AS is a benign
> version skew between AS's SDK parser and a newer `sdkmanager`; it does not
> affect sync or builds.


---

## 6. How to reproduce the working state

### Build the Rust workspace (host)
```powershell
cd C:\Users\Emmy2\RustroverProjects\Echo
cargo build --workspace
```

### Cross-compile the Android `.so` (needs NDK already present)
```powershell
rustup target add aarch64-linux-android
cargo build -p android --target aarch64-linux-android --release
# place the result where the app expects it:
Copy-Item target\aarch64-linux-android\release\libecho_android.so `
          android-app\app\src\main\jniLibs\arm64-v8a\libecho_android.so -Force
```

The linker is set in `.cargo/config.toml` to
`...\Sdk\ndk\30.0.15729638\toolchains\llvm\prebuilt\windows-x86_64\bin\aarch64-linux-android24-clang.cmd`.

### Install & test on the phone
1. Phone connected with USB debugging; PC + phone on the same LAN (watch for
   router AP-isolation blocking the UDP broadcast).
2. Open `android-app` in Android Studio **Koala**, let Gradle sync, then
   **Run ▶** (this installs the cleaned `.so` + service).
3. Tap **Start Echo** → "Echo is running" notification appears.
4. On the PC run `target\debug\desktop.exe` — it discovers, connects, and
   heartbeats with the phone.
5. **Stop Echo** to shut the role down cleanly.

Verify via:
- **Desktop console:** `discovered device device_id=… name=Echo Phone
  platform=Android`, `connected`, then `heartbeat: sent Ping` / `pong received`.
- **Phone Logcat** filter `tag:Echo`: `phone role ready …`, `sent DeviceInfo
  reply`, `manager handshake complete`, `received Ping; replying Pong`.
- **Phone on-screen log:** mirrors the same lifecycle lines under the buttons.

---

## 7. Issues encountered & resolved

| # | Issue | Root cause | Fix |
| --- | --- | --- | --- |
| 1 | `gradle` not on PATH | wrapper-only install | use wrapper via AS/`gradlew`; keep AGP 8.2.2 + Gradle 8.7 |
| 2 | "two SDKs" confusion | one SDK root, two platforms (34/35) & build-tools (34.0.0/35.0.0) | no action needed; normal |
| 3 | SDk XML v4 warning in AS | AS parser vs newer `sdkmanager` schema | benign; ignore / align versions later |
| 4 | no NDK installed | never added via SDK Manager | installed NDK `30.0.15729638` |
| 5 | `Variable 'TAG' must be initialized` | Kotlin init-order: `TAG` declared below `init` block that used it | moved `TAG` above the `init` block |
| 6 | `Theme.AppCompat` crash | `AppCompatActivity` + raw Material theme | added `Theme.Echo` (AppCompat) + manifest `theme` |
| 7 | `startForegroundService` needs API 26 (min 24) | API level mismatch | `ContextCompat.startForegroundService` |
| 8 | zero Rust logs visible on device | Android has no console; tracing dropped | `logcat.rs` routes tracing → Logcat (`Echo` tag) |
| 9 | heartbeats not on the on-screen UI log | on-screen `EchoLog` mirrors only status-sink lines (deliberate, to avoid 5 s flooding) | heartbeats *are* in Logcat; UI can be enabled on request |

---

## 8. Current status & next steps

**Done and verified:** M0–M9. Desktop ⇄ real Android device link works through
discovery → connect → heartbeat, with clean shutdown, and reconnection is
verified **on-device**: toggling the phone's Wi-Fi off/on (and restarting the
desktop process) both drop and auto-reconnect through the manager's backoff +
jitter loop without restarting either side.

**Not yet implemented** (out of scope so far / natural next milestones):
- **M10+**: notifications, clipboard / file transfer / SMS / battery / camera /
  screen-share capabilities (feature flags already exist in `Capabilities`,
  but are not wired to behaviour yet).
- Real (non-dev) release companion app — this `android-app` is the dev harness
  ("Echo Test") with in-app status log; a separate polished app would use the
  same `transport`/JNI surface.
- Per-user config-dir identity on desktop (currently `./echo_device_id`; TODO in
  `identity.rs`).

**Suggested next action:** proceed to the first real capability milestone (e.g.
clipboard or notifications), reusing the verified discovery → connect →
heartbeat → reconnect pipeline as the transport backbone.

