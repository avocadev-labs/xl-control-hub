//! The main-thread side: tao event loop (menu bar only, no Dock icon), the status item with its
//! instrument menu, and the webview window. Pushes the session's state to the window ~10 times a
//! second; everything the window or menu sends is validated (`ipc`, `choice::parse_pick`) first.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
use tao::window::{Window, WindowBuilder};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use wry::{WebView, WebViewBuilder};
use xl_control_hub::choice::{self, Target};
use xl_control_hub::lock::HubLock;
use xl_control_hub::session::Command;
use xl_control_hub::settings;
use xl_control_hub_app::hub_thread::{self, HubThread};
use xl_control_hub_app::instrument_app::{self, AppWorker, LaunchOutcome, MacSystem};
use xl_control_hub_app::ipc::{self, Request, RestoreGate};
use xl_control_hub_app::menu::{self, Entry};
use xl_control_hub_app::quit;
use xl_control_hub_app::registry::{self, InstrumentApp, Registry};
use xl_control_hub_app::settings_dialog::{DialogWorker, ImportGate, NativeDialogs, Outcome};
use xl_control_hub_app::view::{UpdateFilter, mapping_json};

/// How often the menu and window are refreshed from the session.
const REFRESH: Duration = Duration::from_millis(100);
const INDEX: &str = include_str!("../ui/index.html");
const WINDOW_SIZE: LogicalSize<f64> = LogicalSize::new(1240.0, 900.0);
/// How long Quit waits for the session to hand the controller back before exiting anyway.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(3);

enum UserEvent {
    Ipc(String),
    Menu(MenuEvent),
    Dialog(Outcome),
    Launch(LaunchOutcome),
}

/// Runs until Quit; never returns.
pub fn run(hub: HubThread, running: Arc<AtomicBool>, lock: HubLock, dir: PathBuf) -> ! {
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    event_loop.set_activation_policy(ActivationPolicy::Accessory);
    let proxy = event_loop.create_proxy();
    let menu_proxy = proxy.clone();
    MenuEvent::set_event_handler(Some(move |event| {
        let _ = menu_proxy.send_event(UserEvent::Menu(event));
    }));
    let mut shell = Shell {
        hub: Some(hub),
        running,
        proxy: Some(proxy),
        lock: Some(lock),
        dir,
        dialogs: Some(DialogWorker::new(Arc::new(NativeDialogs))),
        apps: Some(AppWorker::new(Arc::new(MacSystem))),
        registry: Some(Registry::new(registry::default_roots())),
        ..Shell::default()
    };
    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::WaitUntil(Instant::now() + REFRESH);
        match &event {
            Event::NewEvents(StartCause::Init) => shell.start(),
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => shell.refresh(),
            Event::UserEvent(UserEvent::Ipc(body)) => shell.ipc(body),
            Event::UserEvent(UserEvent::Menu(event)) => shell.menu_click(event.id.0.as_str(), target),
            Event::UserEvent(UserEvent::Dialog(outcome)) => shell.dialog_done(outcome.clone()),
            Event::UserEvent(UserEvent::Launch(outcome)) => shell.launch_done(outcome.clone()),
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => shell.hide(),
            _ => {}
        }
        // `LoopDestroyed` is NSApplication terminate (Cmd-Q, logout, AppleEvent quit): see `quit`.
        if quit::must_shut_down(&event, shell.running.load(Ordering::SeqCst)) {
            shell.shutdown();
            *control_flow = ControlFlow::Exit;
        }
    })
}

#[derive(Default)]
struct Shell {
    hub: Option<HubThread>,
    running: Arc<AtomicBool>,
    proxy: Option<EventLoopProxy<UserEvent>>,
    lock: Option<HubLock>,
    tray: Option<TrayIcon>,
    menu: Vec<Entry>,
    window: Option<(Window, WebView)>,
    pushed: UpdateFilter,
    restore: RestoreGate,
    /// Support folder (`choice.json`), read for export and the import diff.
    dir: PathBuf,
    dialogs: Option<DialogWorker>,
    import: ImportGate,
    /// Launches and activates instrument apps off the main thread.
    apps: Option<AppWorker>,
    /// The instrument apps the menu always lists (rescanned when /Applications changes).
    registry: Option<Registry>,
    /// Counts the user's own picks; a launch only picks if none happened since its click.
    user_picks: u64,
    launch_clicked: u64,
}

impl Shell {
    fn start(&mut self) {
        self.menu = menu::entries(None, None, &[], &|_| None);
        match TrayIconBuilder::new()
            .with_icon(tray_icon())
            .with_icon_as_template(true)
            .with_title("XL")
            .with_tooltip("XL Control Hub")
            .with_menu(Box::new(native_menu(&self.menu)))
            .build()
        {
            Ok(tray) => self.tray = Some(tray),
            Err(e) => self.error(&format!("no menu bar item: {e}")),
        }
    }

    fn refresh(&mut self) {
        let apps = self.instrument_apps();
        let Some(hub) = self.hub.as_ref() else { return };
        let (entries, update) = {
            let mut shared = hub_thread::lock(&hub.shared);
            // Backstop: the session only ends on its own when `running` clears.
            if hub.handle.is_finished() && shared.stopped().is_none() && self.running.load(Ordering::SeqCst) {
                shared.stop("the session thread ended");
            }
            let snapshot = shared.snapshot();
            let known =
                self.apps.as_ref().map(|a| a.standalone_pids(&menu::prk4_pids(snapshot), &apps)).unwrap_or_default();
            let visible = snapshot.map(|s| menu::without_pids(s, &known.pending));
            let standalone = |pid| known.found.get(&pid).cloned();
            (menu::entries(visible.as_ref(), shared.stopped(), &apps, &standalone), shared.window_json())
        };
        if entries != self.menu {
            if let Some(tray) = self.tray.as_ref() {
                tray.set_menu(Some(Box::new(native_menu(&entries))));
            }
            self.menu = entries;
        }
        let Some((_, webview)) = self.window.as_ref().filter(|(w, _)| w.is_visible()) else { return };
        let script = format!("window.hubUpdate && window.hubUpdate({update})");
        if !self.pushed.should_push(&script, Instant::now()) {
            return;
        }
        if let Err(e) = webview.evaluate_script(&script) {
            self.error(&format!("window update failed: {e}"));
        }
    }

    fn menu_click(&mut self, id: &str, target: &EventLoopWindowTarget<UserEvent>) {
        match id {
            menu::OPEN => self.open(target),
            menu::QUIT => self.running.store(false, Ordering::SeqCst),
            _ if id.starts_with(menu::LAUNCH_PREFIX) => {
                match menu::launch_target(id, &self.instrument_apps()).cloned() {
                    Some(app) => self.launch_app(app),
                    None => self.error(&format!("menu: {id} is no longer installed")),
                }
            }
            _ => match id.strip_prefix(menu::PICK_PREFIX).map(choice::parse_pick) {
                Some(Ok(pick)) => {
                    if let Some(Target::Prk4(key)) = &pick
                        && let (Some(apps), Some(pid)) = (self.apps.as_ref(), instrument_app::key_pid(key))
                    {
                        apps.activate(pid);
                    }
                    if let Some(Target::Drums) = &pick {
                        let drums = menu::drums_app(&self.instrument_apps()).map(|a| a.bundle.display().to_string());
                        if let (Some(apps), Some(bundle)) = (self.apps.as_ref(), drums) {
                            apps.activate_bundle(bundle);
                        }
                    }
                    self.user_pick(pick);
                }
                Some(Err(e)) => self.error(&format!("menu: {e}")),
                None => {}
            },
        }
    }

    fn ipc(&mut self, body: &str) {
        match ipc::parse(body) {
            Ok(Request::Pick(pick)) => self.user_pick(pick),
            Ok(Request::RestoreDefaultsRequest) => self.restore.request(Instant::now()),
            Ok(Request::RestoreDefaults) if self.restore.confirm(Instant::now()) => self.send(Command::RestoreDefaults),
            Ok(Request::RestoreDefaults) => self.error("restore defaults rejected: not requested first"),
            Ok(Request::ExportSettings) => self.export_settings(),
            Ok(Request::ImportSettings) => self.import_settings(),
            Ok(Request::ImportApply) => match self.import.confirm() {
                Some(new) => match settings::apply(&self.dir, &new) {
                    Ok(()) => {
                        self.user_pick(new.choice);
                        if new.macros.is_some() {
                            self.send(Command::ReloadMacros);
                        }
                    }
                    Err(e) => self.error(&format!("import not applied: {e}")),
                },
                None => self.error("import rejected: no validated import is pending"),
            },
            Ok(Request::ImportCancel) => {
                self.import.cancel();
                self.status("import cancelled");
            }
            Ok(Request::Hide) => self.hide(),
            Ok(Request::Quit) => self.running.store(false, Ordering::SeqCst),
            Err(e) => self.error(&format!("window message rejected: {e}")),
        }
    }

    fn export_settings(&mut self) {
        let current = settings::current(&self.dir);
        let proxy = self.proxy.clone();
        let started = self.dialogs.as_ref().is_some_and(|d| d.export(current, move |o| deliver(proxy, o)));
        if !started {
            self.error("a settings dialog is already open");
        }
    }

    fn import_settings(&mut self) {
        let proxy = self.proxy.clone();
        let started = self.dialogs.as_ref().is_some_and(|d| d.import(move |o| deliver(proxy, o)));
        if !started {
            self.error("a settings dialog is already open");
        }
    }

    /// The registry's apps, polled for changes first (a cheap mtime check every few seconds).
    fn instrument_apps(&mut self) -> Vec<InstrumentApp> {
        let Some(registry) = self.registry.as_mut() else { return registry::with_fallback(Vec::new()) };
        registry.poll(Instant::now());
        registry.apps()
    }

    /// An instrument app entry while its standalone is not linked: launch it on a worker, pick it
    /// once it links.
    fn launch_app(&mut self, app: InstrumentApp) {
        let Some(hub) = self.hub.as_ref() else { return };
        let shared = Arc::clone(&hub.shared);
        let linked = move || menu::choice_id_list(hub_thread::lock(&shared).snapshot());
        let proxy = self.proxy.clone();
        let clicked = self.user_picks;
        let started = self.apps.as_ref().is_some_and(|a| {
            a.launch(app.clone(), linked, move |outcome| {
                if let Some(proxy) = proxy {
                    let _ = proxy.send_event(UserEvent::Launch(outcome));
                }
            })
        });
        if started {
            self.launch_clicked = clicked;
        }
        self.status(&format!("starting {}…", app.name));
    }

    /// A pick the user made (menu, window or import): it also overrides a pending launch's pick.
    fn user_pick(&mut self, pick: Option<Target>) {
        self.user_picks += 1;
        self.send(Command::Pick(pick));
    }

    /// The launch worker finished: pick the linked standalone, or say why not (choice unchanged).
    fn launch_done(&mut self, outcome: LaunchOutcome) {
        match outcome {
            LaunchOutcome::Linked(_) => {
                if let Some(Ok(pick)) =
                    instrument_app::linked_pick(&outcome, self.launch_clicked, self.user_picks).map(choice::parse_pick)
                {
                    self.send(Command::Pick(pick));
                }
            }
            LaunchOutcome::Failed(why) => self.status(&why),
        }
    }

    /// A dialog finished: report it; a valid import with changes waits for the window's confirmation.
    fn dialog_done(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Cancelled => {}
            Outcome::Exported(path) => self.status(&format!("settings exported to {}", path.display())),
            Outcome::ExportFailed(e) => self.dialog_failed("Export", &e),
            Outcome::ImportFailed(e) => self.dialog_failed("Import", &e),
            Outcome::Import { path, settings: new } => {
                let changes = settings::changes(&settings::current(&self.dir), &new);
                if changes.is_empty() {
                    self.status(&format!("import {}: nothing changes", path.display()));
                    return;
                }
                self.import.hold(*new);
                self.show_import(&serde_json::json!({"path": path.display().to_string(), "changes": changes}));
            }
        }
    }

    fn dialog_failed(&self, operation: &str, error: &str) {
        self.error(error);
        self.show_import(&serde_json::json!({"error": error, "operation": operation}));
    }

    /// Shows an import preview or error in the window (if it is open).
    fn show_import(&self, info: &serde_json::Value) {
        if let Some((_, webview)) = self.window.as_ref()
            && let Err(e) = webview.evaluate_script(&format!("window.hubImport && window.hubImport({info})"))
        {
            self.error(&format!("window update failed: {e}"));
        }
    }

    fn status(&self, line: &str) {
        if let Some(hub) = self.hub.as_ref() {
            hub_thread::lock(&hub.shared).status(line);
        }
    }

    fn open(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        if self.window.is_none() {
            match self.build_window(target) {
                Ok(window) => self.window = Some(window),
                Err(e) => return self.error(&format!("cannot open the window: {e}")),
            }
        }
        if let Some((window, _)) = self.window.as_ref() {
            window.set_visible(true);
            window.set_focus();
        }
        self.pushed.reset();
        self.refresh();
    }

    fn build_window(&self, target: &EventLoopWindowTarget<UserEvent>) -> Result<(Window, WebView), String> {
        let window = WindowBuilder::new()
            .with_title("XL Control Hub")
            .with_inner_size(WINDOW_SIZE)
            .build(target)
            .map_err(|e| e.to_string())?;
        let proxy = self.proxy.clone();
        let webview = WebViewBuilder::new()
            .with_html(INDEX)
            .with_initialization_script(format!("window.HUB_MAPPING = {};", mapping_json()))
            .with_ipc_handler(move |request| {
                if let Some(proxy) = proxy.as_ref() {
                    let _ = proxy.send_event(UserEvent::Ipc(request.body().clone()));
                }
            })
            // The UI is local and static: it never leaves its own page.
            .with_navigation_handler(|url| ipc::navigation_allowed(&url))
            .build(&window)
            .map_err(|e| e.to_string())?;
        Ok((window, webview))
    }

    fn hide(&mut self) {
        if let Some((window, _)) = self.window.as_ref() {
            window.set_visible(false);
        }
    }

    fn send(&mut self, command: Command) {
        if let Some(hub) = self.hub.as_ref()
            && hub.commands.send(command).is_err()
        {
            self.error("the hub session has stopped");
        }
    }

    fn error(&self, line: &str) {
        eprintln!("xl-control-hub-app: {line}");
        if let Some(hub) = self.hub.as_ref() {
            hub_thread::lock(&hub.shared).error(line);
        }
    }

    /// Quit: the session hands the controller back (waiting at most `SHUTDOWN_WAIT`), then the lock
    /// is released. Safe to call twice (Quit sets `Exit`, then tao still sends `LoopDestroyed`).
    fn shutdown(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(hub) = self.hub.take() {
            match hub_thread::join_within(hub.handle, SHUTDOWN_WAIT) {
                Some(Ok(())) => {}
                Some(Err(_)) => eprintln!("xl-control-hub-app: the hub session panicked"),
                None => eprintln!("xl-control-hub-app: the hub session did not stop within {SHUTDOWN_WAIT:?}; exiting"),
            }
        }
        self.window = None;
        self.tray = None;
        self.lock = None;
    }
}

/// Hands a dialog outcome to the event loop (the worker thread cannot touch the window).
fn deliver(proxy: Option<EventLoopProxy<UserEvent>>, outcome: Outcome) {
    if let Some(proxy) = proxy {
        let _ = proxy.send_event(UserEvent::Dialog(outcome));
    }
}

fn native_menu(entries: &[Entry]) -> Menu {
    let menu = Menu::new();
    for entry in entries {
        let result = match entry {
            Entry::Info(text) => menu.append(&MenuItem::new(text, false, None)),
            Entry::Pick { id, label, checked } => {
                menu.append(&CheckMenuItem::with_id(id.as_str(), label, true, *checked, None))
            }
            Entry::Separator => menu.append(&PredefinedMenuItem::separator()),
            Entry::Command { id, label } => menu.append(&MenuItem::with_id(*id, *label, true, None)),
        };
        if let Err(e) = result {
            eprintln!("xl-control-hub-app: menu item: {e}");
        }
    }
    menu
}

fn tray_icon() -> Icon {
    let (width, height) = menu::ICON_SIZE;
    match Icon::from_rgba(menu::icon_rgba(), width, height) {
        Ok(icon) => icon,
        Err(e) => unreachable!("the icon size is constant: {e}"),
    }
}
