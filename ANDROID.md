# Android debug pilot

This Tauri 2 project uses the desktop release lookup, console rules, MBR validation and patched FAT implementation. It targets Android 8.0 or later. Its only writable target is a private cache file in debug builds or when built with the explicit `android-pilot` feature. The USB Host plugin can request access to mass-storage readers and inspect each supported interface and logical unit. It reports capacity and counts non-empty entries in the first sector's MBR table. It never issues a block write to USB. Do not distribute this build as a working hardware flasher.

## Build

Use JDK 17, Android SDK 36, platform tools, NDK r27c, Rust with the Android targets below and Tauri CLI 2. Set JAVA_HOME, ANDROID_HOME and NDK_HOME. From the repository root run

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo tauri android build --debug --apk -t x86_64 aarch64 armv7
```

The Gradle debug signature is for testing only. The APK goes under `src-tauri/gen/android/app/build/outputs/apk/universal/debug/`. Never commit a keystore. Desktop tests run with `cargo test --manifest-path src-tauri/Cargo.toml` on Linux with Tauri development dependencies and mtools installed.

### Compact ARM64 test build

```sh
CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_PROFILE_RELEASE_OPT_LEVEL=s \
  cargo tauri android build --apk --split-per-abi --features android-pilot -t aarch64
```

The optimized build needs `android-pilot` to expose the same fixture and simulator as debug. The feature grants no hardware write access. Use the arm64 release APK under `app/build/outputs/apk/`. Align it with `zipalign -P 16` before signing with `apksigner` and the local Android debug key. Check the APK with `apksigner verify --verbose --print-certs`. The certificate fingerprint must match the universal debug build. Run `aapt dump badging` and verify that only `arm64-v8a` is listed.

## Test

1. Select **Flash card**, **R36S Original**, **Use test image**, skip the overlay and select **Virtual card**. Confirm, cancel during writing and retry. Confirm that the verification pass finishes. The 16 MiB fixture has a real MBR and FAT, with no bootable OS.
2. Use **Change display** with a generated .dtbo. The file picker grants access to that document. The operation changes only the panel overlay and reads the result back.
3. Repeat with an AISLPC model. The display step should be skipped. A local .img, .img.gz or .img.xz needs space for the private copy, the staged boot prefix and the virtual output. Downloaded images require a published SHA-256. A partial transfer can resume only with a matching hash, range and total.
4. Connect an OTG reader on the reader screen, grant permission, check every slot and compare capacity with the card. Disconnect and reconnect. If the reader stays connected during a card swap, tap **Refresh**. The test button always targets the virtual card.

Keep the app in the foreground. Checkpoints in the app cache are best effort and can be evicted by Android. The app compares the entire previously written prefix before continuing. Choosing another source creates a fresh operation. Background service, physical writing, hardware reconnect recovery and release signing remain outside this pilot.
