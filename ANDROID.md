# Android debug pilot

This Tauri 2 project uses the desktop release lookup, console rules, MBR validation and patched FAT implementation. It targets Android 8.0 or later. Only debug builds provide a virtual card in private cache. Physical flashing requires the separate `android-usb` feature. The USB Host plugin can request access to mass-storage readers and inspect each supported interface and logical unit. It reports capacity and counts non-empty entries in the first sector's MBR table. USB is read-only by default. Hardware writing is experimental and needs device testing.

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
  cargo tauri android build --apk --split-per-abi --features android-usb -t aarch64
```

The optimized build excludes the sample image and virtual card. Use the arm64 release APK under `app/build/outputs/apk/`. Align it with `zipalign -P 16` before signing with `apksigner` and the local Android debug key. Check the APK with `apksigner verify --verbose --print-certs`. The certificate fingerprint must match the universal debug build. Run `aapt dump badging` and verify that only `arm64-v8a` is listed.

## Opt-in USB test

Build the compact APK above with `--features android-usb`. Use a spare microSD. The USB writer erases data. Select a real image, choose the physical slot and check the reader, slot and capacity on the confirmation screen. A separate checkbox is required. Panel-only operations and the fixture stay on the simulator.

The scan records the USB identity, LUN, capacity and SHA-256 of sector zero behind a single-use token. The writer reclaims the same interface after image preparation and rechecks geometry and sector zero before writing. Two cards with identical geometry and sector zero can still look alike. Never swap cards between scanning and writing.

The transport uses Android's claimed USB file descriptor on a blocking worker. Only Bulk-Only SCSI targets with 512-byte sectors and READ CAPACITY(10) geometry are writable. The 0xffffffff sentinel is rejected. The writer sends up to 128 KiB per WRITE(10), checks command status, requests cache synchronization and rereads the complete prepared image for SHA-256 verification. A reader reporting unsupported cache synchronization still needs a matching readback. Each command wrapper (CBW) has a five-second timeout. Each data transfer and the status wrapper (CSW) have a 30-second timeout per USB ioctl. On ioctl failure, the error screen shows the phase and errno, including 110 for timeout and 19 for a missing device. The USB row also reports protocol failures as `phase:...` and SCSI sense data as `sense:KEY/ASC/ASCQ` in hexadecimal.

A failed command with transient sense data allows up to five attempts, with waits of 100, 200, 400 and 800 ms. Invalid status or phase errors allow one Bulk-Only reset and one retry after clearing both endpoint halts. Before replaying a write, the flasher checks capacity and sector zero again and reuses the same bytes and LBA. A transport timeout, short write, media change or failed identity check stops the operation. Cancellation takes effect between commands. A partial card is unusable until flashed again. A new job always requires a new selection and confirmation and starts from zero.

Image writes and verification reads can recover from EPROTO (71), EPIPE (32) and EILSEQ (84) during DATA or CSW. The flasher requests USBDEVFS_RESET on the claimed descriptor of a single-interface reader. If Android denies or lacks that operation, or the device has multiple interfaces, it resets the claimed Bulk-Only interface and clears both halts. A disconnect ends the job. After reset, capacity must still match and sector zero must match the image. During the first write only, the original sector fingerprint is also valid if the write never reached the card. Each replay uses the same chunk and LBA. The USB row reports recoveries, limited to five per chunk and 50 across both passes.

The AISLPC RG43H PRO uses the image's required `extlinux.conf.rg43h-pro`. Set `ARCHR_AISLPC_GZ` and run `cargo test --manifest-path src-tauri/Cargo.toml --lib rg43h_release_uses_its_own_boot_profile -- --ignored` to check the staged config and DTB.

During an operation the foreground window requests that the display stay on. A partial wake lock protects CPU work through download, preparation, writing and verification. It is released on completion, failure, cancellation or activity teardown, with a two-hour fallback timeout. Keep the app visible and the reader connected.

Keep versionName at the pilot release version and increment `bundle.android.versionCode` in `src-tauri/tauri.android.conf.json` for each new test APK. The Android frontend is built from `mobile/`. On the first launch of a new version code, the WebView clears cached resources.

Run `cargo test --manifest-path src-tauri/Cargo.toml --lib usb_` for simulated transport tests. For a full release test, set ARCHR_ORIGINAL_GZ to an Original .img.gz in a writable directory and run the same command with `usb_original_release_round_trip -- --ignored --nocapture` in place of `usb_`. Allow RAM for the raw image. With Chromium and playwright-core installed, run `node tests/android-usb.cjs` for the confirmation flow.

## Debug simulator tests

1. Select **Flash card**, **R36S Original**, **Use test image**, skip the overlay and select **Virtual card**. Confirm, cancel during writing and retry. Confirm that the verification pass finishes. The 16 MiB fixture has a real MBR and FAT, with no bootable OS.
2. Use **Change display** with a generated .dtbo. The file picker grants access to that document. The operation changes only the panel overlay and reads the result back.
3. Repeat with an AISLPC model. The display step should be skipped. A local .img, .img.gz or .img.xz needs space for the private copy, the staged boot prefix and the virtual output. Downloaded images require a published SHA-256. A partial transfer can resume only with a matching hash, range and total.
4. Connect an OTG reader on the reader screen, grant permission, check every slot and compare capacity with the card. Disconnect and reconnect. If the reader stays connected during a card swap, tap **Refresh**. The test button always targets the virtual card.

Keep the app in the foreground. Checkpoints in the app cache are best effort and can be evicted by Android. The app compares the entire previously written prefix before continuing. Choosing another source creates a fresh operation. Resume applies only to the virtual card. Background service, hardware reconnect recovery and release signing remain outside this pilot.
