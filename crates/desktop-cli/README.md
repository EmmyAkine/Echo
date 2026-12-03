# Echo desktop CLI

`echo-cli` is the installed local-control client for the running Echo desktop
process. Its Rust package and source binary are named `desktop-cli`.
It does not create an Android connection, own pairing, or start a second normal
`EchoApp` lifecycle. The GUI remains the authoritative owner of connection and
transfer state.

## Usage

```powershell
cargo run -p desktop-cli -- --status
cargo run -p desktop-cli -- --list "/storage/emulated/0"
cargo run -p desktop-cli -- --push "C:\Users\Ada Lovelace\photo.jpg"
cargo run -p desktop-cli -- --pull "/storage/emulated/0/photo.jpg"
cargo run -p desktop-cli -- --notify "Echo test" "Hello from the desktop"
cargo run -p desktop-cli -- --pull "/storage/emulated/0/photo.jpg" --background
cargo run -p desktop-cli -- --shell
cargo run -p desktop-cli -- --status --json
```

The interactive shell accepts quoted and Unicode paths:

```text
list "/storage/emulated/0/My Photos"
push "C:\Users\Ada Lovelace\photo.jpg" "/Download/photo.jpg"
transfer status <transfer-id>
transfer cancel <transfer-id>
notify "Echo test" "Hello from the desktop"
```

Transfers can also be managed from another CLI process:

```powershell
echo-cli --transfer-status <transfer-id>
echo-cli --transfer-pause <transfer-id>
echo-cli --transfer-resume <transfer-id>
echo-cli --transfer-cancel <transfer-id>
```

`push` and `pull` wait for completion by default and show live progress. Add
`--background` (or `--async`) to return immediately with a transfer ID. The
interactive shell starts transfers in the background so `transfer status`,
`transfer pause`, `transfer resume`, and `transfer cancel` remain available at
the prompt.

## Control protocol

The GUI exposes a loopback-only, versioned control endpoint at
`127.0.0.1:7430`. Commands use bounded line framing, request IDs, escaped
fields, and authoritative terminal transfer events. Directory listings are
returned as JSON. Event subscriptions use bounded queues; stalled subscribers
are removed rather than retained indefinitely.

The owner record contains a per-GUI capability token. A client must validate the
owner record and complete a real `STATUS` request before issuing commands.
Legacy unauthenticated owner records are rejected. The token protects against
casual local spoofing; same-user processes that can read the temporary owner
file remain within the local-user trust boundary.

## Send a notification

Use the notify command to send a notification to the connected Android phone
through the running desktop application's authenticated local-control channel:

    echo-cli --notify "Build complete" "The desktop release build finished."

The title and body are required. The phone must be connected, Android must allow
Echo to post notifications, and background restrictions must not stop the
Android service. This command does not create a second phone connection.

## Exit codes

Human mode renders status and directory listings as readable summaries and
tables, with colored headings, success states, warnings, and failures when the
output is an interactive terminal. Add `--json` to emit a versioned
machine-readable envelope. Progress is never written to stdout in JSON mode.
Color is automatically disabled for redirected output; set `NO_COLOR=1` (or
`ECHO_NO_COLOR=1`) to disable it explicitly. The interactive shell uses an
`echo>` prompt and colored event lines.

| Code | Meaning |
| ---: | --- |
| 0 | Success |
| 1 | General failure |
| 2 | Invalid arguments |
| 3 | GUI unavailable |
| 4 | Android disconnected |
| 5 | Permission denied |
| 6 | File or path error |
| 7 | Transfer failure |
| 8 | Control protocol failure |
| 9 | Operation canceled |

## Limitations

- The GUI must be running for normal CLI operation.
- Pairing remains GUI-owned.
- The current GUI transfer engine serializes active push/pull work.
- The normal automated suite does not require a physical Android device.

## Validation

```powershell
cargo check --workspace
cargo test --workspace
```
