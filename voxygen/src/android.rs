//! Android NativeActivity entry point and deferred Voxygen initialization.

use crate::{
    GlobalState,
    audio::AudioFrontend,
    cli,
    panic_handler,
    profile::Profile,
    run,
    scene::terrain::SpriteRenderContext,
    settings::{AudioOutput, Settings, get_fps},
    window::Window,
};
use chrono::Utc;
use common::clock::Clock;
use i18n::LocalizationHandle;
use std::{
    ffi::CString,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::Arc,
};
use tracing::{info, warn};
use winit::{
    event_loop::ActiveEventLoop,
    platform::android::activity::AndroidApp,
};


/// Materialize APK assets into app-private storage for Veloren's existing
/// filesystem-backed asset loader. Files are streamed one at a time to avoid
/// holding the asset pack in memory on low-RAM devices.
fn prepare_assets(app: &AndroidApp, assets_dir: &Path) {
    let canary = assets_dir.join("common/canary.canary");
    if let Ok(contents) = std::fs::read_to_string(&canary) {
        if contents.starts_with("VELOREN_CANARY_MAGIC") {
            return;
        }
    }

    let manager = app.asset_manager();
    let manifest_name = CString::new("veloren-assets.list").unwrap();
    let mut manifest = manager
        .open(&manifest_name)
        .expect("APK is missing veloren-assets.list");
    let mut entries = String::new();
    manifest
        .read_to_string(&mut entries)
        .expect("Failed to read packaged asset manifest");

    for entry in entries.lines().filter(|entry| !entry.is_empty()) {
        let relative = Path::new(entry);
        if relative.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        }) {
            panic!("Invalid path in packaged asset manifest: {entry}");
        }

        let destination = assets_dir.join(relative);
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)
                .unwrap_or_else(|error| panic!("Failed to create asset directory: {error}"));
        }

        let asset_name = CString::new(entry)
            .unwrap_or_else(|_| panic!("Invalid NUL byte in asset path: {entry}"));
        let mut source = manager
            .open(&asset_name)
            .unwrap_or_else(|error| panic!("Failed to open APK asset {entry}: {error}"));
        let mut output = std::fs::File::create(&destination)
            .unwrap_or_else(|error| panic!("Failed to create asset {entry}: {error}"));
        std::io::copy(&mut source, &mut output)
            .unwrap_or_else(|error| panic!("Failed to extract asset {entry}: {error}"));
        output
            .flush()
            .unwrap_or_else(|error| panic!("Failed to flush asset {entry}: {error}"));
    }

    let contents = std::fs::read_to_string(&canary)
        .expect("Extracted Veloren assets are missing the canary file");
    if !contents.starts_with("VELOREN_CANARY_MAGIC") {
        panic!("Packaged Veloren assets failed canary validation (check Git LFS checkout)");
    }
}

/// Android's NativeActivity entry point. The game state is built only after
/// Winit reports a resumed activity and provides an active event loop.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub fn android_main(app: AndroidApp) {
    use clap::Parser;

    let Some(app_data_dir) = app.internal_data_path() else {
        panic!("Android did not provide an internal application data directory");
    };
    let userdata_dir = app_data_dir.join("veloren");
    let assets_dir = userdata_dir.join("assets");
    prepare_assets(&app, &assets_dir);
    // The existing Veloren asset loader is filesystem-backed. Point it at the
    // app-private extracted copy before any asset cache can be initialized.
    unsafe {
        std::env::set_var("VELOREN_ASSETS", &assets_dir);
    }
    let config_dir = userdata_dir.join("voxygen");
    let logs_dir = config_dir.join("logs");
    std::fs::create_dir_all(&logs_dir).expect("Failed to create Voxygen log directory");

    let now = Utc::now();
    let log_filename = format!("{}_voxygen.log", now.format("%Y-%m-%d"));
    let _guards = common_frontend::init_stdout(Some((&logs_dir, &log_filename)));
    panic_handler::set_panic_hook(log_filename, logs_dir);
    info!("Starting Voxygen on Android");
    info!("Using userdata dir at: {}", userdata_dir.display());

    let mut settings = Settings::load(&config_dir);
    // Android audio output is disabled until the mobile audio backend has
    // been validated on-device.
    settings.audio.output = AudioOutput::Off;
    settings.display_warnings();

    let args = cli::Args::parse();
    let profile = Profile::load(&config_dir);
    let mut i18n =
        LocalizationHandle::load(&settings.language.selected_language).unwrap_or_else(|error| {
            let selected_language = &settings.language.selected_language;
            warn!(
                ?error,
                ?selected_language,
                "Impossible to load language: change to the default language (English) instead.",
            );
            i18n::REFERENCE_LANG.clone_into(&mut settings.language.selected_language);
            LocalizationHandle::load_expect(&settings.language.selected_language)
        });
    i18n.set_english_fallback(settings.language.use_english_fallback);

    use common::consts::MIN_RECOMMENDED_TOKIO_THREADS;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let cores = num_cpus::get();
    let tokio_runtime = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads((cores / 4).max(MIN_RECOMMENDED_TOKIO_THREADS))
            .thread_name_fn(|| {
                static ATOMIC_ID: AtomicUsize = AtomicUsize::new(0);
                let id = ATOMIC_ID.fetch_add(1, Ordering::SeqCst);
                format!("tokio-voxygen-{}", id)
            })
            .build()
            .expect("Failed to create Tokio runtime"),
    );

    let result = run::run_android(app, move |event_loop: &ActiveEventLoop| {
        create_global_state(
            event_loop,
            userdata_dir,
            config_dir,
            settings,
            profile,
            i18n,
            tokio_runtime,
            args,
        )
    });

    if let Err(error) = result {
        panic!("Android event loop failed: {error}");
    }
}

#[allow(clippy::too_many_arguments)]
fn create_global_state(
    event_loop: &ActiveEventLoop,
    userdata_dir: PathBuf,
    config_dir: PathBuf,
    settings: Settings,
    profile: Profile,
    i18n: LocalizationHandle,
    tokio_runtime: Arc<tokio::runtime::Runtime>,
    args: cli::Args,
) -> GlobalState {
    let window = Window::new_with_active_event_loop(&settings, &tokio_runtime, event_loop)
        .unwrap_or_else(|error| panic!("Failed to create Android game window: {error:?}"));
    let clipboard = crate::ui::ice::Clipboard::connect(window.window());
    let lazy_init = SpriteRenderContext::new(window.renderer_mut());

    #[cfg(feature = "egui-ui")]
    let egui_state = crate::ui::egui::EguiState::new(&window);

    #[cfg(feature = "discord")]
    let discord = if settings.networking.enable_discord_integration {
        crate::discord::Discord::start(&tokio_runtime)
    } else {
        crate::discord::Discord::Inactive
    };

    GlobalState {
        userdata_dir,
        config_dir,
        audio: AudioFrontend::no_audio(),
        profile,
        window,
        tokio_runtime,
        #[cfg(feature = "egui-ui")]
        egui_state,
        lazy_init,
        clock: Clock::new(std::time::Duration::from_secs_f64(
            1.0 / get_fps(settings.graphics.max_fps) as f64,
        )),
        settings,
        info_message: None,
        #[cfg(feature = "singleplayer")]
        singleplayer: crate::singleplayer::SingleplayerState::None,
        i18n,
        clipboard,
        clear_shadows_next_frame: false,
        #[cfg(feature = "discord")]
        discord,
        args,
    }
}
