#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
mod bonus;
mod changes;
mod crashes;
mod download;
mod feed;
mod game;
mod hero;
mod hosts;
mod ini;
mod install;
#[cfg_attr(target_os = "linux", path = "wine.rs")]
mod launch;
mod modloader;
mod screens;
mod settings;
#[cfg_attr(target_os = "linux", path = "linux.rs")]
mod shell;
mod software;
mod ui;
mod window;
use anyhow::Result;
use eframe::egui::{self, Ui};
use game::{Editor, Files, Profile};
use std::{
    fs,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

struct LaunchContext {
    password: String,
    previous: Vec<crashes::LogEnd>,
}

enum Message {
    Started(launch::Game, LaunchContext),
    Crash(PathBuf, String, Vec<crashes::Report>),
    Feed(feed::Feed),
    Update(String, Vec<String>),
    Backdrops(Vec<egui::TextureHandle>),
    Progress(String, f32),
    Done(Result<(String, Option<PathBuf>)>),
}
#[derive(PartialEq, Clone, Copy)]
enum Page {
    Home,
    News,
    Settings,
}
fn load_profile(home: &std::path::Path) -> std::io::Result<Option<Profile>> {
    let path = home.join("profile.json");
    match fs::read(&path) {
        Ok(bytes) => {
            if let Ok(profile) = serde_json::from_slice(&bytes) {
                return Ok(Some(profile));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if matches!(path.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
            {
                return Ok(None);
            }
        }
        // The file may be fine and only locked: keep it and save nothing in this session.
        Err(e) => return Err(e),
    }
    if !path.symlink_metadata()?.is_file() {
        return Err(std::io::Error::other("Проверьте profile.json"));
    }
    fs::rename(&path, home.join("profile.json.bad"))?;
    Ok(None)
}

#[test]
fn preserve_invalid_profile() -> Result<()> {
    let home = std::env::temp_dir().join(format!("sfrp-bad-profile-{}", std::process::id()));
    fs::create_dir(&home)?;
    assert!(load_profile(&home)?.is_none());
    let path = home.join("profile.json");
    fs::write(&path, b"{")?;
    assert!(load_profile(&home)?.is_none() && !path.exists());
    fs::write(&path, b"broken")?;
    assert!(load_profile(&home)?.is_none() && !path.exists());
    assert_eq!(fs::read(home.join("profile.json.bad"))?, b"broken");
    fs::create_dir(&path)?;
    assert!(load_profile(&home).is_err() && path.is_dir());
    fs::remove_dir_all(home)?;
    Ok(())
}

struct Launcher {
    gl_warmup: u8,
    home: PathBuf,
    exe: PathBuf,
    profile: Profile,
    profile_readonly: bool,
    files: Files,
    editor: Option<Editor>,
    page: Page,
    #[cfg(windows)]
    window: window::Window,
    dialog: Option<screens::Dialog>,
    closing: bool,
    quit_after_pause: bool,
    before_settings: Page,
    entered: Option<Instant>,
    enter_from: egui::Vec2,
    launching: bool,
    crashes: Vec<crashes::Report>,
    /// Least free memory seen while the game is running.
    memory: Option<u64>,
    available: bool,
    reset_scroll: bool,
    config_list: bool,
    section: settings::Section,
    feed: Option<feed::Feed>,
    next: Instant,
    update: Option<(String, Vec<String>)>,
    /// The background slider is being dragged, show the full scene behind the settings.
    preview: bool,
    build_update: bool,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    status: String,
    busy: bool,
    switching: bool,
    running: Option<launch::Game>,
    launch_context: Option<LaunchContext>,
    game_check: Instant,
    game_visible: bool,
    stopped: std::sync::Arc<std::sync::atomic::AtomicBool>,
    failed: bool,
    progress: f32,
    art: ui::Art,
}
impl Launcher {
    fn new(ctx: &egui::Context, home: PathBuf, applying: Option<String>) -> Result<Self> {
        let mut exe = std::env::current_exe()?;
        let mut update_error = None;
        if let Some(expected) = applying {
            match download::apply_update(&exe, &expected) {
                Ok(installed) => exe = installed,
                Err(e) => update_error = Some(format!("{e:#}")),
            }
        }
        #[cfg(windows)]
        shell::refresh(&home, &exe);
        let saved = load_profile(&home);
        let profile_readonly = saved.is_err();
        let saved = saved.unwrap_or_default();
        // A new player has nothing to compare with.
        let notes = saved.as_ref().map_or(vec![], |p| changes::since(&p.seen));
        let mut profile = saved.unwrap_or_else(|| Profile {
            server: game::SERVER.into(),
            dim: game::dim(),
            load_dim: game::dim(),
            ..Default::default()
        });
        profile.seen = env!("CARGO_PKG_VERSION").into();
        if profile.server == hosts::OLD_SERVER {
            profile.server = hosts::SERVER.into();
        }
        if profile.nicks.is_empty() {
            profile.remember_nick();
        }
        let pending = install::Job::pending(&home).filter(|job| {
            if !job.completed() {
                return true;
            }
            profile.folder = job.dest.clone();
            profile.standard = true;
            if let Err(e) = job.finalize(&home) {
                update_error
                    .get_or_insert_with(|| format!("Сборка установлена. Ошибка очистки: {e}"));
            }
            false
        });
        let (tx, rx) = mpsc::channel();
        let files = Files::scan(&profile.folder);
        let build_update = profile.standard && download::newer_build(&profile.folder);
        let update_tx = tx.clone();
        let repaint = ctx.clone();
        thread::spawn(move || {
            if let Ok(Some((version, notes))) = download::available_update() {
                let _ = update_tx.send(Message::Update(version, notes));
                repaint.request_repaint();
            }
        });
        let (hero_tx, hero_ctx, hero_home) = (tx.clone(), ctx.clone(), home.clone());
        let (hero_game, hero_dim) = (profile.folder.clone(), profile.load_dim);
        thread::spawn(move || {
            // Offline or on any error the previous scenes stay on screen.
            let _ = hero::refresh(&hero_ctx, &hero_home, |scenes| {
                let _ = hero_tx.send(Message::Backdrops(scenes));
                hero_ctx.request_repaint();
            });
            let _ = hero::loading_screen(&hero_home, &hero_game, hero_dim);
        });
        let missing =
            !profile.folder.as_os_str().is_empty() && game::check(&profile.folder).is_err();
        let progress = pending
            .as_ref()
            .map_or(0., |job| job.saved() as f32 / install::asset().size as f32);
        let crash_reports = crashes::list(&home);
        let mut launcher = Self {
            gl_warmup: 0,
            #[cfg(windows)]
            window: window::Window::init(&home),
            home,
            exe,
            available: !missing && !profile.folder.as_os_str().is_empty(),
            profile,
            profile_readonly,
            files,
            editor: None,
            page: Page::Home,
            dialog: pending
                .map(|job| screens::Dialog::Transfer(install::Transfer::new(job)))
                .or_else(|| {
                    (!notes.is_empty()).then_some(screens::Dialog::Changes(
                        changes::View::Release {
                            update: None,
                            notes,
                        },
                    ))
                }),
            closing: false,
            quit_after_pause: false,
            before_settings: Page::Home,
            entered: None,
            enter_from: egui::Vec2::ZERO,
            launching: false,
            crashes: crash_reports,
            memory: None,
            reset_scroll: false,
            config_list: false,
            section: settings::Section::Files,
            feed: None,
            next: Instant::now(),
            update: None,
            preview: false,
            build_update,
            tx,
            rx,
            failed: missing || update_error.is_some(),
            status: if let Some(error) = update_error {
                error
            } else if missing {
                "Проверьте папку игры в настройках".into()
            } else {
                String::new()
            },
            busy: false,
            switching: false,
            running: None,
            launch_context: None,
            game_check: Instant::now(),
            game_visible: false,
            stopped: Default::default(),
            progress,
            art: ui::Art::new(ctx),
        };
        launcher.store();
        Ok(launcher)
    }
    /// Only while the game is closed, it may be reading the picture otherwise.
    fn next_loading_screen(&self) {
        if self.running.is_none() && !self.launching {
            let (home, game) = (self.home.clone(), self.profile.folder.clone());
            let dim = self.profile.load_dim;
            thread::spawn(move || hero::loading_screen(&home, &game, dim));
        }
    }
    fn store(&mut self) {
        if self.profile_readonly {
            self.failed = true;
            self.status = "Не удалось прочитать profile.json. Настройки не сохраняются".into();
            return;
        }
        if let Err(e) = serde_json::to_vec_pretty(&self.profile)
            .map_err(std::io::Error::other)
            .and_then(|bytes| {
                // Written on every keystroke, so never leave a half-written profile.
                let tmp = self.home.join("profile.json.tmp");
                fs::write(&tmp, bytes)?;
                fs::rename(tmp, self.home.join("profile.json"))
            })
        {
            self.failed = true;
            self.status = e.to_string()
        }
    }
    fn choose(&mut self, p: PathBuf, standard: bool) {
        if let Err(e) = game::check(&p) {
            self.failed = true;
            self.status = e.to_string();
            return;
        }
        let same = p.canonicalize().is_ok_and(|path| {
            self.profile
                .folder
                .canonicalize()
                .is_ok_and(|old| old == path)
        });
        if !same {
            self.running = None;
            self.launch_context = None;
            self.memory = None;
            self.game_visible = false;
            self.profile.folder = p;
        }
        self.game_check = Instant::now();
        self.files = Files::scan(&self.profile.folder);
        self.profile.standard = standard || (same && self.profile.standard);
        self.build_update = self.profile.standard && download::newer_build(&self.profile.folder);
        self.available = true;
        self.editor = None;
        self.config_list = false;
        self.section = settings::Section::Files;
        self.store();
    }
    fn start_install(&mut self, ui: &Ui, job: install::Job) {
        let transfer = install::Transfer::new(job.clone());
        let control = transfer.control.clone();
        self.dialog = Some(screens::Dialog::Transfer(transfer));
        self.closing = false;
        self.start(ui, move |progress| {
            let dest = download::game(&job, progress, &control)?;
            Ok(("Стандартная сборка установлена".into(), Some(dest)))
        });
    }
    fn start(
        &mut self,
        ui: &Ui,
        job: impl FnOnce(&download::Progress) -> Result<(String, Option<PathBuf>)> + Send + 'static,
    ) {
        let tx = self.tx.clone();
        let ctx = ui.ctx().clone();
        self.busy = true;
        self.failed = false;
        self.progress = 0.;
        self.status = "Подготовка…".into();
        thread::spawn(move || {
            let result = job(&|s, v| {
                let _ = tx.send(Message::Progress(s.into(), v));
                ctx.request_repaint();
            });
            let _ = tx.send(Message::Done(result));
            ctx.request_repaint();
        });
    }
}
impl eframe::App for Launcher {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        use egui::{Event, Key};
        // Called once per frame, even when egui requests multiple layout passes.
        if self.gl_warmup > 0 {
            self.gl_warmup -= 1;
            if self.gl_warmup == 0 {
                let _ = fs::remove_file(self.home.join(GL_MARKER));
            } else {
                ctx.request_repaint();
            }
        }
        if self.dialog.is_some()
            || ctx.memory(|m| m.any_popup_open())
            || ctx
                .memory(|m| m.focused())
                .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some())
        {
            return;
        }
        // Intercept before egui moves widget focus on Tab or the arrow keys.
        input.events.retain(|event| {
            let Event::Key {
                key,
                pressed: true,
                modifiers,
                repeat,
                ..
            } = event
            else {
                return true;
            };
            if modifiers.alt || modifiers.command || modifiers.ctrl {
                return true;
            }
            let back = match key {
                Key::Tab => modifiers.shift,
                Key::ArrowLeft | Key::ArrowUp => true,
                Key::ArrowRight | Key::ArrowDown => false,
                _ => return true,
            };
            if !repeat {
                if self.page == Page::Settings && matches!(key, Key::ArrowUp | Key::ArrowDown) {
                    self.step_section(back);
                    return false;
                }
                let pages = [Page::Home, Page::News, Page::Settings];
                let i = pages.iter().position(|p| *p == self.page).unwrap();
                ctx.memory_mut(|m| m.stop_text_input());
                self.navigate(pages[(i + if back { 2 } else { 1 }) % pages.len()]);
            }
            false
        });
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        #[cfg(windows)]
        self.window.save(&self.home);
        self.store()
    }
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.frame(ctx);
    }
}

impl Launcher {
    fn frame(&mut self, ctx: &egui::Context) {
        if Instant::now() >= self.next {
            self.next = Instant::now() + Duration::from_secs(300);
            let tx = self.tx.clone();
            let ctx = ctx.clone();
            let home = self.home.clone();
            let initial = self.feed.is_none();
            thread::spawn(move || {
                if initial {
                    if let Some(saved) = feed::Feed::cached(&home) {
                        let _ = tx.send(Message::Feed(saved));
                        ctx.request_repaint();
                    }
                }
                let _ = tx.send(Message::Feed(feed::Feed::load(&home)));
                ctx.request_repaint();
            });
        }
        ctx.request_repaint_after(self.next.saturating_duration_since(Instant::now()));
        while let Ok(message) = self.rx.try_recv() {
            match message {
                Message::Backdrops(scenes) => self.art.backdrops = scenes,
                Message::Update(version, notes) => {
                    if self.dialog.is_none() && self.running.is_none() && !self.launching {
                        self.closing = false;
                        self.dialog = Some(screens::Dialog::Changes(changes::View::Release {
                            update: Some(version.clone()),
                            notes: notes.clone(),
                        }));
                    } else if !self.busy && self.status.is_empty() {
                        self.status = format!("Доступна версия {version} · Настройки → Лаунчер");
                    }
                    self.update = Some((version, notes));
                }
                Message::Crash(folder, message, reports) => {
                    self.crashes = reports;
                    if !self.busy && self.running.is_none() && self.profile.folder == folder {
                        self.failed = true;
                        self.status = message;
                    }
                }
                Message::Feed(mut f) => {
                    if let Some(previous) = &mut self.feed {
                        f.keep_saved(previous);
                    }
                    f.prepare_text(ctx);
                    self.feed = Some(f)
                }
                Message::Progress(s, v) => {
                    self.status = s;
                    self.progress = v
                }
                Message::Started(game, context) => {
                    self.running = Some(game);
                    self.launch_context = Some(context);
                }
                Message::Done(mut result) => {
                    self.busy = false;
                    let launched = std::mem::take(&mut self.launching);
                    if launched && self.stopped.load(std::sync::atomic::Ordering::Acquire) {
                        // Stop can arrive between the worker's final poll and this handoff.
                        #[cfg(windows)]
                        if let Some(game) = self.running.take() {
                            let _ = game.stop(&self.stopped);
                            self.launch_context = None;
                        }
                        result = Ok(("Запуск отменён".into(), None));
                    }
                    self.crashes = crashes::list(&self.home);
                    if std::mem::take(&mut self.switching)
                        || (launched && result.as_ref().is_ok_and(|(s, _)| !s.is_empty()))
                    {
                        self.files = Files::scan(&self.profile.folder);
                    }
                    self.game_check = Instant::now();
                    self.available = !self.profile.folder.as_os_str().is_empty()
                        && game::check(&self.profile.folder).is_ok();
                    if let Some(screens::Dialog::Transfer(t)) = &self.dialog {
                        if let Ok((message, _)) = &mut result {
                            if let Err(e) = t.job.finalize(&self.home) {
                                message.push_str(&format!(". Ошибка очистки: {e}"));
                            }
                            self.dialog = None;
                        } else {
                            self.progress = t.job.saved() as f32 / install::asset().size as f32;
                            if t.control.check().is_err() {
                                self.status = "Загрузка приостановлена".into();
                                continue;
                            }
                        }
                    }
                    self.failed = result.is_err();
                    match result {
                        Ok((s, path)) => {
                            self.status = s;
                            if let Some(p) = path {
                                self.choose(p, true)
                            }
                        }
                        Err(e) => {
                            self.status = if e.is::<reqwest::Error>() {
                                "Не удалось загрузить файлы. Проверьте подключение и повторите попытку".into()
                            } else {
                                format!("{e:#}")
                            }
                        }
                    }
                }
            }
        }
        if self.available && !self.launching {
            if Instant::now() >= self.game_check {
                self.game_check = Instant::now() + Duration::from_secs(1);
                if self.running.as_ref().is_none_or(launch::Game::exited) {
                    if matches!(self.dialog, Some(screens::Dialog::Stop)) {
                        self.closing = true;
                    }
                    let played = self.running.take();
                    let context = self.launch_context.take();
                    self.running = launch::Game::running(&self.profile.folder).unwrap_or_default();
                    self.game_visible = false;
                    if let Some(game) = played.filter(|_| self.running.is_none()) {
                        let mut exit = game.exit(self.memory.take());
                        let (home, mut profile, tx, ctx) = (
                            self.home.clone(),
                            self.profile.clone(),
                            self.tx.clone(),
                            ctx.clone(),
                        );
                        if let Some(context) = context {
                            profile.password = context.password;
                            exit.previous = context.previous;
                        }
                        thread::spawn(move || {
                            if let Ok(Some(d)) = crashes::save(&home, &profile, &exit, "", None) {
                                let _ = tx.send(Message::Crash(
                                    profile.folder,
                                    d.diagnosis.message(),
                                    crashes::list(&home),
                                ));
                                ctx.request_repaint();
                            }
                        });
                        self.next_loading_screen();
                    }
                }
                if self.running.is_some() {
                    let free = launch::free_memory();
                    self.memory = self.memory.map_or(free, |m| free.map(|f| f.min(m)));
                }
                if let Some(game) = self.running.as_ref().filter(|_| !self.busy) {
                    match game.visible() {
                        Ok(visible) => self.game_visible = visible,
                        Err(e) => {
                            self.game_visible = false;
                            self.failed = true;
                            self.status = e.to_string();
                        }
                    }
                }
            }
            ctx.request_repaint_after(self.game_check.saturating_duration_since(Instant::now()));
        }
        // egui marks repeated keydowns only after raw_input_hook.
        if ctx.input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key {
                        key: egui::Key::Escape,
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            })
        }) && !ui::cancelling_percent(ctx)
        {
            self.back(ctx);
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.busy {
            if let Some(screens::Dialog::Transfer(t)) = &self.dialog {
                t.control.pause();
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.quit_after_pause = true;
            }
        }
        if self.quit_after_pause && !self.busy {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.render(ctx);
    }
}
const GL_MARKER: &str = "opengl-start.txt";
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn try_gl(marker: &std::path::Path, software: bool, opengl: bool) -> bool {
    if software || (!opengl && fs::read_to_string(marker).is_ok_and(|v| v == VERSION)) {
        return false;
    }
    // Without a writable marker a crashing driver could prevent every launch.
    fs::write(marker, VERSION).is_ok() || opengl
}

#[test]
fn renderer_retries_after_upgrade_or_override() -> Result<()> {
    let marker = std::env::temp_dir().join(format!("sfrp-gl-{}", std::process::id()));
    assert!(!try_gl(&marker, true, false));
    assert!(!marker.exists());
    assert!(try_gl(&marker, false, false));
    assert!(!try_gl(&marker, false, false));
    assert!(try_gl(&marker, false, true));
    assert!(!try_gl(&marker, true, true));
    fs::write(&marker, "0.0.0")?;
    assert!(try_gl(&marker, false, false));
    assert!(!try_gl(&marker.join("unwritable"), false, false));
    fs::remove_file(marker)?;
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        let message = format!(
            "Не удалось открыть окно лаунчера в программном режиме. Перезапустите компьютер и попробуйте снова в локальном сеансе рабочего стола. Если ошибка повторится, передайте этот текст поддержке.\n\n{error:#}"
        );
        eprintln!("{message}");
        rfd::MessageDialog::new()
            .set_title(window::TITLE)
            .set_description(message)
            .set_level(rfd::MessageLevel::Error)
            .show();
    }
}

fn run() -> Result<()> {
    let Some(home) = shell::home() else {
        return Ok(());
    };
    let mut args = std::env::args_os().skip(1);
    let (mut software, mut opengl, mut applying) = (false, false, None);
    while let Some(arg) = args.next() {
        if arg == "--apply-update" {
            applying = args.next().and_then(|s| s.into_string().ok());
        } else if arg == "--software" {
            software = true;
        } else if arg == "--opengl" {
            opengl = true;
        }
    }
    let _ = fs::create_dir_all(&home);
    let instance = match shell::instance(&home, applying.is_some()) {
        Ok(lock) => Some(lock),
        Err(e) if shell::busy(&e) => return Ok(()),
        Err(_) => None, // A read-only profile must still be usable.
    };
    #[cfg(windows)]
    window::set_app_id();
    let viewport = egui::ViewportBuilder::default()
        .with_title(window::TITLE)
        .with_icon(
            eframe::icon_data::from_png_bytes(include_bytes!("../assets/sfrp.png"))
                .expect("Embedded Brentwood taskbar icon"),
        )
        .with_inner_size([1440., 860.])
        .with_min_inner_size([960., 600.])
        .with_resizable(true)
        .with_decorations(false)
        .with_maximize_button(true);
    let marker = home.join(GL_MARKER);
    // The staged executable renames itself only after a window exists. Keep
    // this one-shot handoff independent of drivers, even a native GL crash.
    if applying.is_some() || !try_gl(&marker, software, opengl) {
        return std::panic::catch_unwind(|| software::run(viewport, home, applying))
            .unwrap_or_else(|_| anyhow::bail!("Ошибка программной отрисовки"));
    }

    let result = std::panic::catch_unwind(|| {
        eframe::run_native(
            window::TITLE,
            eframe::NativeOptions {
                viewport,
                centered: true,
                #[cfg(windows)]
                window_builder: Some(Box::new(window::fit_work_area)),
                ..Default::default()
            },
            Box::new(move |cc| {
                let mut launcher = Launcher::new(&cc.egui_ctx, home, None)?;
                launcher.gl_warmup = 3;
                Ok(Box::new(launcher))
            }),
        )
    });
    if matches!(result, Ok(Ok(()))) {
        let _ = fs::remove_file(marker);
        return Ok(());
    }
    let _ = fs::write(marker, VERSION);
    drop(instance);
    std::process::Command::new(std::env::current_exe()?)
        .arg("--software")
        .spawn()?;
    Ok(())
}
