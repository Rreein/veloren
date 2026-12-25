use crate::{
    Direction, GlobalState, PlayState, PlayStateResult,
    menu::main::MainMenuState,
    settings::get_fps,
    ui,
    window::{Event, EventLoop},
};
use common_base::{prof_span, span};
use std::{mem, time::Duration};
use tracing::debug;
use winit::event_loop::ActiveEventLoop;

#[cfg(target_os = "android")]
pub fn run_android<F>(
    android_app: winit::platform::android::activity::AndroidApp,
    initialize: F,
) -> Result<(), winit::error::EventLoopError>
where
    F: FnOnce(&ActiveEventLoop) -> GlobalState,
{
    use winit::platform::android::EventLoopBuilderExtAndroid;

    let mut builder = EventLoop::builder();
    builder.with_android_app(android_app);
    let event_loop = builder.build()?;
    let mut app = AndroidBootstrap {
        initialize: Some(initialize),
        game: None,
    };
    event_loop.run_app(&mut app)
}

#[cfg(target_os = "android")]
struct AndroidBootstrap<F> {
    initialize: Option<F>,
    game: Option<GameApplication>,
}

#[cfg(target_os = "android")]
impl<F> winit::application::ApplicationHandler for AndroidBootstrap<F>
where
    F: FnOnce(&ActiveEventLoop) -> GlobalState,
{
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.game.is_none() {
            if let Some(initialize) = self.initialize.take() {
                let global_state = initialize(event_loop);
                self.game = Some(GameApplication::new(global_state));
            }
        }
    }

    fn new_events(
        &mut self,
        event_loop: &ActiveEventLoop,
        cause: winit::event::StartCause,
    ) {
        if let Some(game) = self.game.as_mut() {
            winit::application::ApplicationHandler::new_events(game, event_loop, cause);
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: winit::window::WindowId,
        event: winit::event::WindowEvent,
    ) {
        if let Some(game) = self.game.as_mut() {
            winit::application::ApplicationHandler::window_event(
                game, event_loop, window_id, event,
            );
        }
    }

    fn device_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        device_id: winit::event::DeviceId,
        event: winit::event::DeviceEvent,
    ) {
        if let Some(game) = self.game.as_mut() {
            winit::application::ApplicationHandler::device_event(
                game, event_loop, device_id, event,
            );
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(game) = self.game.as_mut() {
            winit::application::ApplicationHandler::about_to_wait(game, event_loop);
        }
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(game) = self.game.as_mut() {
            winit::application::ApplicationHandler::exiting(game, event_loop);
        }
    }
}

pub fn run(
    global_state: GlobalState,
    mut event_loop: EventLoop,
) -> Result<(), winit::error::EventLoopError> {
    let mut app = GameApplication::new(global_state);
    event_loop.run_app(&mut app)
}

struct GameApplication {
    global_state: GlobalState,
    states: Vec<Box<dyn PlayState>>,
    // Preserve the existing workaround for platforms that report mouse motion
    // only every other event-loop cycle.
    polled_twice: bool,
}

impl GameApplication {
    fn new(mut global_state: GlobalState) -> Self {
        let mut states: Vec<Box<dyn PlayState>> =
            vec![Box::new(MainMenuState::new(&mut global_state))];
        states.last_mut().map(|current_state| {
            current_state.enter(&mut global_state, Direction::Forwards);
            let current_state = current_state.name();
            debug!(?current_state, "Started game with state");
        });

        Self {
            global_state,
            states,
            polled_twice: false,
        }
    }

    fn process_window_event(&mut self, event: winit::event::WindowEvent) {
        let window_id = self.global_state.window.window().id();
        let wrapped_event = winit::event::Event::WindowEvent {
            window_id,
            event: event.clone(),
        };

        #[cfg(feature = "egui-ui")]
        {
            let enabled_for_current_state =
                self.states.last().is_some_and(|state| state.egui_enabled());

            // Only send events to the egui UI when it is being displayed.
            if enabled_for_current_state
                && self.global_state.settings.interface.egui_enabled()
            {
                let response = self
                    .global_state
                    .egui_state
                    .winit_state
                    .on_window_event(self.global_state.window.window(), &event);
                if response.consumed {
                    return;
                }
            }
        }

        // Window owns resize deduplication and renderer/UI resize synchronization.
        if !matches!(event, winit::event::WindowEvent::Resized(_)) {
            let window = &mut self.global_state.window;
            if let Some(event) =
                ui::Event::try_from(&wrapped_event, window.window(), window.modifiers())
            {
                window.send_event(Event::Ui(event));
            }
            if let winit::event::Event::WindowEvent { event, .. } = &wrapped_event
                && let Some(event) =
                    ui::ice::window_event(event, window.scale_factor(), window.modifiers())
            {
                window.send_event(Event::IcedUi(event));
            }
        }

        if let winit::event::WindowEvent::Focused(focused) = &event {
            self.global_state.audio.set_master_volume(if *focused {
                self.global_state.settings.audio.master_volume.get_checked()
            } else {
                self.global_state
                    .settings
                    .audio
                    .inactive_master_volume_perc
                    .get_checked()
                    * self.global_state.settings.audio.master_volume.get_checked()
            });
        }

        self.global_state
            .window
            .handle_window_event(event, &mut self.global_state.settings);
    }

    fn process_device_event(
        &mut self,
        device_id: winit::event::DeviceId,
        event: winit::event::DeviceEvent,
    ) {
        let wrapped_event = winit::event::Event::DeviceEvent {
            device_id,
            event: event.clone(),
        };
        if let Some(event) = ui::Event::try_from(
            &wrapped_event,
            self.global_state.window.window(),
            self.global_state.window.modifiers(),
        ) {
            self.global_state.window.send_event(Event::Ui(event));
        }
        self.global_state.window.handle_device_event(event);
    }
}

impl winit::application::ApplicationHandler for GameApplication {
    fn resumed(&mut self, _event_loop: &winit::event_loop::ActiveEventLoop) {}

    fn new_events(
        &mut self,
        event_loop: &winit::event_loop::ActiveEventLoop,
        _cause: winit::event::StartCause,
    ) {
        event_loop.set_control_flow(winit::event_loop::ControlFlow::Poll);
        prof_span!(_span, "Process Events");
    }

    fn window_event(
        &mut self,
        _event_loop: &winit::event_loop::ActiveEventLoop,
        _window_id: winit::window::WindowId,
        event: winit::event::WindowEvent,
    ) {
        span!(_guard, "Handle WindowEvent");
        self.process_window_event(event);
    }

    fn device_event(
        &mut self,
        _event_loop: &winit::event_loop::ActiveEventLoop,
        device_id: winit::event::DeviceId,
        event: winit::event::DeviceEvent,
    ) {
        span!(_guard, "Handle DeviceEvent");
        self.process_device_event(device_id, event);
    }

    fn about_to_wait(&mut self, event_loop: &winit::event_loop::ActiveEventLoop) {
        if self.polled_twice {
            handle_main_events_cleared(
                &mut self.states,
                event_loop,
                &mut self.global_state,
            );
        }
        prof_span!(_span, "Poll Winit");
        self.polled_twice = !self.polled_twice;
    }

    fn exiting(&mut self, _event_loop: &winit::event_loop::ActiveEventLoop) {
        // Save any unsaved changes to settings and profile.
        self.global_state
            .settings
            .save_to_file_warn(&self.global_state.config_dir);
        self.global_state
            .profile
            .save_to_file_warn(&self.global_state.config_dir);
    }
}

fn handle_main_events_cleared(
    states: &mut Vec<Box<dyn PlayState>>,
    event_loop: &ActiveEventLoop,
    global_state: &mut GlobalState,
) {
    span!(guard, "Handle MainEventsCleared");
    // Screenshot / Fullscreen toggle
    global_state
        .window
        .resolve_deduplicated_events(&mut global_state.settings, &global_state.config_dir);
    // Run tick here

    // What's going on here?
    // ---------------------
    // The state system used by Voxygen allows for the easy development of
    // stack-based menus. For example, you may want a "title" state
    // that can push a "main menu" state on top of it, which can in
    // turn push a "settings" state or a "game session" state on top of it.
    // The code below manages the state transfer logic automatically so that we
    // don't have to re-engineer it for each menu we decide to add
    // to the game.
    let mut exit = true;
    while let Some(state_result) = states.last_mut().map(|last| {
        let events = global_state.window.fetch_events(&mut global_state.settings);
        last.tick(global_state, events)
    }) {
        // Implement state transfer logic.
        match state_result {
            PlayStateResult::Continue => {
                exit = false;
                break;
            },
            PlayStateResult::Shutdown => {
                // Clear the Discord activity before shutting down
                #[cfg(feature = "discord")]
                global_state.discord.clear_activity();

                debug!("Shutting down all states...");
                while states.last().is_some() {
                    states.pop().map(|old_state| {
                        debug!("Popped state '{}'.", old_state.name());
                        global_state.on_play_state_changed();
                    });
                }
            },
            PlayStateResult::Pop => {
                states.pop().map(|old_state| {
                    debug!("Popped state '{}'.", old_state.name());
                    global_state.on_play_state_changed();
                });
                states.last_mut().map(|new_state| {
                    new_state.enter(global_state, Direction::Backwards);
                });
            },
            PlayStateResult::Push(mut new_state) => {
                new_state.enter(global_state, Direction::Forwards);
                debug!("Pushed state '{}'.", new_state.name());
                states.push(new_state);
                global_state.on_play_state_changed();
            },
            PlayStateResult::Switch(mut new_state) => {
                new_state.enter(global_state, Direction::Forwards);
                states.last_mut().map(|old_state| {
                    debug!(
                        "Switching to state '{}' from state '{}'.",
                        new_state.name(),
                        old_state.name()
                    );
                    mem::swap(old_state, &mut new_state);
                    global_state.on_play_state_changed();
                });
            },
        }
    }

    if exit {
        event_loop.exit();
    }

    let mut capped_fps = false;

    drop(guard);

    #[cfg(feature = "egui-ui")]
    let scale_factor = global_state.window.scale_factor() as f32;

    if let Some(last) = states.last_mut() {
        capped_fps = last.capped_fps();

        span!(guard, "Render");

        #[cfg(feature = "egui-ui")]
        let mut platform_output = None;

        // Render the screen using the global renderer
        if let Some(mut drawer) = global_state
            .window
            .renderer_mut()
            .start_recording_frame(last.globals_bind_group())
            .expect("Unrecoverable render error when starting a new frame!")
        {
            if global_state.clear_shadows_next_frame {
                drawer.clear_shadows();
            }

            last.render(&mut drawer, &global_state.settings);

            #[cfg(feature = "egui-ui")]
            if last.egui_enabled() && global_state.settings.interface.egui_enabled() {
                platform_output =
                    Some(drawer.draw_egui(&mut global_state.egui_state.winit_state, scale_factor));
            }
        };

        #[cfg(feature = "egui-ui")]
        if let Some(output) = platform_output {
            global_state
                .egui_state
                .winit_state
                .handle_platform_output(global_state.window.window(), output);
        }

        if global_state.clear_shadows_next_frame {
            global_state.clear_shadows_next_frame = false;
        }

        drop(guard);
    }

    if !exit {
        // Wait for the next tick.
        span!(guard, "Main thread sleep");

        // Enforce an FPS cap for the non-game session play states to prevent them
        // running at hundreds/thousands of FPS resulting in high GPU usage for
        // effectively doing nothing.
        let max_fps = get_fps(global_state.settings.graphics.max_fps);
        let max_background_fps = u32::min(
            max_fps,
            get_fps(global_state.settings.graphics.max_background_fps),
        );
        let max_fps_focus_adjusted = if global_state.window.focused {
            max_fps
        } else {
            max_background_fps
        };

        const TITLE_SCREEN_FPS_CAP: u32 = 60;

        let target_fps = if capped_fps {
            u32::min(TITLE_SCREEN_FPS_CAP, max_fps_focus_adjusted)
        } else {
            max_fps_focus_adjusted
        };

        global_state
            .clock
            .set_target_dt(Duration::from_secs_f64(1.0 / target_fps as f64));
        global_state.clock.tick();
        drop(guard);
        #[cfg(feature = "tracy")]
        common_base::tracy_client::frame_mark();

        // Maintain global state.
        global_state.maintain();
    }
}
