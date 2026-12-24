# Android porting status

This document tracks the Android port of Veloren in this fork. The work is isolated on the `android-port` branch; the upstream-derived `master` branch is left unchanged.

## Current status

**Status: native entry point added; Android build and lifecycle remain unverified; no APK yet.**

The repository is a Rust workspace (edition 2024) with the Voxygen client in `voxygen/`. Its manifest currently declares, among other dependencies:

- `winit = 0.30` in the manifest; `Cargo.lock` currently resolves `winit 0.30.13`
- `wgpu = 27`
- `cpal = 0.18`
- `kira = 0.12`
- `gilrs = 0.11`
- desktop-oriented UI and platform integrations

These declarations do not establish that the complete client already builds or runs on Android. Each platform-sensitive dependency and the application entry point must be checked before claiming Android support.

## Target device constraints

Initial test target: Tecno Spark Go 1, 3 GB physical RAM (reported by the project owner).

The exact ABI, Android API level, available graphics backends, and Vulkan driver capabilities have not yet been measured on the device. Do not assume Vulkan is available or that the device has enough memory for a usable game session.

## Work required

1. **Device and toolchain discovery**
   - Confirm the device ABI (expected ARM64, but verify with Android diagnostics).
   - Record Android API level and graphics capabilities.
   - Select a compatible Android NDK and Rust target.

2. **Native application integration**
   - Establish an Android entry point and lifecycle integration (for example, the supported `winit` Android integration with its required Android activity glue).
   - Add Android manifest, package metadata, permissions, and native library packaging.
   - Handle pause/resume, surface recreation, and activity shutdown correctly.

3. **Dependency compatibility**
   - Audit audio (`cpal` / `kira`), gamepad input (`gilrs`), clipboard, dialogs, file paths, and other platform-specific code.
   - Disable or replace unsupported optional integrations through explicit target-specific configuration.
   - Verify the graphics backend supported by the actual device; test GLES/Vulkan rather than assuming either works.

4. **Build and package**
   - Add a reproducible Android CI build only after the native entry point and dependency configuration exist.
   - Produce and install a debug APK; a Rust cross-compiled library alone is not an APK.
   - Keep CI artifacts clearly labelled as experimental until installation and launch are verified.

5. **Runtime validation**
   - First render a minimal scene and verify input, audio, lifecycle, and memory use.
   - Then test asset loading, authentication, and connection to a server.
   - Add touch controls and a launcher only after the game client can start reliably.

## Important limitations

- No Android APK is produced by this initial tracking change.
- A successful Rust cross-compilation is not proof that the Android application launches.
- The 3 GB device may require substantial reductions in graphics quality, view distance, and background memory use; feasibility remains unproven.
- The official desktop build configuration must remain intact while Android work is developed separately.

## Continuous integration

An experimental GitHub Actions workflow (`.github/workflows/android-check.yml`) now runs `cargo check` for `aarch64-linux-android` with default desktop features disabled. This is a dependency/platform compatibility probe only: it does not create an APK, and a successful check would not prove that the app can launch. The first run must be inspected for actual compiler diagnostics before choosing the next code changes.

## Source audit (2026-12-24)

The first source-level Android audit confirms that the current desktop startup cannot simply be reused as an Android launcher:

- `voxygen/src/main.rs` remains the conventional desktop `fn main()`. Android startup now has a separate implementation in `voxygen/src/android.rs`.
- `voxygen/src/window.rs` retains its desktop constructor and exposes `Window::new_with_active_event_loop(...)`. Android startup invokes it from the deferred initializer after Winit reports `resumed`. Surface destruction/recreation across later pause/resume cycles remains unimplemented.
- Winit's `android-native-activity` and `android-game-activity` features are opt-in. The first ARM64 check failed inside `android-activity 0.6.1` because neither feature was enabled (the crate intentionally emits a compile error without selecting one activity implementation). The manifest now enables `android-native-activity` for Winit as the lowest-friction initial packaging path; this still does not add the required app entry point or `cdylib` package. Winit 0.30.13 re-exports its matching `android-activity` API at `winit::platform::android::activity`, so application code should use that re-export rather than adding an independently versioned glue crate.
- `voxygen/src/run.rs` has now been migrated from the closure-based `event_loop.run(...)` API to Winit 0.30's `ApplicationHandler` callbacks (`new_events`, `window_event`, `device_event`, `about_to_wait`, and `exiting`). It also contains an Android-only `run_android(AndroidApp, initialize)` bootstrap that supplies the `AndroidApp` to Winit's event-loop builder and defers the `GlobalState` initializer until `resumed`. This is an intermediate lifecycle integration: `run_android` defers `GlobalState` creation until the first `resumed`, using the active-event-loop window constructor. Recreating the renderer/window after a later suspend/resume still needs work. Android requires an `AndroidApp` from `android_main()` to be passed to `EventLoopBuilderExtAndroid::with_android_app`; the matching glue version is `android-activity 0.6` (the current lockfile resolves `0.6.1`) (prefer winit's `platform::android::activity` re-export to avoid duplicate glue versions). The Android library is configured as a `cdylib` and selects `android-native-activity`.
- Winit's 0.30 migration guidance requires Android windows/render surfaces to be created from the active event loop, normally in `ApplicationHandler::resumed`, and managed across suspend/resume. The current deprecated pre-run `event_loop.create_window(...)` path is therefore not an acceptable Android lifecycle implementation. A real port needs an application-handler-based startup/lifecycle refactor, not just an `android_main` wrapper.
- The Wayland window-attribute block is now excluded on Android (commit `d1b9bfaa`). This removes one incorrect platform cfg, but does not implement Android window creation.
- `voxygen` directly depends on `cpal`, `kira`, `gilrs`, `window_clipboard`, and `open`. Each needs a target-specific compatibility decision; disabling default features alone does not remove all of these direct dependencies.

The Android `android_main` now initializes app-private storage, settings, profile, localization and Tokio, then calls the Winit Android bootstrap. Android audio is deliberately disabled until a mobile backend is validated. The existing asset loader requires filesystem paths, so the APK build packages the repository assets plus a generated file manifest; first launch streams those assets into app-private storage and points `VELOREN_ASSETS` at the extracted directory. This uses additional storage and makes first launch slower, but avoids loading the entire asset set into RAM. The Gradle NativeActivity project and an experimental ARM64 APK workflow are now present. The first implementation creates the game window on the first `resumed`, but does not yet rebuild it after surface loss. Touch controls and on-device validation remain outstanding.

## Next engineering milestone

Complete the ARM64 dependency check and the first APK workflow. Fix compiler errors from both native compilation and Gradle packaging. Then validate installation, asset extraction, renderer startup, lifecycle surface recreation, and memory use on the target phone before beginning touch controls.
