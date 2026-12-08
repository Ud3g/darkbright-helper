//! Binary entry point: startup wiring and the shell side effects that go
//! with it. Everything reusable lives in the library crate — this file
//! spawns the threads, builds the controller from the platform
//! implementations, and runs the message loop.
//!
//! Release builds are linked as a Windows subsystem binary, so no console
//! window appears; debug builds keep one, which is where the log output of a
//! `cargo run` goes.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::VecDeque;
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, LazyLock, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use windows::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, SW_SHOWNORMAL, TranslateMessage,
};
use windows::core::BOOL;

use darkbright_helper::core::config::{Config, ConfigLoad, ConfigLoadOutcome, ConfigNotice};
use darkbright_helper::core::controller::Controller;
use darkbright_helper::core::i18n::{Lang, LanguageSource, strings};
use darkbright_helper::core::logfile::{LOG_FILE_NAME, LOG_MAX_BYTES, RotatingFileWriter};
use darkbright_helper::core::panic_hook;
use darkbright_helper::core::reconcile::{
    RESPAWN_MAX, RESPAWN_WINDOW, RespawnDecision, RespawnGate,
};
use darkbright_helper::core::report::{HardwareReport, discussion_url};
use darkbright_helper::core::state::{BrightnessMessage, HealthWarnings};
use darkbright_helper::core::version::version_string;
use darkbright_helper::platform::windows::CursorLocator;
use darkbright_helper::platform::windows::hotkey::{
    HotkeyCommandQueue, HotkeyPortImpl, parse_hotkey, run_hotkey_thread,
};
use darkbright_helper::platform::windows::osd::OsdWindow;
use darkbright_helper::platform::windows::overlay::OverlayManager;
use darkbright_helper::platform::windows::single_instance::{self, InstanceLock, SingleInstance};
use darkbright_helper::platform::windows::{
    DdcSupervisor, PowerEventListener, SettingsSinkImpl, TrayIcon, TrayStatusHandle,
    WindowsConfigStore, WindowsLanguageSource,
};
use darkbright_helper::platform::windows::{
    route_close_requests_to, show_error_message_box, show_info_message_box, windows_build_number,
};
use darkbright_helper::{BrightnessError, Result};

/// Channel to the main loop, published so the console control handler can
/// reach it. `None` until the controller is wired up, and a `static` because
/// [`ctrl_handler`] is an `extern "system"` callback that can capture nothing.
static SHUTDOWN_SENDER: LazyLock<Mutex<Option<mpsc::Sender<BrightnessMessage>>>> =
    LazyLock::new(|| Mutex::new(None));

/// How long to wait for the hotkey thread to report its registration result.
/// A healthy spawn (message window + `RegisterHotKey`) takes milliseconds;
/// the bound only exists so a hung spawn cannot freeze the main loop.
const HOTKEY_START_TIMEOUT: Duration = Duration::from_secs(5);

/// Hands `target`, a path or a link, to the shell's "open" verb.
///
/// Returns the shell's error code on failure.
fn shell_open(target: &str) -> std::result::Result<(), i32> {
    use windows::core::w;

    let target_wide: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();

    // SAFETY: `target_wide` is NUL-terminated and outlives the call.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            windows::core::PCWSTR(target_wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };

    let result_value = result.0.expose_provenance();

    // ShellExecuteW returns a value > 32 on success; a lower value doubles
    // as the error code. Failure values are always <= 32, so the conversion
    // never truncates; the fallback only keeps it free of an `as` cast.
    if result_value > 32 {
        Ok(())
    } else {
        Err(i32::try_from(result_value).unwrap_or(i32::MAX))
    }
}

/// Opens a file with the system's default application.
///
/// # Errors
///
/// Returns `BrightnessError::ConfigFileOpen` if the shell operation fails.
fn open_with_default_app(path: &std::path::Path) -> Result<()> {
    match shell_open(&path.to_string_lossy()) {
        Ok(()) => {
            log::debug!(path:% = path.display(); "Opened file with default application");
            Ok(())
        }
        Err(error_code) => {
            log::debug!(path:% = path.display(); "ShellExecuteW failed for file");
            // The error ends up in error-level logs; embed only the file name,
            // since the absolute path contains the user name.
            Err(BrightnessError::config_file_open(
                path.file_name().map_or_else(
                    || path.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                ),
                std::io::Error::from_raw_os_error(error_code),
            ))
        }
    }
}

/// Opens the prefilled hardware report in the default browser (shell side
/// effect). The app sends nothing itself: the link goes to the shell, and
/// the browser shows a page the user may or may not submit.
fn open_hardware_report(report: &HardwareReport) {
    let url = discussion_url(report, version_string(), windows_build_number());
    log::debug!(length = url.len(); "Opening hardware report in the browser");
    if let Err(error_code) = shell_open(&url) {
        log::error!(error_code = error_code; "Failed to open hardware report in the browser");
    }
}

/// Console control handler: turns Ctrl+C and Ctrl+Break into an orderly
/// shutdown message instead of letting Windows terminate the process, so the
/// tray icon and the DDC handles are released.
///
/// Returns `TRUE` whenever a shutdown sender is wired up to send the message
/// to; the result of the send itself is discarded. Every other case — a different control event, or Ctrl+C before
/// [`SHUTDOWN_SENDER`] has been wired up — returns `FALSE` and lets the
/// default handler terminate the process.
///
/// # Safety
///
/// This is a Windows callback, invoked on a control-handler thread of the
/// OS's choosing. It touches only [`SHUTDOWN_SENDER`], which is
/// synchronised.
unsafe extern "system" fn ctrl_handler(ctrl_type: u32) -> BOOL {
    if ctrl_type == CTRL_C_EVENT || ctrl_type == CTRL_BREAK_EVENT {
        log::info!("Shutdown signal received");
        // Neither holder of this lock can panic while holding it, so poisoning
        // is not reachable today; recovering rather than skipping keeps the
        // one policy the process uses (see architecture.md, Thread Conventions)
        // and means a future holder that can panic does not silently turn
        // shutdown into a no-op.
        let guard = SHUTDOWN_SENDER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(tx) = &*guard {
            let _ = tx.send(BrightnessMessage::Shutdown);
            return BOOL::from(true);
        }
    }
    BOOL::from(false)
}

/// Opens the config file in the system default editor (shell side effect).
///
/// Used by the settings dialog's "Open config file" footer link.
fn open_config_file() {
    log::debug!("OpenConfigFile received");
    if let Some(path) = Config::default_path() {
        if let Err(e) = open_with_default_app(&path) {
            log::error!(error:% = e; "Failed to open config file");
        }
    } else {
        log::error!("Could not determine config file path");
    }
}

/// Opens the app data directory (config + logs) in Explorer (shell side effect).
fn open_log_folder() {
    log::debug!("TrayOpenLogFolder received");
    if let Some(dir) = Config::default_dir() {
        // The directory may not exist yet (fresh install, logging never on).
        let _ = std::fs::create_dir_all(&dir);
        if let Err(e) = open_with_default_app(&dir) {
            log::error!(error:% = e; "Failed to open log folder");
        }
    } else {
        log::error!("Could not determine log folder path");
    }
}

/// Pumps all pending Windows messages for the current thread.
///
/// This is necessary because the main thread owns OSD and overlay windows
/// that need to receive `WM_PAINT` and `WM_TIMER` messages.
fn pump_windows_messages() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }
}

/// Where the startup config came from. Decided in [`load_config`], logged by
/// [`report_config_load`] once the file log sink exists — the file sink's own
/// settings come out of this very load, so nothing logged during it could
/// reach the file.
enum ConfigSource {
    /// `config.json` existed; how it was read is in the outcome.
    File(ConfigLoadOutcome),
    /// No file yet; defaults were written out as one.
    CreatedDefault,
    /// No file yet, and writing the defaults out failed.
    CreateDefaultFailed(BrightnessError),
    /// `APPDATA` is unset, so there is no config directory at all.
    NoConfigDir,
}

/// The startup config together with everything worth logging about how it
/// was obtained, held as data until the log sinks are ready.
struct StartupConfig {
    config: Config,
    source: ConfigSource,
    notices: Vec<ConfigNotice>,
}

/// Loads the application configuration.
///
/// Attempts to load from the default path. If the file doesn't exist,
/// creates a default config file. If parsing fails, uses defaults.
/// Invalid hotkey strings are repaired to defaults, never fatal. Logs only
/// debug-level path lines itself; everything a user should see is returned
/// for [`report_config_load`].
fn load_config() -> StartupConfig {
    let config_path = Config::default_path();
    let (mut config, source, mut notices) = match &config_path {
        Some(path) if path.exists() => {
            // Absolute config paths contain the user name; log them at debug only.
            log::debug!(path:% = path.display(); "Loading configuration");
            let ConfigLoad {
                config,
                outcome,
                notices,
            } = Config::load_or_recover(path);
            (config, ConfigSource::File(outcome), notices)
        }
        Some(path) => {
            log::debug!(path:% = path.display(); "Config file not found, creating default");
            let config = Config::default();
            let source = match config.save_to(path) {
                Ok(()) => ConfigSource::CreatedDefault,
                Err(e) => ConfigSource::CreateDefaultFailed(e),
            };
            (config, source, Vec::new())
        }
        None => (Config::default(), ConfigSource::NoConfigDir, Vec::new()),
    };
    // Hotkey validity needs the platform parser, so the repair runs here
    // rather than inside core's validate_and_fix.
    notices.extend(config.repair_hotkeys(|s| parse_hotkey(s).is_ok()));
    StartupConfig {
        config,
        source,
        notices,
    }
}

/// Logs how the startup config was obtained and every repair it needed.
/// Runs after the file log sink is attached, so a user-submitted
/// `darkbright.log` shows a broken config rather than starting after it.
fn report_config_load(source: &ConfigSource, notices: &[ConfigNotice]) {
    match source {
        ConfigSource::File(ConfigLoadOutcome::Loaded) => {
            log::info!("Configuration loaded from file");
        }
        ConfigSource::File(ConfigLoadOutcome::RecoveredFromBackup { primary_error }) => {
            log::warn!(
                error:% = primary_error;
                "Config file corrupt; settings recovered from backup — fix or delete config.json to stop this warning"
            );
        }
        ConfigSource::File(ConfigLoadOutcome::DefaultsSubstituted {
            primary_error,
            backup_error,
        }) => {
            log::error!(
                error:% = primary_error,
                backup_error:? = backup_error.as_ref().map(ToString::to_string);
                "Failed to parse config and no usable backup, using defaults"
            );
        }
        ConfigSource::CreatedDefault => {
            log::info!("Default config file created");
        }
        ConfigSource::CreateDefaultFailed(e) => {
            log::warn!(error:% = e; "Failed to save default config file");
        }
        ConfigSource::NoConfigDir => {
            log::warn!("Could not determine config directory, using defaults");
        }
    }
    for notice in notices {
        notice.log();
    }
}

/// Console logger plus an optionally attached rolling-file logger.
///
/// The file half cannot exist at logger-installation time: whether it is
/// wanted, and at which level, comes from the config file. The tee is
/// therefore installed console-only and the file sink attached right after
/// config load. The loader returns what it found as data
/// ([`StartupConfig`]) and `main` logs it after the attach, so the file
/// misses only the startup banner and the debug-level path lines.
struct TeeLogger {
    console: env_logger::Logger,
    file: OnceLock<env_logger::Logger>,
}

impl TeeLogger {
    /// Attaches the file logger and raises the global max level to match.
    fn attach_file(&self, logger: env_logger::Logger) {
        let max = self.console.filter().max(logger.filter());
        if self.file.set(logger).is_ok() {
            log::set_max_level(max);
        }
    }
}

impl log::Log for TeeLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        self.console.enabled(metadata) || self.file.get().is_some_and(|f| f.enabled(metadata))
    }

    fn log(&self, record: &log::Record) {
        // Each env_logger instance applies its own level filter internally.
        self.console.log(record);
        if let Some(file) = self.file.get() {
            file.log(record);
        }
    }

    fn flush(&self) {
        self.console.flush();
        if let Some(file) = self.file.get() {
            file.flush();
        }
    }
}

/// Initializes the logging subsystem (console immediately, file attachable).
///
/// The console half uses the `RUST_LOG` environment variable if set,
/// otherwise "debug" for debug builds and "info" for release builds.
fn init_logging() -> &'static TeeLogger {
    let default_level = if cfg!(debug_assertions) {
        "debug"
    } else {
        "info"
    };

    let console =
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(default_level))
            .build();
    let max = console.filter();

    let tee: &'static TeeLogger = Box::leak(Box::new(TeeLogger {
        console,
        file: OnceLock::new(),
    }));
    if log::set_logger(tee).is_ok() {
        log::set_max_level(max);
    }

    log::info!(version = version_string(); "darkbright-helper starting");
    tee
}

/// Builds the rolling-file logger according to the loaded config.
///
/// The file level comes from `logging.file_level` only — `RUST_LOG` controls
/// just the console half.
fn build_file_logger(config: &Config) -> std::io::Result<env_logger::Logger> {
    let dir = Config::default_dir()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "APPDATA not set"))?;
    std::fs::create_dir_all(&dir)?;
    let writer = RotatingFileWriter::open(dir.join(LOG_FILE_NAME), LOG_MAX_BYTES)?;

    // validate_and_fix guarantees the level parses; fall back defensively.
    let level = config
        .logging
        .file_level
        .parse()
        .unwrap_or(log::LevelFilter::Info);

    Ok(env_logger::Builder::new()
        .filter_level(level)
        .format_timestamp_millis()
        .write_style(env_logger::WriteStyle::Never)
        .target(env_logger::Target::Pipe(Box::new(writer)))
        .build())
}

/// Spawns the power event listener thread.
///
/// The listener detects system sleep/resume events and sends
/// `BrightnessMessage::SystemResumed` to trigger a monitor refresh.
///
/// # Arguments
///
/// * `tx` - Channel sender to notify the main thread of power events.
fn spawn_power_listener(tx: mpsc::Sender<BrightnessMessage>) {
    let spawned = std::thread::Builder::new()
        .name("power".to_string())
        .spawn(move || {
            match PowerEventListener::new(tx) {
                Ok(listener) => {
                    log::info!("Power event listener started");
                    listener.run_message_loop();
                }
                Err(e) => {
                    log::error!(error:% = e; "Failed to create power event listener");
                    // Non-fatal: app works without resume detection
                }
            }
        });
    if let Err(e) = spawned {
        // Non-fatal, same as a listener that fails to start: no resume detection.
        log::error!(error:% = e; "Failed to spawn power listener thread");
    }
}

/// Spawns the system tray icon thread.
///
/// The tray icon provides a menu for accessing settings and quitting the application.
/// The thread runs until the application shuts down, when `main` takes the icon
/// down through `TrayStatusHandle::shutdown`.
///
/// # Arguments
///
/// * `tx` - Channel sender to notify the main thread of tray events.
/// * `status_tx` - Hands the tray's status handle back to the main thread so
///   it can push degraded-state icon/tooltip updates.
/// * `lang` - Initial UI language for the tooltip and menu text.
fn spawn_tray_thread(
    tx: mpsc::Sender<BrightnessMessage>,
    status_tx: mpsc::Sender<TrayStatusHandle>,
    lang: Lang,
) {
    let spawned = std::thread::Builder::new()
        .name("tray".to_string())
        .spawn(move || {
            match TrayIcon::new(tx, lang) {
                Ok(tray) => {
                    log::info!("System tray icon created");
                    if let Err(e) = status_tx.send(tray.status_handle()) {
                        // Losing this costs every later degraded-state icon and
                        // tooltip update, for the rest of the run.
                        log::error!(error:% = e; "Failed to hand the tray status handle to the main thread");
                    }
                    if let Err(e) = tray.run_message_loop() {
                        log::error!(error:% = e; "Tray message loop error");
                    }
                }
                Err(e) => {
                    // Non-fatal: app works without tray icon
                    log::warn!(error:% = e; "Failed to create system tray icon, continuing without it");
                }
            }
        });
    if let Err(e) = spawned {
        // Non-fatal, same as a tray icon that fails to create: no tray.
        log::error!(error:% = e; "Failed to spawn tray thread");
    }
}

/// Spawns the hotkey thread (running [`run_hotkey_thread`]) and returns its
/// `JoinHandle` for liveness supervision. Blocks until the thread reports
/// its registration result.
///
/// `thread_id`/`queue` are the shared cells [`HotkeyPortImpl`] posts through;
/// the same pair is reused across every spawn (initial and every supervised
/// respawn) so a rebind posted around a respawn ordinarily either reaches
/// the thread that is actually running or fails cleanly. The one exception
/// is a spawn abandoned on [`BrightnessError::HotkeyThreadUnresponsive`]
/// (deliberately leaked rather than joined): if that thread later finishes
/// registering on its own, it still publishes into these same cells.
fn start_hotkey_thread(
    up: String,
    down: String,
    intercept: bool,
    tx: mpsc::Sender<BrightnessMessage>,
    thread_id: Arc<AtomicU32>,
    queue: HotkeyCommandQueue,
) -> Result<std::thread::JoinHandle<()>> {
    // Named for the post-registration log line below; `run_hotkey_thread`
    // takes ownership of the originals.
    let brightness_up = up.clone();
    let brightness_down = down.clone();

    // Hotkeys MUST be registered on the same thread that runs the message
    // loop, because WM_HOTKEY messages are sent to the registering thread's
    // queue — hence the bounded rendezvous below instead of just spawning
    // and moving on.
    let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();

    let handle = std::thread::Builder::new()
        .name("hotkey".to_string())
        .spawn(move || {
            run_hotkey_thread(up, down, intercept, tx, thread_id, queue, ready_tx);
        })
        .map_err(|e| BrightnessError::ThreadSpawn {
            name: "hotkey",
            source: e,
        })?;

    // Wait for the registration result, but bounded: a spawn hung inside
    // window creation or registration must not block the main loop —
    // especially not on a supervised restart. On timeout the thread is
    // abandoned (deliberate leak): if it ever wakes it either exits or its
    // held registrations make the next restart fail loudly.
    match ready_rx.recv_timeout(HOTKEY_START_TIMEOUT) {
        Ok(result) => result?,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            return Err(BrightnessError::HotkeyThreadUnresponsive);
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            return Err(BrightnessError::ChannelRecv);
        }
    }
    // One info line naming the bound combos: the first thing to check on a
    // "hotkey does nothing" field report.
    log::info!(
        brightness_up:% = brightness_up,
        brightness_down:% = brightness_down;
        "Hotkeys registered"
    );
    Ok(handle)
}

/// Starts the application: claims the single-instance guard, loads the
/// config, brings up the worker threads and the tray, then runs the
/// controller's message loop until shutdown.
///
/// Returns no error, because there is nobody to return one to: a failure
/// that leaves the app unable to work — the DDC worker, the OSD window or
/// the hotkey thread refusing to start — shows a message box and returns
/// early. A second instance is not one of those; it exits the same way but
/// reports it as information, not an error. Anything the app can run
/// degraded without is logged and carried on with instead.
// Sequential startup wiring (DPI, config, threads, controller, main loop,
// cleanup) is inherently long and reads clearest kept in one place.
#[expect(clippy::too_many_lines)]
fn main() {
    // Declare DPI awareness before creating any windows.
    // This prevents Windows from bitmap-stretching our UI at non-100% scaling.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let tee = init_logging();

    // With the release console hidden, an unlogged panic leaves no trace;
    // record panics through the logger before the default handler runs.
    panic_hook::install();

    // Read before the guard: the "already running" box below needs a
    // language and must not read the config file, which the first
    // instance may be saving. A kernel32 query with no side effects.
    let os_languages = WindowsLanguageSource.preferred_languages();
    let os_lang = Lang::from_preferences(&os_languages);

    // Enforce a single instance per logon session before spawning any worker,
    // window, or hotkey. A second launch informs the user and exits, so it
    // leaves no duplicate tray icon, overlay, or failed hotkey registration.
    // A guard failure is fail-open (an unexpected failure must not block the
    // user's only instance) and is held back from the log until the file
    // sink below is attached, so the file records it too.
    let (_instance_guard, guard_failure): (Option<SingleInstance>, Option<BrightnessError>) =
        match single_instance::acquire() {
            Ok(InstanceLock::Acquired(guard)) => (Some(guard), None),
            Ok(InstanceLock::AlreadyRunning) => {
                log::info!("Another instance is already running; exiting");
                show_info_message_box("darkbright-helper", strings(os_lang).msgbox_already_running);
                return;
            }
            Err(e) => (None, Some(e)),
        };

    let StartupConfig {
        config,
        source,
        notices,
    } = load_config();

    let lang = config.language_setting().resolve(&os_languages);
    let s = strings(lang);

    // Attach the opt-in rolling file log now that the config is known. The
    // outcome outlives this block: a failure can only be reported once the
    // controller exists, since the log is the one channel it cannot use.
    let file_log_failed = config.logging.file_enabled
        && match build_file_logger(&config) {
            Ok(file_logger) => {
                tee.attach_file(file_logger);
                // First line in the file: identify the build being diagnosed.
                log::info!(version = version_string(); "File logging enabled");
                false
            }
            Err(e) => {
                log::warn!(error:% = e; "Failed to enable file logging, continuing without it");
                true
            }
        };

    // Everything startup learned before the file sink existed, now that it
    // does (see "Startup ordering" under "Logging Strategy" in
    // docs/architecture.md).
    if let Some(e) = &guard_failure {
        log::error!(error:% = e; "Single-instance check failed; continuing without guard");
    }
    log::info!(lang = lang.tag(), setting = config.language.as_str(); "UI language resolved");
    report_config_load(&source, &notices);

    // Main channel for BrightnessMessage (hotkey thread -> main, DDC worker -> main)
    let (tx, rx) = mpsc::channel();
    // The OSD and overlay windows live on this thread; a polite close request
    // landing on one of them must end the app, not just that window.
    route_close_requests_to(tx.clone());

    // Spawn the supervised DDC worker. It is the only path to the hardware, so
    // a refusal here ends startup — but it ends it with an explanation, the way
    // a refused hotkey thread does below, not by vanishing.
    let supervisor = match DdcSupervisor::spawn(tx.clone()) {
        Ok(supervisor) => supervisor,
        Err(e) => {
            log::error!(error:% = e; "Fatal error starting the DDC worker");
            show_error_message_box(
                &format!("darkbright-helper - {}", s.msgbox_title_startup_error),
                &e.user_message(s),
            );
            return;
        }
    };
    log::info!("DDC worker thread spawned");

    // The OSD is built here so its failure can abort startup; the controller
    // only receives it.
    let osd = match OsdWindow::new(config.osd.opacity, config.osd.timeout_ms, lang) {
        Ok(osd) => osd,
        Err(e) => {
            log::error!(error:% = e; "Failed to create OSD window");
            show_error_message_box(
                &format!("darkbright-helper - {}", s.msgbox_title_startup_error),
                &format!("{}\n\n{e}", s.msgbox_startup_failed_lead),
            );
            return;
        }
    };
    // Shared with every hotkey thread spawn (initial and every supervised
    // respawn below): thread_id is 0 until that thread signals ready, and
    // reset to 0 when it exits, so a rebind posted through HotkeyPortImpl
    // ordinarily fails cleanly instead of talking to a thread that is not
    // there. Not an absolute guarantee: a spawn abandoned after
    // HOTKEY_START_TIMEOUT is deliberately leaked rather than joined, and if
    // it later finishes registering on its own it still publishes into
    // these same cells — see start_hotkey_thread's doc comment.
    let hotkey_thread_id: Arc<AtomicU32> = Arc::new(AtomicU32::new(0));
    let hotkey_queue: HotkeyCommandQueue = Arc::new(Mutex::new(VecDeque::new()));

    let mut controller = Controller::new(
        config.clone(),
        os_languages,
        osd,
        OverlayManager::default(),
        supervisor,
        CursorLocator,
        SettingsSinkImpl::new(tx.clone()),
        HotkeyPortImpl::new(hotkey_thread_id.clone(), hotkey_queue.clone()),
        WindowsConfigStore::new(Config::default_path()),
        Instant::now(),
    );

    // The warning above went to the console, which release builds hide — and
    // to the file log, which is precisely what failed. The tray is the only
    // channel that exists either way.
    if file_log_failed {
        controller.set_file_log_failed();
    }

    controller.handle_refresh(Instant::now());

    spawn_power_listener(tx.clone());

    // The tray hands back a status handle for pushing degraded-state icon and
    // tooltip updates.
    let (tray_status_tx, tray_status_rx) = mpsc::channel();
    spawn_tray_thread(tx.clone(), tray_status_tx, lang);
    let mut tray_status: Option<TrayStatusHandle> = None;
    let mut last_warnings = HealthWarnings::default();
    let mut last_lang = lang;

    *SHUTDOWN_SENDER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tx.clone());

    unsafe {
        let _ = SetConsoleCtrlHandler(Some(ctrl_handler), true);
    }

    let mut hotkey_handle = match start_hotkey_thread(
        config.hotkeys.brightness_up.clone(),
        config.hotkeys.brightness_down.clone(),
        config.hotkeys.intercept_brightness_keys,
        tx.clone(),
        hotkey_thread_id.clone(),
        hotkey_queue.clone(),
    ) {
        Ok(handle) => handle,
        Err(e) => {
            log::error!(error:% = e; "Fatal error during hotkey registration");
            // A refused thread is not a hotkey conflict: none of the advice
            // below applies to it, and the title would misattribute the cause.
            let (title, message) = if matches!(e, BrightnessError::ThreadSpawn { .. }) {
                (
                    format!("darkbright-helper - {}", s.msgbox_title_startup_error),
                    e.user_message(s),
                )
            } else {
                let config_path = Config::default_path().map_or_else(
                    || s.msgbox_config_file_fallback.to_string(),
                    |p| p.to_string_lossy().to_string(),
                );
                (
                    format!("darkbright-helper - {}", s.msgbox_title_hotkey_error),
                    format!(
                        "{}\n\n{e}\n\n{}",
                        s.msgbox_hotkey_failed_lead,
                        s.msgbox_hotkey_advice_fmt.replace("{path}", &config_path)
                    ),
                )
            };
            show_error_message_box(&title, &message);
            return;
        }
    };
    // Hotkeys are the app's primary input: if their thread dies (message
    // window destroyed, GetMessageW error), restart it — with the same
    // crash-loop backoff the DDC worker gets.
    let mut hotkey_gate = RespawnGate::new(RESPAWN_WINDOW, RESPAWN_MAX);

    log::info!("Entering main event loop");
    loop {
        pump_windows_messages();

        let now = Instant::now();
        controller.check_periodic_refresh(now);
        controller.check_pending_save(now);
        controller.supervise_and_watchdog(now);

        // A report becomes ready in the watchdog pass above, or with a refresh
        // result handled further down. The latter is picked up here at the top
        // of the next iteration, which follows the handled message without
        // waiting.
        if let Some(report) = controller.take_pending_report() {
            open_hardware_report(&report);
        }

        if hotkey_handle.is_finished() {
            match hotkey_gate.on_death(now) {
                RespawnDecision::Attempt => {
                    log::error!("Hotkey thread died; attempting restart");
                    // Live bindings, not the startup config: a rebind since
                    // startup must survive a respawn instead of silently
                    // reverting to what the process launched with. The
                    // controller is the sole owner of the runtime config.
                    let (up, down, intercept) = controller.hotkey_config();
                    match start_hotkey_thread(
                        up,
                        down,
                        intercept,
                        tx.clone(),
                        hotkey_thread_id.clone(),
                        hotkey_queue.clone(),
                    ) {
                        Ok(handle) => {
                            hotkey_handle = handle;
                            controller.hotkey_thread_respawned(now);
                            log::info!("Hotkey thread restarted");
                        }
                        Err(e) => {
                            hotkey_gate.record_spawn_failure();
                            controller.set_hotkeys_lost();
                            log::error!(
                                error:% = e;
                                "Hotkey thread restart failed; hotkeys unavailable until app restart"
                            );
                        }
                    }
                }
                RespawnDecision::GaveUpNow => {
                    controller.set_hotkeys_lost();
                    log::error!(
                        "Hotkey thread died repeatedly; giving up — hotkeys unavailable until app restart"
                    );
                }
                RespawnDecision::AlreadyGaveUp => {}
            }
        }

        // Push degraded-state changes to the tray (icon + tooltip). The menu
        // itself always pulls fresh data when opened; this is the passive path.
        if tray_status.is_none()
            && let Ok(handle) = tray_status_rx.try_recv()
        {
            tray_status = Some(handle);
            // A warning may have activated before the tray came up; sync it.
            if last_warnings != HealthWarnings::default() {
                handle.notify(last_warnings);
            }
        }
        let warnings = controller.health_warnings();
        if warnings != last_warnings {
            last_warnings = warnings;
            if let Some(handle) = tray_status {
                handle.notify(warnings);
            }
        }

        // The change is only recorded once it has actually been pushed, so a
        // language set while the tray handle is still missing is delivered
        // when the handle arrives. That cannot happen today — the tray is
        // spawned with the startup language and only the settings window,
        // which opens from the tray menu, can change it — but nothing here
        // depends on that ordering holding.
        let current_lang = controller.lang();
        if current_lang != last_lang
            && let Some(handle) = tray_status
        {
            last_lang = current_lang;
            handle.set_language(current_lang);
        }

        // Bounded wait: this thread must service both the MPSC channel and
        // the Win32 queue of the OSD and overlay, so one of them has to be
        // polled. The interval is not input latency — any send wakes the recv
        // immediately. See docs/architecture.md, "Main-Loop Cadence", before
        // changing the value.
        match rx.recv_timeout(Duration::from_millis(16)) {
            Ok(msg) => {
                // An open tray menu asks for its rows four times a second. At
                // debug level that buries the lines a manual test is reading.
                if matches!(msg, BrightnessMessage::TrayMenuOpening { .. }) {
                    log::trace!(message:? = msg; "Main loop received message");
                } else {
                    log::debug!(message:? = msg; "Main loop received message");
                }
                match msg {
                    // Shell side effects stay out of the core controller.
                    BrightnessMessage::TrayOpenLogFolder => open_log_folder(),
                    BrightnessMessage::OpenConfigFile => open_config_file(),
                    other => match controller.handle_message(other, Instant::now()) {
                        Ok(should_continue) => {
                            if !should_continue {
                                break;
                            }
                        }
                        Err(e) => {
                            log::error!(error:% = e; "Error processing message");
                        }
                    },
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // No message received, continue pumping Windows messages
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                log::info!("Channel disconnected, shutting down");
                break;
            }
        }
    }

    unsafe {
        let _ = SetConsoleCtrlHandler(Some(ctrl_handler), false);
    }

    // First, so the icon disappears the moment Quit is clicked rather than
    // after the DDC worker's last transaction. The handle may still be in
    // flight if the tray came up during the final loop iteration.
    if let Some(handle) = tray_status.or_else(|| tray_status_rx.try_recv().ok()) {
        handle.shutdown();
    }

    log::debug!("Sending shutdown command to DDC worker");
    controller.shutdown_worker();

    // Explicitly drop controller to ensure windows are destroyed before exit.
    drop(controller);

    log::info!("darkbright-helper stopped");
}
