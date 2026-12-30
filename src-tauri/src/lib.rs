use parking_lot::Mutex;
#[allow(unused)]
use specta_typescript::Typescript;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;
use std::sync::mpsc;
use tauri::{Emitter, Manager};
use tauri::{
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
};
use tauri_specta::{Builder, ErrorHandlingMode, collect_commands};

mod audio;
mod cache;
mod cmd;
mod config;
mod dfn3;
mod types;
mod ytdlp;

struct AppState {
    playing_sounds: Arc<Mutex<HashMap<u32, audio::PlaybackHandle>>>,
    forwarding_handles: Arc<Mutex<HashMap<u32, audio::forwarding::ForwardingHandle>>>,
    next_id: AtomicU32,
    frontend_ready: Arc<Mutex<bool>>,
    cfg: Mutex<config::Config>,
    hotkey_tx: mpsc::Sender<config::hotkey::HotKeyCmd>,
    cache: cache::CacheDb,
    ytdlp: Arc<ytdlp::YtDlpManager>,

    mic_handle: Mutex<Option<audio::mic::MicrophoneHandle>>,
    mic_pitch: AtomicU32,
    cable_device: Mutex<Option<Arc<cpal::Device>>>,
    input_device: Mutex<Option<Arc<cpal::Device>>>,
    output_device: Mutex<Option<Arc<cpal::Device>>>,
}

fn hide_window(app: &tauri::AppHandle, label: &str) {
    log::info!("Hiding {label} window");
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.hide();
    }
}

fn show_window(app: &tauri::AppHandle, label: &str) {
    log::info!("Showing {label} window");
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Check if the system uses tiling window manager.
fn is_tiling_wm() -> bool {
    let wms = ["sway", "i3", "hyprland"];
    if let Ok(d) = std::env::var("XDG_CURRENT_DESKTOP")
        && wms.iter().any(|wm| d.to_lowercase().contains(wm))
    {
        return true;
    }

    // Fallback for hyprland
    std::env::var("HYPRLAND_INSTANCE_SIGNATURE").is_ok()
}

fn setup_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    // Setup tray menu
    let show = MenuItem::with_id(app, "show", "Show", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Open Soundboard", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;

    // Build tray
    TrayIconBuilder::new()
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("Open Soundboard")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => {
                show_window(app, "main");
            }
            "quit" => {
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let tauri::tray::TrayIconEvent::Click { button, .. } = event
                && button == tauri::tray::MouseButton::Left
            {
                show_window(tray.app_handle(), "main");
            }
        })
        .build(app)?;

    Ok(())
}

fn config_watcher(app_handle: tauri::AppHandle) {
    let mut prev_cfg: Option<config::Config> = app_handle
        .try_state::<AppState>()
        .map(|state| state.cfg.lock().clone());

    loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
        if let Some(state) = app_handle.try_state::<AppState>() {
            let cfg = state.cfg.lock().clone();
            if prev_cfg.as_ref() != Some(&cfg) {
                log::debug!("Config state has changed, saving...");
                cfg.save();
                prev_cfg = Some(cfg);
            }
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let specta_builder = Builder::<tauri::Wry>::new()
        .error_handling(ErrorHandlingMode::Result)
        .commands(collect_commands![
            // Sound
            cmd::play_sound,
            cmd::pause_sound,
            cmd::resume_sound,
            cmd::stop_sound,
            cmd::seek_sound,
            cmd::set_general_volume,
            cmd::set_volume,
            cmd::stop_all_sounds,
            cmd::get_progress,
            cmd::get_active_sounds,
            cmd::set_playback_speed,
            // Microphone
            cmd::get_mic_volume,
            cmd::set_mic_volume,
            cmd::get_mic_pitch,
            cmd::set_mic_pitch,
            cmd::stop_mic,
            cmd::get_mic_denoise,
            cmd::set_mic_denoise,
            // App forwarding
            cmd::get_audio_apps,
            cmd::set_forward_volume,
            cmd::stop_forward,
            cmd::forward_app,
            // Hotkeys
            cmd::get_hotkeys,
            cmd::register_hotkey,
            cmd::update_hotkey,
            cmd::unregister_hotkey,
            // Initialization
            cmd::mark_as_ready,
            cmd::onboard,
            cmd::is_onboarded,
            // Flags
            cmd::is_noctalia_installed,
            // Config
            cmd::get_tabs,
            cmd::get_tab,
            cmd::add_tab,
            cmd::edit_tab,
            cmd::remove_tab,
            cmd::move_tab,
            cmd::copy_sounds_to_tab,
            cmd::get_custom_css,
            cmd::save_custom_css,
            cmd::install_noctalia_template,
            cmd::set_autostart,
            cmd::get_autostart,
            cmd::get_normalize,
            cmd::set_normalize,
            cmd::get_volume,
            cmd::get_sound_config,
            cmd::set_sound_config,
            cmd::get_sounds_config,
            // Cache
            cmd::clear_all_cache,
            cmd::get_sounds_history,
            // yt-dlp
            cmd::probe_url,
            cmd::download_from_url,
            cmd::get_downloads_dir,
        ])
        .events(tauri_specta::collect_events![
            types::AlertEvent,
            types::AlertDismissEvent,
            types::YtdlpProgressEvent
        ]);

    #[cfg(debug_assertions)]
    specta_builder
        .export(Typescript::default(), "../src/bindings.ts")
        .expect("Failed to export TypeScript bindings");

    tauri::Builder::default()
        .invoke_handler(specta_builder.invoke_handler())
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(if cfg!(debug_assertions) {
                    tauri_plugin_log::log::LevelFilter::Debug
                } else {
                    tauri_plugin_log::log::LevelFilter::Info
                })
                .targets([
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::LogDir {
                        file_name: None,
                    }),
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Stdout),
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Webview),
                ])
                .build(),
        )
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if argv.iter().any(|a| a == "--reload-css") {
                let _ = app.emit("reload-css", ());
            } else {
                show_window(app, "main");
            }
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .setup(move |app| {
            // Handle app not running
            if std::env::args().any(|a| a == "--reload-css") {
                std::process::exit(0);
            }

            log::info!(
                "Running Open Soundboard v{v}. {args:?}",
                v = env!("CARGO_PKG_VERSION"),
                args = std::env::args()
            );
            specta_builder.mount_events(app)?;
            // Initialize state
            let playing_sounds = Arc::new(Mutex::new(HashMap::<u32, audio::PlaybackHandle>::new()));
            let forwarding_handles = Arc::new(Mutex::new(HashMap::<
                u32,
                audio::forwarding::ForwardingHandle,
            >::new()));

            // Configure window style
            if is_tiling_wm() {
                let window = app.get_webview_window("main").unwrap();
                window.set_decorations(false)?;
            }

            // Cleanup finished sounds and forwarders
            let playing_sounds_cleanup = playing_sounds.clone();
            let forwarding_handles_cleanup = forwarding_handles.clone();
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    playing_sounds_cleanup.lock().retain(|_, h| !h.is_done());
                    forwarding_handles_cleanup
                        .lock()
                        .retain(|_, h| !h.is_done());
                }
            });

            // Load config
            let cfg_dir = app
                .path()
                .app_data_dir()
                .expect("Failed to get app data directory");
            log::info!("Loading config from {}", cfg_dir.display());
            let cfg = config::Config::new(cfg_dir.clone());

            // Load cache
            let local_dir = app
                .path()
                .app_local_data_dir()
                .expect("Failed to get local app data directory");
            log::info!("Loading cache from {}", local_dir.display());
            let cache = cache::CacheDb::open(&local_dir).expect("Failed to open cache");

            // Initialize yt-dlp manager
            let ytdlp = Arc::new(ytdlp::YtDlpManager::new(&local_dir));
            ytdlp.start_init(app.handle().clone());

            // Spawn thread for processing hotkey commands
            log::info!("Starting listening to hotkeys...");
            let (hotkey_tx, hotkey_rx) = mpsc::channel::<config::hotkey::HotKeyCmd>();
            let app_handle = app.handle().clone();
            std::thread::spawn(move || config::hotkey::listen_hotkeys(app_handle, hotkey_rx));

            // Spawn a thread for saving config on changes
            let app_handle = app.handle().clone();
            std::thread::spawn(move || {
                config_watcher(app_handle);
            });

            // Create app state
            let app_state = AppState {
                playing_sounds: playing_sounds.clone(),
                forwarding_handles,
                next_id: AtomicU32::new(0),
                frontend_ready: Arc::new(Mutex::new(false)),
                cfg: Mutex::new(cfg),
                hotkey_tx,
                cache,
                ytdlp,

                mic_handle: Mutex::new(None),
                mic_pitch: AtomicU32::new(0.0f32.to_bits()),
                cable_device: Mutex::new(None),
                input_device: Mutex::new(None),
                output_device: Mutex::new(None),
            };
            app.manage(app_state);

            // Listen to device changes
            let app_handle = app.handle().clone();
            std::thread::spawn(move || audio::device::listen_devices(app_handle));

            // Setup tray
            setup_tray(app.handle())?;

            // Handle cli arguments
            if std::env::args().any(|a| a == "--hidden") {
                hide_window(app.handle(), "main");
            }

            log::info!("Initialized!");

            Ok(())
        })
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            // https://v2.tauri.app/plugin/global-shortcut/
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, shortcut, event| {
                    if event.state() == tauri_plugin_global_shortcut::ShortcutState::Pressed
                        && let Some(state) = app.try_state::<AppState>()
                        && let Some(hk) = state
                            .cfg
                            .lock()
                            .get_hotkeys()
                            .iter()
                            .find(|h| h.binding == shortcut.to_string())
                    {
                        log::info!("Hotkey {0} pressed! Context: {1}", hk.binding, hk.context);
                        let _ = app.emit("hotkey-pressed", hk.clone());
                    }
                })
                .build(),
        )
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                hide_window(window.app_handle(), "main");
                api.prevent_close();
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
