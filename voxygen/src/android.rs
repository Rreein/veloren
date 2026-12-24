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
use std::{path::PathBuf, sync::Arc};
use tracing::{info, warn};
use winit::{
    event_loop::ActiveEventLoop,
    platform::android::activity::AndroidApp,
};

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
