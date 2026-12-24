# Android porting status

This document tracks the Android port of Veloren in this fork. The work is isolated on the `android-port` branch; the upstream-derived `master` branch is left unchanged.

## Current status

**Status: investigation / not yet buildable as an Android app.**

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

- `voxygen/src/main.rs` is a conventional desktop `fn main()`. It parses process CLI arguments, initializes desktop-oriented logging/configuration, constructs the window, and calls the game loop.
- `voxygen/src/window.rs` retains its desktop constructor, and now also exposes `Window::new_with_active_event_loop(...)` so window/renderer construction can be invoked from `ApplicationHandler::resumed`. The Android bootstrap is not yet called by a native activity entry point; the initializer closure must create the window through this method and then construct `GlobalState`. The bootstrap currently initializes once on the first `resumed`; full surface destruction/recreation on suspend/resume remains to be implemented.
- Winit's `android-native-activity` and `android-game-activity` features are opt-in. The first ARM64 check failed inside `android-activity 0.6.1` because neither feature was enabled (the crate intentionally emits a compile error without selecting one activity implementation). The manifest now enables `android-native-activity` for Winit as the lowest-friction initial packaging path; this still does not add the required app entry point or `cdylib` package. Winit 0.30.13 re-exports its matching `android-activity` API at `winit::platform::android::activity`, so application code should use that re-export rather than adding an independently versioned glue crate.
- `voxygen/src/run.rs` has now been migrated from the closure-based `event_loop.run(...)` API to Winit 0.30's `ApplicationHandler` callbacks (`new_events`, `window_event`, `device_event`, `about_to_wait`, and `exiting`). It also contains an Android-only `run_android(AndroidApp, initialize)` bootstrap that supplies the `AndroidApp` to Winit's event-loop builder and defers the `GlobalState` initializer until `resumed`. This is an intermediate event-loop refactor, not yet Android lifecycle support: the current `Window` and `GlobalState` are still constructed before `run_app`. A new active-event-loop constructor exists in `window.rs`, but startup does not yet defer construction until `resumed`. Android requires an `AndroidApp` from `android_main()` to be passed to `EventLoopBuilderExtAndroid::with_android_app`; the matching glue version is `android-activity 0.6` (the current lockfile resolves `0.6.1`) (prefer winit's `platform::android::activity` re-export to avoid duplicate glue versions). The Android library also needs a `cdylib` target and an activity feature (`android-native-activity` or `android-game-activity`).
- Winit's 0.30 migration guidance requires Android windows/render surfaces to be created from the active event loop, normally in `ApplicationHandler::resumed`, and managed across suspend/resume. The current deprecated pre-run `event_loop.create_window(...)` path is therefore not an acceptable Android lifecycle implementation. A real port needs an application-handler-based startup/lifecycle refactor, not just an `android_main` wrapper.
- The Wayland window-attribute block is now excluded on Android (commit `d1b9bfaa`). This removes one incorrect platform cfg, but does not implement Android window creation.
- `voxygen` directly depends on `cpal`, `kira`, `gilrs`, `window_clipboard`, and `open`. Each needs a target-specific compatibility decision; disabling default features alone does not remove all of these direct dependencies.

Do not add a placeholder `android_main` that cannot construct the existing game state. The next implementation should separate reusable client initialization from the desktop `main()`, make the application handler own deferred `GlobalState` initialization, call the active-event-loop window constructor from `resumed`, introduce the exact winit Android activity glue required by the locked version, and recreate/destroy the render surface across pause/resume. Touch controls and APK packaging follow only after that path compiles.

## Next engineering milestone

Complete the ARM64 dependency check against the new `ApplicationHandler` refactor and use its compiler diagnostics to choose further target-specific dependency changes. Then extract reusable Voxygen startup, defer window/renderer construction to `ApplicationHandler::resumed`, add the Android entry point and `cdylib` packaging, and only then produce an installable APK.
