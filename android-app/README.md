# Echo — Android app (Milestone 8: JNI bridge skeleton)

Minimal Android Studio project for `com.echo.android`. It loads the Rust
`crates/android` cdylib and calls one JNI function that listens on the Echo
discovery port and reports the first desktop it hears from.

## Layout

| Path | Purpose |
|---|---|
| `app/src/main/java/com/echo/android/EchoBridge.kt` | `object` that loads `libecho_android.so` and declares the `external fun startDiscoveryListener()` |
| `app/src/main/java/com/echo/android/MainActivity.kt` | One button; runs the JNI call on a background coroutine and shows/logs the result |
| `app/src/main/jniLibs/arm64-v8a/` | Where the cross-compiled `.so` must be placed |
| `../crates/android/` | The Rust crate that compiles to `libecho_android.so` |

## One-time prerequisite

- Rust `aarch64-linux-android` target:
  `rustup target add aarch64-linux-android`
- An Android **NDK** installed via Android Studio's SDK Manager.
- Edit `../.cargo/config.toml`: point the one `linker` line at YOUR NDK clang
  (typically `%LOCALAPPDATA%\Android\Sdk\ndk\<version>\toolchains\llvm\prebuilt\windows-x86_64\bin\aarch64-linux-android24-clang.cmd`).

## Build the Rust library

```powershell
cargo build -p android --target aarch64-linux-android --release
```

Copy the output into the app (from the repo root):

```powershell
Copy-Item target\aarch64-linux-android\release\libecho_android.so `
          android-app\app\src\main\jniLibs\arm64-v8a\libecho_android.so
```

## Build + install the app

Open the `android-app` folder in **Android Studio** (it will sync Gradle 8.7 /
AGP 8.2.2). With a phone connected via USB debugging, Run ▶ on the `app`
configuration.

## Milestone 8 test

1. On the phone, tap **Start Echo Discovery Listener** (status → "Listening…").
2. On the PC, broadcast a discovery request — run the desktop's default mode
   (it broadcasts every 2 s):
   ```powershell
   target\debug\desktop.exe
   ```
   (The phone does **not** reply in M8; it only reports the requester's IP.)
3. Expected result: the phone status text shows
   `Discovered desktop from IP: <pc-ip>`, and Logcat has
   `D/Echo: Discovered desktop from IP: <pc-ip>`.

**This is the full milestone: a Rust function driven by real UDP traffic
returned a value across the JNI boundary to Kotlin.**
