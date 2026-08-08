# Echo — Milestone Roadmap v2
### (aligned to Final Architecture Decisions v1.0, with git version control built in)

This supersedes the milestone list from the earlier architecture review. The crate structure, event architecture, capability negotiation, and the JNI-over-UniFFI decision from your v1.0 document are now reflected throughout. Milestones are renumbered from scratch (M0–M9) to match the new crate boundaries — don't map these onto the old M0–M7 numbering.

---

## 0. Git Strategy (applies to every milestone below)

A few decisions so this doesn't need re-litigating every session:

- **Single `main` branch.** This is a solo, AI-assisted, strictly sequential build — feature branches add merge overhead without a corresponding benefit here. Work happens directly on `main`.
- **One milestone = one commit (or a small tightly-scoped set of commits) + one annotated tag.** The tag is what makes a milestone a real checkpoint: if a later AI session breaks something, you roll back to a tag, not to "some commit a while back."
- **Never commit code that doesn't build and pass its milestone's tests.** This is the same rule the architecture doc already states ("leave the repository in a working state") — the tag is the enforcement mechanism for it.
- **Commit messages follow Conventional Commits** (`feat:`, `refactor:`, `test:`, `chore:`, `fix:`), scoped to the crate touched, e.g. `feat(protocol): packet framing and capability types`.
- **Tags are `milestone-N`**, annotated (`git tag -a`, not lightweight), with the tag message summarizing the milestone's definition-of-done. This gives you a readable `git log --tags` history of the whole project's progression later.
- **`.gitignore`** from Milestone 0 covers `/target`, IDE folders (`.vscode/`, `.idea/`), and later Android build artifacts (`*.apk`, `.gradle/`, `local.properties`).

Every milestone prompt below ends with the exact git commands to run once that milestone's tests pass. Run them as a distinct final step — don't let the AI assistant fold committing into the middle of writing code.

---

## 1. Milestone Overview

| # | Milestone | Crate(s) | Depends on real Android? |
|---|---|---|---|
| M0 | Workspace scaffold + git init | all (stubs) | No |
| M1 | Protocol: packets, framing, capabilities | `protocol` | No |
| M2 | Transport: connection actor (loopback) | `transport`, `desktop` | No |
| M3 | Event architecture (Packet → Event → App) | `transport`, `desktop` | No |
| M4 | Device identity persistence | `transport`, `desktop` | No |
| M5 | UDP discovery (simulated peer) | `transport`, `desktop` | No |
| M6 | Full connect lifecycle | `transport`, `desktop` | No |
| M7 | Reconnection with backoff | `transport`, `desktop` | No |
| M8 | Android JNI bridge skeleton | `android` | Yes (real phone) |
| M9 | Foreground service + real-device MVP | `android`, `desktop` | Yes (real phone) |

**M9 = MVP complete.** Everything from the "Long-Term Features" list (file transfer, clipboard, notifications, SMS, camera/screen, security/pairing/TLS) starts a new roadmap phase after this.

Note the shape: M1–M7 never touch Android at all, per your document's testing strategy (Desktop → Desktop simulator → Protocol verified → Android integration). Android enters only at M8, once the entire protocol/transport/event stack is already proven.

---

## 2. Detailed Milestone Prompts

---

### Milestone 0 — Workspace Scaffold + Git Init

**Why it exists:** Establishes the exact crate boundaries from the v1.0 document and gets version control running before any code exists to lose.

**Implements:** Empty workspace matching the doc's structure exactly; nothing functional yet.

**Does NOT implement:** Any networking, protocol types, or platform code.

**Definition of done:** `cargo build --workspace` succeeds; `git log` shows one commit; `git tag` shows `milestone-0`.

**Prompt:**
> Initialize a git repository at the project root if one doesn't already exist. Create a `.gitignore` covering `/target`, `.vscode/`, `.idea/`, `*.apk`, `.gradle/`, and `local.properties`. Create a Cargo workspace at `echo/` with a root `Cargo.toml` declaring four members under `crates/`: `crates/protocol` (lib), `crates/transport` (lib), `crates/desktop` (bin), `crates/android` (lib, configured with `crate-type = ["cdylib"]` in its `Cargo.toml` since it will eventually be loaded by the JVM via JNI — no JNI code yet, just the crate-type set up correctly). Each crate should have a minimal valid `lib.rs`/`main.rs` — `desktop`'s `main.rs` can just be `fn main() { println!("Echo desktop starting"); }` for now (we'll replace `println!` with `tracing` in Milestone 2, once there's something worth logging). Add a root `README.md` with a one-paragraph project description matching the vision statement from the architecture doc. Confirm `cargo build --workspace` succeeds with no warnings. Do not add `tokio`, `serde`, `tracing`, or any other dependency yet — this milestone is scaffold only.

**Git steps (run after the build succeeds):**
```
git add -A
git commit -m "chore: scaffold Echo workspace (protocol, transport, desktop, android)"
git tag -a milestone-0 -m "Milestone 0: workspace scaffold — builds, no functionality yet"
```

---

### Milestone 1 — Protocol: Packets, Framing, Capabilities

**Why it exists:** The protocol crate is the contract every other crate depends on. Getting the wire format and capability negotiation right — and unit-tested — before any socket touches it is what makes every later milestone safe to build on.

**Implements:**
- `serde` (derive feature), `bincode`, and `uuid` (serde feature) as dependencies of `protocol`.
- A `Packet` enum: `Hello`, `Goodbye`, `Ping`, `Pong`, `DeviceInfo { device_id: Uuid, name: String, platform: Platform, protocol_version: u8, tcp_port: u16, capabilities: Capabilities }`, `Error { message: String }`. Each variant gets an explicit, stable `u8` discriminant assigned by hand (do not rely on enum ordinal, since that silently breaks if variants are reordered later).
- A `Platform` enum (`Windows`, `Android`, with room to add more later — the doc is explicit that the protocol must never assume only these two exist, so don't make this a bool).
- A `Capabilities` bitflag type (use the `bitflags` crate) with flags matching the doc's list: `CLIPBOARD`, `FILE_TRANSFER`, `NOTIFICATIONS`, `SMS`, `BATTERY`, `CAMERA`, `SCREEN_SHARE`. None of these are implemented as features yet — this milestone only defines that a device can *advertise* which it supports.
- Frame encode/decode functions: `encode_frame(packet: &Packet) -> Vec<u8>` producing `[u32 LE length][u8 protocol_version][u8 packet_type][bincode payload]` (length covers version+type+payload), and `decode_frame(bytes: &[u8]) -> Result<Packet, FrameError>`. Define `MAX_FRAME_SIZE: u32 = 16 * 1024 * 1024` and reject any declared length above it in `FrameError::TooLarge` *before* attempting to read/allocate the payload.
- A `PROTOCOL_VERSION: u8` constant, currently `1`.

**Does NOT implement:** Any TCP/UDP code, any connection logic. `desktop` and `android` should not need any code changes this milestone beyond depending on `protocol`.

**Definition of done:** `cargo test -p protocol` passes, covering: round-trip encode→decode for every `Packet` variant; a `Capabilities` test asserting flag combination/checking works as expected (e.g. a `DeviceInfo` with `CLIPBOARD | FILE_TRANSFER` correctly reports each flag present and others absent); a rejection test for a frame whose declared length exceeds `MAX_FRAME_SIZE`.

**Prompt:**
> In `crates/protocol`, add `serde` (with `derive`), `bincode`, `uuid` (with `serde` feature), and `bitflags` as dependencies. Define a `Platform` enum with `Windows` and `Android` variants (derive `Serialize`, `Deserialize`, `Debug`, `Clone`, `Copy`, `PartialEq`), explicitly documented as non-exhaustive in intent even if you don't use `#[non_exhaustive]` yet (a comment noting "more platforms will be added" is fine). Define a `Capabilities` bitflags type using the `bitflags!` macro with flags `CLIPBOARD`, `FILE_TRANSFER`, `NOTIFICATIONS`, `SMS`, `BATTERY`, `CAMERA`, `SCREEN_SHARE`, each as a distinct bit, deriving/implementing `Serialize`/`Deserialize` (the `bitflags` + `serde` combination needs either the crate's serde feature or a manual impl — use whichever your installed `bitflags` version supports). Define a `Packet` enum with variants `Hello`, `Goodbye`, `Ping`, `Pong`, `DeviceInfo { device_id: Uuid, name: String, platform: Platform, protocol_version: u8, tcp_port: u16, capabilities: Capabilities }`, and `Error { message: String }`, deriving `Serialize`, `Deserialize`, `Debug`, `Clone`. Assign each variant an explicit `u8` discriminant via a separate `packet_type_id(&self) -> u8` method or a matching const table — do not rely on `as u8` on the enum itself once payloads differ in size, since that's fragile. Define `pub const PROTOCOL_VERSION: u8 = 1;` and `pub const MAX_FRAME_SIZE: u32 = 16 * 1024 * 1024;`. Implement `encode_frame(packet: &Packet) -> Vec<u8>` writing `[u32 LE total_length][u8 protocol_version][u8 packet_type][bincode-serialized payload]`, where `total_length` covers everything after the length field itself. Implement `decode_frame(bytes: &[u8]) -> Result<Packet, FrameError>` with a `FrameError` enum including at least `TooLarge`, `UnknownPacketType(u8)`, `Deserialize(bincode::Error)`, `Truncated` — check the declared length against `MAX_FRAME_SIZE` before doing anything else with the payload bytes. Write unit tests in `protocol`'s test module: round-trip every `Packet` variant through `encode_frame` then `decode_frame` and assert equality; a test constructing a `Capabilities` value with two flags set and asserting `.contains()` behaves correctly for both present and absent flags; a test calling `decode_frame` with a hand-crafted length prefix exceeding `MAX_FRAME_SIZE` and asserting it returns `FrameError::TooLarge` without panicking.

**Git steps:**
```
git add -A
git commit -m "feat(protocol): packet definitions, frame codec, and capability negotiation types"
git tag -a milestone-1 -m "Milestone 1: protocol crate — packets, framing, capabilities; all round-trip tests passing"
```

---

### Milestone 2 — Transport: Connection Actor (Loopback)

**Why it exists:** Proves the actor-owns-the-socket model from the architecture doc works, over a real (if local) TCP connection, before discovery or the event layer complicate things.

**Implements:**
- `tokio` (full features) as a dependency of `transport` and `desktop`.
- A `ConnectionState` enum: `Idle`, `Connecting`, `Connected`, `Disconnected`. (`Discovering` and `Reconnecting` are added in later milestones — don't add them yet; unused states invite unused-transition bugs.)
- A `Connection` struct/actor in `transport` that owns a `TcpStream`, spawns a read task and a write task, and exposes a `send(&self, packet: Packet)` method backed by an internal `tokio::sync::mpsc` channel to the write task. The read task decodes frames via `protocol::decode_frame` and — for this milestone only — logs what it receives directly (no event layer yet; that's Milestone 3).
- A `--listen` / `--connect` mode in `desktop`'s `main.rs` (plain `std::env::args` check, no CLI framework needed yet) that: `--listen` binds `TcpListener` on `127.0.0.1:7420`, accepts one connection, wraps it in `Connection`; `--connect` dials that address and wraps the resulting stream the same way. Both sides send `Hello` on connect; the connecting side then sends `Ping`, and the listening side responds `Pong`.
- `tracing` + `tracing-subscriber` added to `desktop` (this is the first milestone with anything worth logging), replacing the `println!` from Milestone 0.

**Does NOT implement:** UDP discovery, the event layer, reconnection, capabilities usage, Android.

**Definition of done:** Running `--listen` in one terminal and `--connect` in another (both on localhost) shows, via `tracing` logs, `Hello` exchanged both directions and a `Ping`→`Pong` round trip, then the process can be killed cleanly (Ctrl+C) without panics.

**Prompt:**
> Add `tokio` (features `full`) to `crates/transport` and `crates/desktop`, and `tracing` + `tracing-subscriber` to `crates/desktop`. In `transport`, define `ConnectionState` as an enum with variants `Idle`, `Connecting`, `Connected`, `Disconnected(String)` (carry a reason string for the disconnected case). Define a `Connection` struct that takes ownership of a `tokio::net::TcpStream`, splits it into read/write halves, and spawns two `tokio::task`s: a read loop that continuously reads a 4-byte length prefix then that many bytes, calls `protocol::decode_frame`, and for now just logs the decoded `Packet` via `tracing::info!` (include the packet's variant name in the log, not the full debug dump, to keep logs scannable); and a write loop that receives `Packet`s over an internal `tokio::sync::mpsc::UnboundedReceiver<Packet>`, encodes each with `protocol::encode_frame`, and writes it to the socket. Expose `Connection::send(&self, packet: Packet)` as a thin wrapper that sends into the mpsc channel (cloning the `UnboundedSender` is fine to store on `Connection` itself). Give `Connection` a `state: Arc<tokio::sync::RwLock<ConnectionState>>` or similar shared state cell so external code can inspect the current state; update it to `Connected` once both loops are spawned successfully. In `crates/desktop`'s `main.rs`, initialize a `tracing_subscriber::fmt()` subscriber (env-filter, default `info`), then branch on `std::env::args()`: if the first arg is `--listen`, bind `TcpListener` on `127.0.0.1:7420`, `accept()` once, construct a `Connection` from the stream, then wait to receive a `Hello`-then-`Ping` sequence and respond with `Hello` then `Pong` (you'll need a small amount of manual send-on-receive logic here since the event layer doesn't exist yet — that's fine, it gets replaced in Milestone 3); if the first arg is `--connect`, connect to `127.0.0.1:7420`, construct a `Connection`, send `Hello`, then send `Ping`, and log when `Pong` arrives (again via direct logging in the read loop, not an event system). Run both manually and confirm the log output shows the full exchange, then confirm Ctrl+C on both processes exits cleanly without a panic.

**Git steps:**
```
git add -A
git commit -m "feat(transport): connection actor with async read/write loops over loopback TCP"
git tag -a milestone-2 -m "Milestone 2: transport connection actor — Hello/Ping/Pong verified over loopback"
```

---

### Milestone 3 — Event Architecture (Packet → Event → Application)

**Why it exists:** This is the architectural seam your v1.0 document calls "the fundamental architectural principle of Echo" — features must only ever see `Event`s, never packets or sockets. Getting this right now, while there's only one "feature" (logging), means every future feature (clipboard, files, notifications) plugs into an existing seam instead of requiring networking changes.

**Implements:**
- An `Event` enum in `transport`: `Connected { device_id: Uuid }`, `Disconnected { reason: String }`, `PingReceived`, `PongReceived`, `DeviceInfoReceived { device_id: Uuid, name: String, platform: Platform, capabilities: Capabilities }`, `ErrorReceived { message: String }`. (Note: no `Uuid` is known yet for the very first `Hello` — that's fine, `Connected` fires once `DeviceInfo` — or for this milestone, once the handshake completes — arrives; adjust field presence to whatever's actually knowable at that point in the flow.)
- `Connection`'s read loop now translates each decoded `Packet` into the corresponding `Event` and pushes it to a `tokio::sync::broadcast::Sender<Event>` (broadcast, not mpsc, because multiple subscribers — UI, logging, future plugins — is explicitly called out as a goal) instead of logging the packet directly.
- `desktop`'s `--listen`/`--connect` modes subscribe to the `Connection`'s event broadcast and log *events*, not packets. The direct "respond to Ping with Pong" logic from Milestone 2 moves into an event handler that, on `Event::PingReceived`, calls `connection.send(Packet::Pong)` — i.e., the application layer reacts to events, it does not touch the read loop.

**Does NOT implement:** UDP discovery, capabilities actually gating behavior (they're carried in `DeviceInfoReceived` but nothing reacts to them yet), reconnection, Android.

**Definition of done:** Same manual test as Milestone 2 (Hello/Ping/Pong over loopback), but the `desktop` code doing the responding is now entirely event-driven — verify this by checking that `main.rs`'s connection-handling code contains no `match packet` on a `protocol::Packet`, only `match event` on `transport::Event`.

**Prompt:**
> In `crates/transport`, define an `Event` enum: `Connected { device_id: Uuid }`, `Disconnected { reason: String }`, `PingReceived`, `PongReceived`, `DeviceInfoReceived { device_id: Uuid, name: String, platform: protocol::Platform, capabilities: protocol::Capabilities }`, `ErrorReceived { message: String }` — derive `Debug`, `Clone`. Add `device_id: Option<Uuid>` as a field on `Connection` (starts `None`, set once a `DeviceInfo` or equivalent handshake packet is seen — for now, since we don't have a real handshake sequence yet beyond `Hello`, it's acceptable for `Connected` to fire with a placeholder/None-derived id if `DeviceInfo` hasn't been introduced into the manual test flow; just be consistent and document the limitation in a comment, since Milestone 6 will formalize the real handshake). Change `Connection` to hold a `tokio::sync::broadcast::Sender<Event>` (pick a reasonable channel capacity, e.g. 32) instead of logging packets directly in the read loop; the read loop now does `let packet = protocol::decode_frame(...)?; let event = translate(packet); let _ = event_tx.send(event);` where `translate` is a private function mapping each `Packet` variant to its `Event` equivalent (drop or log-and-ignore any packet type that has no event mapping yet, rather than panicking — e.g. `Packet::Goodbye` maps to `Event::Disconnected`). Expose `Connection::subscribe(&self) -> broadcast::Receiver<Event>` so callers can get their own receiver. In `crates/desktop`'s `main.rs`, remove the direct packet-matching logic from Milestone 2 and replace it with a loop that calls `connection.subscribe()` and does `match event { Event::PingReceived => connection.send(Packet::Pong), Event::PongReceived => tracing::info!("pong received"), Event::Connected { .. } => tracing::info!("connected"), ... }` — every response to network activity must go through this match on `Event`, never a direct check of the decoded `Packet`. Verify by grepping `crates/desktop/src/main.rs` for `Packet::` outside of `connection.send(...)` calls — there should be none in a `match` on something read from the network. Re-run the same manual `--listen`/`--connect` test as Milestone 2 and confirm identical behavior from the log output, now produced by the event-driven path.

**Git steps:**
```
git add -A
git commit -m "refactor(transport): introduce Event layer between packets and application logic"
git tag -a milestone-3 -m "Milestone 3: event architecture — application code reacts to Events, never raw Packets"
```

---

### Milestone 4 — Device Identity Persistence

**Why it exists:** Reconnection (M7) and eventually pairing both need a stable device ID that survives restarts. Cheap now, painful to retrofit once `DeviceInfo` construction is scattered across the codebase.

**Implements:**
- An `IdentityStore` trait in `transport`: `fn get_or_create_device_id(&self) -> Uuid;` — kept as a trait (not a concrete struct) specifically so `desktop` and, later, `android` can each provide a platform-appropriate storage implementation without `transport` knowing anything about filesystems or Android app-private storage. This is the dependency-injection principle from the architecture doc applied concretely.
- A `FileIdentityStore` implementation in `desktop` that reads a UUID from a local file (e.g. `echo_device_id` next to the executable — flag in a code comment that this should move to a proper per-user config directory before any real release, but is fine for MVP) if it exists, or generates and persists a new one if not.
- Wire `FileIdentityStore` into `desktop`'s `main.rs` so the `DeviceInfo` sent during the (still-manual, pre-M6) handshake uses the persisted ID instead of a fresh random one each run.

**Does NOT implement:** Any Android-side identity store (that's part of M8/M9 — `android` crate doesn't exist meaningfully yet), pairing, security.

**Definition of done:** Running `--connect` (or `--listen`) twice in a row logs the *same* device ID both times; deleting the identity file and running again generates a new one.

**Prompt:**
> In `crates/transport`, define a trait `IdentityStore { fn get_or_create_device_id(&self) -> uuid::Uuid; }`. In `crates/desktop`, implement `FileIdentityStore` (a unit struct is fine, or hold a `PathBuf` if you want the location configurable) implementing `IdentityStore`: on `get_or_create_device_id`, check whether a file (default path: a file named `echo_device_id` in the current working directory — add a `// TODO: move to a proper per-user config dir (e.g. %APPDATA%\Echo) before release` comment) exists and contains a valid UUID string; if so, parse and return it; if the file is missing or unparseable, generate a new `Uuid::new_v4()`, write its string form to the file, and return it. Handle the file I/O errors by falling back to logging a warning via `tracing::warn!` and returning a fresh in-memory UUID (don't panic — a device that can't persist its ID should still be able to run, just without stable identity across restarts). In `main.rs`, construct a `FileIdentityStore`, call `get_or_create_device_id()` once at startup, log it at `info` level, and use it wherever `DeviceInfo`'s `device_id` field is constructed in the current (manual, pre-discovery) handshake flow. Test manually: run `--listen` (or `--connect`), note the logged device ID, stop the process, run it again, confirm the same ID is logged; then delete the `echo_device_id` file and confirm a new ID is generated on the next run.

**Git steps:**
```
git add -A
git commit -m "feat(transport,desktop): persistent device identity via IdentityStore trait"
git tag -a milestone-4 -m "Milestone 4: device identity persists across restarts, injected via IdentityStore trait"
```

---

### Milestone 5 — UDP Discovery (Simulated Peer)

**Why it exists:** Validates the discovery half of the protocol in isolation, before it's wired into the connection lifecycle — matching the doc's "Desktop → Desktop simulator → Protocol verified" testing strategy.

**Implements:**
- A `discovery` module in `transport`: a magic byte sequence identifying an Echo discovery request (e.g. `b"ECHO_DISCOVER_V1"` — doesn't need `protocol`'s full frame format, since it's a fixed, tiny, connectionless message); `broadcast_discovery(socket: &UdpSocket)` sends it; `listen_for_discovery(socket: &UdpSocket) -> (SocketAddr, magic bytes)` awaits one.
- A `--discover` mode in `desktop`: opens a UDP socket with `set_broadcast(true)`, sends the discovery magic bytes to the LAN broadcast address every 2 seconds, and listens for a reply. On receiving a reply, decodes it as a `protocol`-framed `DeviceInfo` packet (the *reply* does use full protocol framing, since it carries structured data — only the outbound discovery request itself is a bare magic-byte packet) and logs the discovered device's name, platform, and capabilities, then stops broadcasting.
- A `--simulate-phone` mode in `desktop`: listens for the discovery magic bytes, and on receiving one, sends back a UDP packet containing a `protocol`-framed `DeviceInfo` (using the `FileIdentityStore`-backed identity from M4, a hardcoded name like `"Simulated Phone"`, `Platform::Android`, `PROTOCOL_VERSION`, TCP port `7420`, and some non-empty `Capabilities` for testing, e.g. `CLIPBOARD | NOTIFICATIONS`).

**Does NOT implement:** Actually opening the TCP connection from the discovery result (M6), reconnection, real Android.

**Definition of done:** Running `--simulate-phone` in one terminal and `--discover` in another (same machine or same LAN) shows `--discover` logging the received `DeviceInfo` — name, platform, capabilities — and ceasing its broadcast loop.

**Prompt:**
> In `crates/transport`, add a `discovery` module with a constant `DISCOVERY_MAGIC: &[u8] = b"ECHO_DISCOVER_V1"`, a function `async fn broadcast_discovery(socket: &tokio::net::UdpSocket, broadcast_addr: SocketAddr) -> std::io::Result<()>` that sends `DISCOVERY_MAGIC` to `broadcast_addr` (use `255.255.255.255:<discovery_port>` for MVP — pick and constant-ify a discovery port distinct from the TCP port, e.g. `7421`), and a function `async fn listen_for_discovery(socket: &tokio::net::UdpSocket) -> std::io::Result<SocketAddr>` that reads datagrams in a loop, checks whether the payload matches `DISCOVERY_MAGIC`, and returns the sender's address once it does (ignore and keep listening on any non-matching datagram rather than erroring). In `crates/desktop`'s `main.rs`, add a `--discover` mode: create a `UdpSocket` bound to `0.0.0.0:0` with `set_broadcast(true)` (tokio's `UdpSocket` needs the broadcast socket option set via `socket2` or the equivalent tokio API — use whichever your tokio version exposes), loop sending `broadcast_discovery` every 2 seconds while concurrently listening on the same socket for a reply datagram; once a reply arrives, pass its bytes through `protocol::decode_frame` to get the `DeviceInfo` packet, log the device's name/platform/capabilities via `tracing::info!`, and break out of the broadcast loop (don't send further discovery packets after a reply is received). Add a `--simulate-phone` mode: bind a `UdpSocket` on the discovery port, call `listen_for_discovery` to get the requester's address, construct a `DeviceInfo` packet using `FileIdentityStore` from Milestone 4 for the device ID, a hardcoded `name: "Simulated Phone"`, `platform: Platform::Android`, `protocol_version: PROTOCOL_VERSION`, `tcp_port: 7420`, and `capabilities: Capabilities::CLIPBOARD | Capabilities::NOTIFICATIONS`, encode it with `protocol::encode_frame`, and send it back to the requester's address on the same socket. Test manually: run `--simulate-phone`, then `--discover`, confirm `--discover`'s log shows the simulated phone's name, platform, and both capability flags, and confirm (via added logging or a short sleep-then-check) that no further discovery broadcasts are sent after the reply.

**Git steps:**
```
git add -A
git commit -m "feat(transport,desktop): UDP discovery with capability-carrying DeviceInfo replies"
git tag -a milestone-5 -m "Milestone 5: UDP discovery verified between --discover and --simulate-phone"
```

---

### Milestone 6 — Full Connect Lifecycle

**Why it exists:** Wires M2/M3 (connection actor + events), M4 (identity), and M5 (discovery) into the real, complete state machine — this is the first milestone where "discover → connect → heartbeat → clean disconnect" runs as one continuous flow instead of separate manual test modes.

**Implements:**
- `ConnectionState` gains `Discovering` (was deferred from M2).
- A `ConnectionManager` in `transport` that owns the overall lifecycle: starts in `Discovering`, runs the M5 discovery flow, on receiving a `DeviceInfo` reply transitions to `Connecting` and opens the TCP connection to the advertised `tcp_port`, exchanges `Hello`, transitions to `Connected`, and starts a heartbeat (`Ping` every 5s, `Pong` expected within 10s — timeout handling itself is deferred to M7, this milestone only needs the happy path). Emits `Event::StateChanged { from, to }` in addition to the existing per-packet events, so subscribers can react to lifecycle transitions, not just individual packets.
- `desktop` collapses `--discover`/`--connect`/`--listen` into a single mode driven by `ConnectionManager`, plus keeps `--simulate-phone` as-is (that side doesn't need the full state machine yet — it's standing in for a not-yet-built Android app).
- `--simulate-phone` gains a way to trigger a clean shutdown (e.g. reading a line from stdin sends `Goodbye` and closes) so the full lifecycle including graceful disconnect is exercisable.

**Does NOT implement:** Reconnection after an *unexpected* drop (M7), real Android.

**Definition of done:** Running `--simulate-phone` then the new unified `desktop` mode shows, in order, `StateChanged` events for `Discovering → Connecting → Connected`, at least one heartbeat `Ping`/`Pong` round trip, and — after triggering shutdown on the `--simulate-phone` side — a clean transition to `Disconnected` with the `Goodbye` reason.

**Prompt:**
> In `crates/transport`, add `Discovering` to `ConnectionState`. Create a `ConnectionManager` struct that composes the discovery module (Milestone 5) and `Connection` (Milestone 2/3): its main driver function (e.g. `async fn run(&mut self, event_tx: broadcast::Sender<Event>)`) should: set state to `Discovering` and emit `Event::StateChanged`, run the discovery broadcast loop until a `DeviceInfo` reply is received, set state to `Connecting` and emit `StateChanged`, open a `TcpStream` to the replying device's address on the port from the received `DeviceInfo`, construct a `Connection` from it, send `Hello`, await the peer's `Hello` (or treat the connection's `Event::Connected` — reconcile this with however Milestone 3 currently signals a completed handshake), set state to `Connected` and emit `StateChanged`, then spawn a heartbeat task that sends `Packet::Ping` every 5 seconds. Add `Event::StateChanged { from: ConnectionState, to: ConnectionState }` to the `Event` enum and emit it at each transition above. Note: full timeout-triggered reconnection is explicitly out of scope this milestone — if a `Pong` doesn't arrive, just log a warning for now; Milestone 7 replaces that log with real reconnection logic. In `crates/desktop`'s `main.rs`, replace the separate `--discover`/`--connect`/`--listen` modes with a single mode (name it whatever reads naturally, e.g. `--run` or make it the default with no flag) that constructs a `ConnectionManager`, subscribes to its events, calls `run()`, and logs every `Event` including `StateChanged` transitions by name. Update `--simulate-phone` to read a line from stdin in a background task; on any input, send `Packet::Goodbye` to the connected peer and close the TCP connection cleanly. On the `ConnectionManager` side, receiving `Packet::Goodbye` (via its `Event::Disconnected` translation from Milestone 3) should set state to `Disconnected` and emit `StateChanged`. Test manually: start `--simulate-phone`, start the new unified `desktop` mode, confirm the log shows `Discovering → Connecting → Connected` state changes and at least one heartbeat round trip, then press Enter in the `--simulate-phone` terminal and confirm the other side logs `Connected → Disconnected` with the goodbye reason.

**Git steps:**
```
git add -A
git commit -m "feat(transport,desktop): full connection lifecycle — discovery through clean disconnect"
git tag -a milestone-6 -m "Milestone 6: end-to-end discover->connect->heartbeat->disconnect lifecycle verified"
```

---

### Milestone 7 — Reconnection With Backoff

**Why it exists:** Named as a core MVP requirement in both the original brief and the v1.0 doc ("the user should rarely need to reconnect manually"). This is the last milestone before Android complexity enters the picture.

**Implements:**
- `ConnectionState` gains `Reconnecting`.
- `ConnectionManager` distinguishes an *unexpected* disconnect (heartbeat `Pong` not received within the 10s timeout from M6, or a socket read/write error) from a *clean* one (`Goodbye` received, matching M6's existing path). On unexpected disconnect: transition to `Reconnecting`, emit `StateChanged`, and resume the discovery loop with exponential backoff (start 1s, double each attempt, cap at 30s, ±20% jitter) instead of M5/M6's fixed 2-second interval.
- `Event::ReconnectAttempt { attempt: u32, next_delay: Duration }` added so this is observable, not just inferable from state changes.

**Does NOT implement:** Android, security/pairing.

**Definition of done:** With `--simulate-phone` and the unified `desktop` mode connected (as in M6), killing the `--simulate-phone` process (e.g. Ctrl+C, not the clean-shutdown stdin path) causes the `desktop` side to detect the heartbeat timeout, log `Connected → Reconnecting`, log increasing backoff delays, and — once `--simulate-phone` is restarted — successfully reconnect and log `Reconnecting → Connected` again, all without restarting the `desktop` process.

**Prompt:**
> In `crates/transport`, add `Reconnecting` to `ConnectionState` and `Event::ReconnectAttempt { attempt: u32, next_delay: std::time::Duration }` to `Event`. In `ConnectionManager`'s heartbeat handling (from Milestone 6), replace the "log a warning" placeholder for a missed `Pong` with: mark the connection unexpectedly dead, transition state to `Reconnecting`, emit `StateChanged`, and enter a reconnection loop that mirrors the discovery loop from Milestone 5/6 but with a backoff delay instead of a fixed 2-second interval — track an `attempt: u32` counter starting at 0, compute `delay = min(30s, 1s * 2^attempt)`, apply ±20% random jitter (the `rand` crate is fine to add as a dependency here), emit `Event::ReconnectAttempt` with the attempt number and computed delay before each wait, increment `attempt` after each failed try, and reset it to 0 once a `DeviceInfo` reply is successfully received and the connection is re-established (transitioning back through `Connecting → Connected` exactly as in Milestone 6). Also handle socket-level errors (a read or write returning an `Err`) in `Connection`'s loops by surfacing them up as the same kind of "unexpectedly dead" signal that triggers this path — don't let a socket error just silently end the task. Ensure the existing clean-disconnect path (`Packet::Goodbye`, from Milestone 6) is unaffected and does *not* trigger reconnection — it should still go to a terminal `Disconnected` state. Test manually: connect `--simulate-phone` and the unified `desktop` mode as in Milestone 6's test, then kill `--simulate-phone` with Ctrl+C (not the clean-shutdown stdin path) and confirm `desktop`'s log shows the heartbeat timeout, `Connected → Reconnecting`, and increasing `ReconnectAttempt` delays; restart `--simulate-phone` and confirm `desktop` logs a successful reconnection back to `Connected` without having been restarted itself.

**Git steps:**
```
git add -A
git commit -m "feat(transport): automatic reconnection with exponential backoff and jitter"
git tag -a milestone-7 -m "Milestone 7: unexpected disconnects trigger backoff reconnection; clean disconnects do not"
```

---

### Milestone 8 — Android JNI Bridge Skeleton

**Why it exists:** Your v1.0 doc chose raw JNI over UniFFI for the initial bridge. This milestone proves that bridge works end-to-end with the *smallest possible* surface area — reusing Milestone 5's discovery-listener logic rather than writing new networking code — before any real feature logic runs on a phone. Raw JNI has real footguns (thread attach/detach, exception propagation across the boundary, global vs local references) and this milestone exists specifically to hit those footguns on a trivial function, not on the full connection lifecycle.

**Implements:**
- `jni` crate as a dependency of `crates/android` (the `crate-type = ["cdylib"]` setup from M0 is what makes this loadable by the JVM).
- A single exported JNI function, e.g. `Java_com_echo_android_EchoBridge_startDiscoveryListener`, that: attaches the calling thread properly (or confirms it's already attached, since JNI calls from Java are already on an attached thread — the attach/detach concern mainly matters if you ever spawn a *new* native thread that calls back into Java, which this milestone should avoid to keep things simple), calls into `transport::discovery::listen_for_discovery` reusing Milestone 5's code as-is, and returns the requester's IP as a Java `String` once one discovery request is received.
- A minimal Android app: one `Activity`, one button, calling `EchoBridge.startDiscoveryListener()` on a background coroutine (JNI calls block, so this must not run on the main/UI thread), logging the result via `Log.d`.
- `System.loadLibrary(...)` wiring so the Kotlin side actually loads the compiled `android` crate's `.so`.

**Does NOT implement:** The full `ConnectionManager`/reconnection flow on Android, a foreground service, replying with `DeviceInfo` (this milestone only proves the bridge can *receive* a discovery request and hand a result back to Kotlin — not send a reply yet).

**Definition of done:** Installing the minimal Android app on a real phone, tapping the button, and running `--discover` from the desktop on the same LAN results in the phone's Logcat showing the desktop's IP address, proving a Rust function driven by real UDP traffic successfully returned a value across the JNI boundary to Kotlin.

**Prompt:**
> In `crates/android`, add the `jni` crate as a dependency (pick a version compatible with your target Android NDK/API level — check what's current, since `jni` crate APIs have shifted across major versions). Write a single exported function following the JNI naming convention `Java_<package_with_underscores>_<ClassName>_<methodName>` — use package `com.echo.android` and class `EchoBridge`, so the function is `Java_com_echo_android_EchoBridge_startDiscoveryListener`, with signature `extern "system" fn(env: JNIEnv, _class: JClass) -> jstring`. Inside it: create a `tokio` runtime (a `current_thread` or small multi-thread runtime constructed on demand is fine — don't try to share a global runtime across calls yet, that's an optimization for later), and within it call `transport::discovery::listen_for_discovery` (from Milestone 5) on a UDP socket bound to the discovery port, blocking until a discovery request arrives; once you have the requester's `SocketAddr`, convert its IP to a Rust `String`, then convert that to a `jstring` via `env.new_string(...)` and return `.into_raw()`. Wrap the whole body in error handling that catches any panic or `Result::Err` and returns an empty Java string rather than letting a panic unwind across the JNI boundary (unwinding across FFI is undefined behavior — use `std::panic::catch_unwind` or ensure your logic returns `Result` all the way out and you convert `Err` to a safe fallback before crossing back into JNI). Configure `crates/android/Cargo.toml`'s `[lib]` section with `crate-type = ["cdylib"]` if not already set from Milestone 0, and set up cross-compilation for at least `aarch64-linux-android` (add the target via `rustup target add aarch64-linux-android` and configure the NDK linker paths — document the exact `.cargo/config.toml` linker settings you use, since this is the kind of thing that silently breaks between machines). Separately, create a minimal Android Studio project with package `com.echo.android`: one `MainActivity` with a single button, a Kotlin object `EchoBridge` with `external fun startDiscoveryListener(): String` and a companion `init { System.loadLibrary("android") }` (matching whatever your compiled `.so`'s name ends up being — Rust's `cdylib` output naming and JNI's `loadLibrary` expectations need to line up, typically `lib<name>.so` loaded as `<name>`). On button tap, launch a coroutine (`lifecycleScope.launch(Dispatchers.IO)`) that calls `EchoBridge.startDiscoveryListener()` and logs the result via `Log.d("Echo", result)` — this must not run on the main thread since the JNI call blocks. Build the Rust `android` crate for `aarch64-linux-android`, place the resulting `.so` in the Android project's `jniLibs/arm64-v8a/` folder, build and install the Android app on a real device on the same LAN as your desktop machine, tap the button, run `--discover` from `crates/desktop` (from Milestone 6) on the desktop, and confirm Logcat on the phone shows the desktop's IP address.

**Git steps:**
```
git add -A
git commit -m "feat(android): raw JNI bridge exposing transport discovery listener to Kotlin"
git tag -a milestone-8 -m "Milestone 8: JNI bridge proven end-to-end — Kotlin receives a value computed from real UDP traffic"
```

---

### Milestone 9 — Foreground Service + Real-Device MVP

**Why it exists:** This is the MVP as originally scoped: two *real* devices discover, connect, exchange packets, disconnect, and reconnect — with no simulation on either side. It also resolves the Android background-execution risk flagged from the start: a bare `Activity` gets suspended by Doze/App Standby, so sustained listening needs a foreground service.

**Implements:**
- An Android foreground service (with the required `AndroidManifest.xml` declaration and a persistent notification) that owns the JNI-driven lifecycle instead of the throwaway `Activity` from M8.
- Full JNI exposure of `ConnectionManager`'s phone-side responsibilities: replying to discovery with a real `DeviceInfo` (using an Android-appropriate `IdentityStore` implementation — app-private storage via `Context.getFilesDir()`, passed down to Rust, rather than M4's file-next-to-executable approach), accepting the resulting TCP connection, participating in the heartbeat, and handling reconnection — reusing `ConnectionManager` from M6/M7 as-is rather than reimplementing lifecycle logic in Kotlin.
- End-to-end validation on a real LAN between the real Android app and the M7 `desktop` build (no more `--simulate-phone`).

**Does NOT implement:** Anything from the "Long-Term Features" list — file transfer, clipboard, notifications, security/pairing, TLS, multiple simultaneous devices. All explicitly out of scope until a new roadmap phase begins after this milestone.

**Definition of done:** Manual end-to-end test on a real LAN: start the Android foreground service, start the `desktop` binary, confirm `Connected` in both sides' logs; toggle Wi-Fi off and back on on the phone (or kill/restart the desktop process) and confirm automatic reconnection without manually restarting the other side. **This is the MVP acceptance test** — once it passes, tag it distinctly from the milestone sequence as the MVP checkpoint.

**Prompt:**
> Extend the `crates/android` JNI surface from Milestone 8 to expose the phone-side responsibilities needed for `ConnectionManager` (from Milestones 6–7) to run on Android: an `AndroidIdentityStore` implementing `transport::IdentityStore` that receives an app-private storage path from Kotlin (via a JNI parameter, since Rust can't call `Context.getFilesDir()` itself) and persists the device UUID there instead of M4's file-next-to-executable approach; a JNI function (e.g. `Java_com_echo_android_EchoBridge_startEchoService(env, class, storage_path: JString)`) that constructs the phone-side of the lifecycle — listen for discovery requests, reply with a real `DeviceInfo` (name, `Platform::Android`, capabilities, and the persisted identity), accept the resulting TCP connection, and run the same `ConnectionManager` heartbeat/reconnection logic from Milestones 6–7 (the phone side doesn't need to *initiate* discovery the way desktop does, but it does need the same `Connected`/`Reconnecting` state handling for when the desktop side reconnects after a drop). This function should run until the service is stopped, not return after one connection — restructure it as a loop that returns to listening after a disconnect, mirroring `ConnectionManager`'s own reconnection loop. On the Android/Kotlin side, replace Milestone 8's single-`Activity`-plus-button structure with a foreground `Service`: declare it in `AndroidManifest.xml` with the appropriate foreground service type (`android:foregroundServiceType="dataSync"` or the closest applicable category — check current Android API requirements for this, they've tightened across recent API levels), post a persistent low-priority notification when the service starts ("Echo is running" is sufficient text), and call `EchoBridge.startEchoService(filesDir.absolutePath)` from a background coroutine owned by the service's lifecycle rather than an `Activity`'s. Start the service from a minimal `Activity` (a single "Start Echo" button is enough — this is still not the real app UI, just enough to trigger the service for testing). Build and install on a real Android device. Run the Milestone 7 `desktop` binary (its unified discover-and-connect mode) on a Windows machine on the same LAN. Validate: (1) desktop discovers and connects to the real phone, both sides log `Connected`; (2) toggle the phone's Wi-Fi off then on, and confirm both sides detect the drop and automatically reconnect without either process being restarted; (3) separately, kill and restart the `desktop` process while the phone service keeps running, and confirm the phone-side listener accepts the new discovery request and reconnects. All three must pass without manual intervention beyond the described toggles.

**Git steps:**
```
git add -A
git commit -m "feat(android,desktop): foreground service + real-device end-to-end lifecycle"
git tag -a milestone-9 -m "Milestone 9: real Android device <-> desktop, full lifecycle including reconnection"
git tag -a v1.0.0-mvp -m "Echo MVP complete: two real devices discover, connect, exchange packets, disconnect, and reconnect automatically"
```

Note the extra `v1.0.0-mvp` tag alongside `milestone-9` — this is the one worth being able to find quickly months from now without counting through milestone numbers.

---

## 3. What Happens After M9

Nothing from the "Long-Term Features" list gets designed in detail here — that's a deliberate scope boundary, not an oversight. When you're ready to start on the first real feature (clipboard sync is the natural first pick — smallest surface area, and it exercises the `Capabilities` negotiation and `Event` architecture built in M1–M3 for the first time with something other than `Ping`/`Pong`), that's a new roadmap document, built the same way: milestone-by-milestone, each tagged, starting from a clean `v1.0.0-mvp` checkout.
