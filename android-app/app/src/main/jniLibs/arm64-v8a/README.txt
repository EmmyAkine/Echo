This folder holds the prebuilt Rust .so for the arm64 Android ABI.

Copy the cross-compiled library here BEFORE building/installing the app:

    copy target\aarch64-linux-android\release\libecho_android.so
        -> android-app\app\src\main\jniLibs\arm64-v8a\libecho_android.so

(Same name: libecho_android.so — matches System.loadLibrary("echo_android").)
