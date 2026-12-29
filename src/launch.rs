use crate::{
    crashes::{self, settings, Fix},
    download,
    game::{self, Profile},
};
use anyhow::{bail, ensure, Context, Result};
use std::{
    ffi::OsString,
    fs,
    io::{self, Write},
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    },
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

pub fn log(home: &Path, message: impl std::fmt::Display) {
    let path = home.join("launch.log");
    if fs::metadata(&path).is_ok_and(|m| m.len() > 128 * 1024) {
        let _ = fs::rename(&path, home.join("launch.old.log"));
    }
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{} {message}", chrono::Utc::now().to_rfc3339());
    }
}

impl Profile {
    pub fn launch(
        &self,
        home: &Path,
        progress: &download::Progress,
        control: &crate::install::Control,
    ) -> Result<(String, Game, Vec<crashes::LogEnd>)> {
        log(home, format_args!("Play · {}", self.folder.display()));
        self.run_game(home, progress, control).map_err(|e| {
            if control.check().is_ok() {
                log(home, format_args!("Ошибка: {e:#}"));
            }
            anyhow::anyhow!("{e:#}")
        })
    }

    fn run_game(
        &self,
        home: &Path,
        progress: &download::Progress,
        control: &crate::install::Control,
    ) -> Result<(String, Game, Vec<crashes::LogEnd>)> {
        let stopped = &control.stop;
        let start = Instant::now();
        let nick = self.player_name()?;
        let (host, port) = game::server_parts(&self.server)?;
        let guard = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(home.join("play.lock"))?;
        guard.try_lock().context("Другой лаунчер запускает игру")?;
        let idle = || -> Result<()> {
            ensure!(
                !other_game()?,
                "Запущена другая GTA SA. Закройте её и повторите запуск"
            );
            Ok(())
        };
        idle()?;
        let settings = settings::path();
        if let Some(file) = &settings {
            settings::recover(file)
                .context("Не удалось вернуть gta_sa.set из gta_sa.set.sfrp-pending")?;
        }
        crate::bonus::recover(&self.folder)?;
        self.verify(progress).map_err(|e| {
            anyhow::anyhow!("{e:#}. Проверьте папку игры и восстановите исходные файлы")
        })?;
        log(
            home,
            format_args!("Проверка файлов · {} мс", start.elapsed().as_millis()),
        );
        let dns = Instant::now();
        progress("Проверяем адрес сервера", 0.);
        let ip = crate::hosts::ip(host, port)?;
        log(
            home,
            format_args!("Адрес сервера · {} мс", dns.elapsed().as_millis()),
        );
        let prepare = Instant::now();
        let path = self.folder.join("gta_sa.exe").canonicalize()?;
        let dotted = Self::needs_samp_cli(nick);
        let client_name = if dotted { "SA:MP" } else { "open.mp" };
        let mut cmd = if dotted {
            use std::os::windows::process::CommandExt;
            let exe =
                download::samp_cli(home, &|s, p| progress(&format!("SA:MP · {s}"), p), control)
                    .context("Не удалось подготовить клиент SA:MP")?;
            let mut cmd = Command::new(exe);
            cmd.creation_flags(0x08000000) // CREATE_NO_WINDOW
                .current_dir(&self.folder)
                .args([
                    "--host",
                    &ip,
                    "--port",
                    port,
                    "--nickname",
                    nick,
                    "--game-path",
                ])
                .arg(self.folder.join("gta_sa.exe"));
            if !self.password.is_empty() {
                cmd.arg("--password").arg(&self.password);
            }
            cmd
        } else {
            let exe = download::omp(
                home,
                &|s, p| progress(&format!("open.mp · {s}"), p),
                control,
            )
            .context("Не удалось подготовить open.mp")?;
            let mut cmd = Command::new(exe);
            cmd.current_dir(home)
                .arg("--no-omp")
                .args(["--host", &ip, "--port", port, "--name", nick, "--gamepath"])
                .arg(&self.folder);
            if !self.password.is_empty() {
                cmd.arg(format!("--password={}", self.password));
            }
            cmd
        };
        log(
            home,
            format_args!(
                "Подготовка {client_name} · {} мс",
                prepare.elapsed().as_millis()
            ),
        );
        let mut tried = String::new();
        let mut again = false;
        let mut reset = false;
        let mut window = false;
        let mut step = None;
        let mut previous_report: Option<PathBuf> = None;
        loop {
            let result = (|| {
                control.check()?;
                idle()?;
                control.check()?;
                progress(&format!("Запускаем {client_name}"), 0.);
                self.wait_for_game(home, progress, &path, &mut cmd, client_name, stopped)
            })();
            let cancelled = stopped.load(Ordering::Acquire);
            if cancelled {
                if let Ok((game, _)) = &result {
                    // A trial must be stopped before restoring its files.
                    game.stop(&AtomicBool::new(false))?;
                }
            }
            let early = result
                .as_ref()
                .err()
                .and_then(|e| e.downcast_ref::<EarlyExit>());
            // Some starts fail once at random. Change nothing until a plain retry fails too.
            if !again && !cancelled && early.is_some_and(|e| e.1) {
                again = true;
                tried = "повторный запуск".into();
                log(home, "Игра закрылась при запуске · повторный запуск");
                progress("Игра закрылась при запуске. Повторяем…", 0.);
                thread::sleep(Duration::from_millis(250));
                continue;
            }
            let diagnosis = early.filter(|_| !cancelled).map(|e| {
                progress("Проверяем причину сбоя", 0.);
                let state = match &step {
                    Some(Trial::Window(w)) => Some(w.state()),
                    _ => None,
                };
                crashes::save(home, self, &e.0, &tried, state)
            });
            let success = result.is_ok() && !cancelled;
            let mut message = String::new();
            match step.take() {
                Some(Trial::Settings(file)) if success => {
                    let backup = settings::keep(&file)?;
                    message = format!(
                        "Настройки GTA сброшены. Для возврата закройте игру, отложите новый gta_sa.set и переименуйте {} в gta_sa.set",
                        backup.display()
                    );
                }
                Some(Trial::Settings(file)) => {
                    idle()?;
                    settings::recover(&file)?;
                }
                Some(Trial::Window(w)) => {
                    w.finish(&self.folder, success)?;
                    if success {
                        message =
                            "Оконный режим выключен. Вернуть его можно в Настройки → Бонусы".into();
                    }
                }
                None => {}
            }
            let Some(diagnosis) = diagnosis else {
                ensure!(!cancelled, "Запуск отменён");
                log(
                    home,
                    format_args!("От нажатия «Играть» · {} мс", start.elapsed().as_millis()),
                );
                let (game, previous) = result?;
                if let Some(report) = previous_report {
                    let _ = crashes::record_success(&report, &tried, &self.password);
                }
                return Ok((message, game, previous));
            };
            let Some(saved) = diagnosis? else {
                return result.map(|(game, previous)| (message, game, previous));
            };
            previous_report = saved.path;
            let d = saved.diagnosis;
            if d.fix != Some(Fix::Graphics) || early.is_none_or(|e| !e.1) {
                bail!("{}", d.message());
            }
            idle()?;
            control.check()?;
            if !reset {
                reset = true;
                if let Some(file) = &settings {
                    if settings::begin(file).context("Не удалось сохранить gta_sa.set")?
                    {
                        step = Some(Trial::Settings(file.clone()));
                        tried.push_str(", без gta_sa.set");
                        progress("Пробуем без настроек GTA", 0.);
                        continue;
                    }
                }
            }
            if !window {
                window = true;
                if let Some(trial) = crate::bonus::WindowTrial::begin(&self.folder)? {
                    step = Some(Trial::Window(trial));
                    if tried.ends_with(".set") {
                        tried.push_str(" (возвращён)");
                    }
                    tried.push_str(", без оконного режима");
                    progress("Пробуем без оконного режима", 0.);
                    continue;
                }
            }
            bail!("{}", d.message());
        }
    }
    fn wait_for_game(
        &self,
        home: &Path,
        progress: &download::Progress,
        path: &Path,
        cmd: &mut Command,
        client_name: &str,
        stopped: &AtomicBool,
    ) -> Result<(Game, Vec<crashes::LogEnd>)> {
        let cli_log = home.join("omp-launcher.log");
        let modified = || fs::metadata(&cli_log).and_then(|m| m.modified()).ok();
        let previous = modified();
        let previous_logs = crashes::before_launch(&self.folder);
        ensure!(!stopped.load(Ordering::Acquire), "Запуск отменён");
        let mut client = cmd
            .spawn()
            .with_context(|| format!("Не удалось запустить {client_name}"))?;
        log(home, format_args!("{client_name} PID {}", client.id()));
        let start = Instant::now();
        let mut game = None;
        let mut success = None;
        let mut visible_since = None;
        let mut appeared = false;
        loop {
            if stopped.load(Ordering::Acquire) {
                // Stop our helper first, then catch a child created since the last poll.
                if client.kill().is_ok() {
                    let _ = client.wait();
                }
                if game.is_none() {
                    game = find_game(Some(client.id()), path)?;
                }
                if let Some((pid, handle)) = game {
                    Game { pid, handle }.stop(&AtomicBool::new(false))?;
                }
                bail!("Запуск отменён");
            }
            if game.is_none() {
                if let Some((pid, handle)) = find_game(Some(client.id()), path)? {
                    log(home, format_args!("gta_sa.exe PID {pid}"));
                    game = Some((pid, handle));
                }
            }
            if success.is_none() {
                if let Some(status) = client.try_wait()? {
                    log(
                        home,
                        format_args!(
                            "{client_name} {status} · {} мс",
                            start.elapsed().as_millis()
                        ),
                    );
                    if !status.success() && game.as_ref().is_none_or(|(_, handle)| !exited(handle))
                    {
                        ensure!(client_name == "open.mp", "{client_name} · {status}");
                        // v1.7 writes a fresh log beside the executable. Never echo command lines.
                        let detail = fs::read_to_string(&cli_log)
                            .ok()
                            .filter(|_| modified() != previous)
                            .and_then(|s| {
                                s.lines().rev().find_map(|line| {
                                    line.split_once("CLI error: ").map(|(_, e)| e.to_owned())
                                })
                            })
                            .filter(|s| {
                                self.password.is_empty() || !s.contains(self.password.trim())
                            })
                            .unwrap_or_else(|| "См. omp-launcher.log".into());
                        bail!("open.mp · код {} · {detail}", status.code().unwrap_or(-1));
                    }
                    progress("Ожидаем запуск GTA SA", 0.);
                    success = Some(Instant::now());
                }
            }
            if let Some((pid, handle)) = &game {
                match check_game(*pid, handle) {
                    Ok(Some(hwnd)) => {
                        if !appeared {
                            appeared = true;
                            log(
                                home,
                                format_args!(
                                    "Окно GTA SA появилось через {:.1} с",
                                    start.elapsed().as_secs_f32()
                                ),
                            );
                            progress("Окно GTA SA открыто", 1.);
                            unsafe {
                                if IsIconic(hwnd) != 0 {
                                    ShowWindowAsync(hwnd, 9);
                                }
                                SetForegroundWindow(hwnd);
                            }
                        }
                        // Hand ongoing monitoring to Launcher once the window is stable and the CLI succeeded.
                        let stable = visible_since.get_or_insert_with(Instant::now).elapsed();
                        if success.is_some() && stable >= Duration::from_millis(500) {
                            log(home, "Игра готова");
                            let (pid, handle) = game.unwrap();
                            return Ok((Game { pid, handle }, previous_logs));
                        }
                    }
                    Ok(_) => visible_since = None,
                    Err(e) => {
                        if exited(handle) {
                            // The helper can return just after the game. Do not start another
                            // helper while the previous one is still active.
                            if success.is_none() && start.elapsed() < Duration::from_secs(5) {
                                thread::sleep(Duration::from_millis(50));
                                continue;
                            }
                            log(home, format_args!("gta_sa.exe PID {pid} · {e}"));
                            let exit = crashes::Exit {
                                previous: previous_logs,
                                pid: *pid,
                                window: Some(appeared),
                                code: exit_code(handle),
                                started: started(handle),
                                memory: free_memory(),
                            };
                            return Err(EarlyExit(exit, success.is_some() && !appeared).into());
                        }
                        // Keep monitoring a startup error dialog until the player closes it.
                        if start.elapsed() < Duration::from_secs(120) {
                            progress(&e.to_string(), 0.);
                            thread::sleep(Duration::from_millis(200));
                            continue;
                        }
                        return Err(e);
                    }
                }
            }
            if let Some(t) = success {
                ensure!(
                    game.is_some() || t.elapsed() < Duration::from_secs(5),
                    "{client_name} завершился, но gta_sa.exe не найден"
                );
                ensure!(
                    t.elapsed() < Duration::from_secs(120),
                    "Не появилось окно GTA SA. Проверьте игру или остановите процесс"
                );
            } else {
                ensure!(
                    start.elapsed() < Duration::from_secs(30),
                    "{client_name} не завершил запуск за 30 с"
                );
            }
            thread::sleep(Duration::from_millis(
                if start.elapsed() < Duration::from_secs(2) {
                    50
                } else {
                    100
                },
            ));
        }
    }
}

enum Trial {
    Settings(PathBuf),
    Window(crate::bonus::WindowTrial),
}

#[derive(Debug)]
struct EarlyExit(crashes::Exit, bool);
impl std::fmt::Display for EarlyExit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Игра закрылась при запуске")
    }
}
impl std::error::Error for EarlyExit {}

// Toolhelp PROCESSENTRY32W. Match the CLI's own child and the selected build,
// then keep its process handle so a recycled PID cannot pass the wait.
#[repr(C)]
struct Entry {
    size: u32,
    usage: u32,
    pid: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    name: [u16; 260],
}
// MEMORYSTATUSEX
#[repr(C)]
#[derive(Default)]
struct MemoryStatus {
    length: u32,
    load: u32,
    physical: [u64; 2],
    page_file: [u64; 2],
    address_space: [u64; 3],
}
/// Memory that can still be allocated, including the page file.
pub fn free_memory() -> Option<u64> {
    Some(memory()?.page_file[1])
}
pub fn physical_memory() -> Option<[u64; 2]> {
    Some(memory()?.physical)
}
fn memory() -> Option<MemoryStatus> {
    let mut status = MemoryStatus {
        length: std::mem::size_of::<MemoryStatus>() as u32,
        ..Default::default()
    };
    (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some(status)
}
fn started(handle: &OwnedHandle) -> std::time::SystemTime {
    let mut times = [0u64; 4];
    let [created, exit, kernel, user] = &mut times;
    let ok = unsafe { GetProcessTimes(handle.as_raw_handle(), created, exit, kernel, user) };
    // FILETIME counts 100 ns since 1601.
    let unix = times[0].saturating_sub(116_444_736_000_000_000);
    if ok == 0 || unix == 0 {
        return std::time::SystemTime::now();
    }
    std::time::UNIX_EPOCH + Duration::from_nanos(unix * 100)
}
fn exit_code(handle: &OwnedHandle) -> Option<u32> {
    let mut code = 0;
    (exited(handle) && unsafe { GetExitCodeProcess(handle.as_raw_handle(), &mut code) } != 0)
        .then_some(code)
}
#[link(name = "kernel32")]
extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> RawHandle;
    fn Process32FirstW(snapshot: RawHandle, entry: *mut Entry) -> i32;
    fn Process32NextW(snapshot: RawHandle, entry: *mut Entry) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> RawHandle;
    fn QueryFullProcessImageNameW(
        handle: RawHandle,
        flags: u32,
        path: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn TerminateProcess(process: RawHandle, code: u32) -> i32;
    fn GetExitCodeProcess(handle: RawHandle, code: *mut u32) -> i32;
    fn WaitForSingleObject(handle: RawHandle, ms: u32) -> u32;
    fn GetProcessTimes(
        handle: RawHandle,
        created: *mut u64,
        exited: *mut u64,
        kernel: *mut u64,
        user: *mut u64,
    ) -> i32;
    fn OpenFileMappingA(access: u32, inherit: i32, name: *const std::ffi::c_char) -> RawHandle;
    fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
}
#[link(name = "user32")]
extern "system" {
    fn EnumWindows(callback: unsafe extern "system" fn(isize, isize) -> i32, data: isize) -> i32;
    fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
    fn IsIconic(hwnd: isize) -> i32;
    fn SetForegroundWindow(hwnd: isize) -> i32;
    fn ShowWindowAsync(hwnd: isize, command: i32) -> i32;
    fn IsWindowVisible(hwnd: isize) -> i32;
    fn GetClassNameW(hwnd: isize, text: *mut u16, size: i32) -> i32;
    fn GetWindowTextW(hwnd: isize, text: *mut u16, size: i32) -> i32;
}

/// ModLoader keeps a raw menu pointer in a mapping shared by the whole Windows session.
/// If another GTA already owns it, a new game reads a foreign pointer and crashes at startup.
fn mapping_taken(name: &std::ffi::CStr) -> bool {
    let raw = unsafe { OpenFileMappingA(4, 0, name.as_ptr()) }; // FILE_MAP_READ
    if raw.is_null() {
        // ERROR_ACCESS_DENIED: it belongs to an elevated process.
        return io::Error::last_os_error().raw_os_error() == Some(5);
    }
    drop(unsafe { OwnedHandle::from_raw_handle(raw) });
    true
}
pub fn other_game() -> Result<bool> {
    Ok(mapping_taken(c"GTA_PLUGIN_SDK") || locate(None, None)?.is_some())
}

fn find_game(parent: Option<u32>, path: &Path) -> Result<Option<(u32, OwnedHandle)>> {
    locate(parent, Some(path))
}

fn locate(parent: Option<u32>, path: Option<&Path>) -> Result<Option<(u32, OwnedHandle)>> {
    unsafe {
        let raw = CreateToolhelp32Snapshot(2, 0); // TH32CS_SNAPPROCESS
        if raw as isize == -1 {
            return Err(io::Error::last_os_error().into());
        }
        let snap = OwnedHandle::from_raw_handle(raw);
        let mut entry: Entry = std::mem::zeroed();
        entry.size = std::mem::size_of::<Entry>() as u32;
        let mut more = Process32FirstW(snap.as_raw_handle(), &mut entry);
        while more != 0 {
            if parent.is_none_or(|p| entry.parent == p)
                && entry.name[10] == 0
                && String::from_utf16_lossy(&entry.name[..10]).eq_ignore_ascii_case("gta_sa.exe")
            {
                // SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION
                let raw = OpenProcess(0x101000, 0, entry.pid);
                if raw.is_null() {
                    if path.is_none()
                        && io::Error::last_os_error().kind() == io::ErrorKind::PermissionDenied
                    {
                        bail!("Не удалось проверить другую GTA SA. Закройте её и повторите запуск");
                    }
                    if parent.is_some() {
                        return Err(io::Error::last_os_error())
                            .context("Не удалось проверить gta_sa.exe");
                    }
                    more = Process32NextW(snap.as_raw_handle(), &mut entry);
                    continue;
                }
                let handle = OwnedHandle::from_raw_handle(raw);
                let Some(path) = path else {
                    if !exited(&handle) {
                        return Ok(Some((entry.pid, handle)));
                    }
                    more = Process32NextW(snap.as_raw_handle(), &mut entry);
                    continue;
                };
                let mut buf = vec![0u16; 32768];
                let mut len = buf.len() as u32;
                if QueryFullProcessImageNameW(raw, 0, buf.as_mut_ptr(), &mut len) == 0 {
                    return Err(io::Error::last_os_error())
                        .context("Не удалось проверить путь gta_sa.exe");
                }
                let actual = PathBuf::from(OsString::from_wide(&buf[..len as usize]));
                if actual.canonicalize().is_ok_and(|actual| actual == path) && !exited(&handle) {
                    return Ok(Some((entry.pid, handle)));
                }
            }
            more = Process32NextW(snap.as_raw_handle(), &mut entry);
        }
        Ok(None)
    }
}

// A crashed SA:MP client can remain alive indefinitely with an error dialog.
unsafe extern "system" fn game_window(hwnd: isize, data: isize) -> i32 {
    let (target, error, window) = &mut *(data as *mut (u32, String, Option<isize>));
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == *target && IsWindowVisible(hwnd) != 0 {
        let mut buf = [0; 256];
        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        let title = String::from_utf16_lossy(&buf[..len as usize]);
        let lower = title.to_lowercase();
        if ["exception", "runtime library", "crash", "ошибка", "error"]
            .iter()
            .any(|s| lower.contains(s))
        {
            *error = format!("Ошибка GTA SA · {title}. Проверьте окно игры");
            return 0;
        }
        // GTA also uses a standard Windows message box titled simply
        // "Grand Theft Auto SA" when DirectX initialization fails.
        let len = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        let class = String::from_utf16_lossy(&buf[..len as usize]);
        if class == "#32770" {
            *error = format!("Проверьте диалог игры · {title}");
            return 0;
        }
        if [class.to_lowercase(), lower].iter().any(|name| {
            ["grand theft auto", "gta:sa", "gta sa", "gta: san andreas"]
                .iter()
                .any(|s| name.contains(s))
        }) {
            *window = Some(hwnd);
        }
    }
    1
}

fn exited(handle: &OwnedHandle) -> bool {
    unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) == 0 }
}

fn check_game(pid: u32, handle: &OwnedHandle) -> Result<Option<isize>> {
    let mut state: (u32, String, Option<isize>) = (pid, String::new(), None);
    unsafe {
        let raw = handle.as_raw_handle();
        match WaitForSingleObject(raw, 0) {
            258 => {} // WAIT_TIMEOUT: still running
            0 => {
                let mut code = 0;
                if GetExitCodeProcess(raw, &mut code) == 0 {
                    return Err(io::Error::last_os_error().into());
                }
                bail!("gta_sa.exe завершился · код {code} (0x{code:08X})");
            }
            _ => return Err(io::Error::last_os_error().into()),
        }
        EnumWindows(game_window, &mut state as *mut _ as isize);
    }
    ensure!(state.1.is_empty(), "{}", state.1);
    Ok(state.2)
}

pub struct Game {
    pid: u32,
    handle: OwnedHandle,
}
impl Game {
    pub fn running(folder: &Path) -> Result<Option<Self>> {
        if folder.as_os_str().is_empty() {
            return Ok(None);
        }
        let path = folder.join("gta_sa.exe").canonicalize()?;
        Ok(find_game(None, &path)?.map(|(pid, handle)| Self { pid, handle }))
    }
    pub fn exited(&self) -> bool {
        exited(&self.handle)
    }
    pub fn exit(&self, memory: Option<u64>) -> crate::crashes::Exit {
        crate::crashes::Exit {
            previous: Vec::new(),
            pid: self.pid,
            window: Some(true),
            code: exit_code(&self.handle),
            started: started(&self.handle),
            memory,
        }
    }
    pub fn visible(&self) -> Result<bool> {
        Ok(check_game(self.pid, &self.handle)?.is_some())
    }

    pub fn stop(&self, stopped: &AtomicBool) -> Result<()> {
        // Keep the original handle until termination so the PID cannot be reused.
        unsafe {
            if self.exited() {
                return Ok(());
            }
            let raw = OpenProcess(1, 0, self.pid); // PROCESS_TERMINATE
            if raw.is_null() {
                return Err(io::Error::last_os_error().into());
            }
            let target = OwnedHandle::from_raw_handle(raw);
            stopped.store(true, Ordering::Release);
            if !self.exited() && TerminateProcess(target.as_raw_handle(), 0) == 0 {
                stopped.store(false, Ordering::Release);
                return Err(io::Error::last_os_error().into());
            }
            ensure!(
                WaitForSingleObject(self.handle.as_raw_handle(), 5000) == 0,
                "GTA SA ещё не завершилась"
            );
        }
        Ok(())
    }
}

#[test]
fn detects_mapping_of_another_game() -> Result<()> {
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileMappingA(
            file: isize,
            security: isize,
            protect: u32,
            high: u32,
            low: u32,
            name: *const std::ffi::c_char,
        ) -> RawHandle;
    }
    let name = std::ffi::CString::new(format!("sfrp mapping {}", std::process::id()))?;
    assert!(!mapping_taken(&name));
    let raw = unsafe { CreateFileMappingA(-1, 0, 4, 0, 1024, name.as_ptr()) };
    assert!(!raw.is_null());
    let owner = unsafe { OwnedHandle::from_raw_handle(raw) };
    assert!(mapping_taken(&name));
    drop(owner);
    assert!(!mapping_taken(&name));
    Ok(())
}

#[test]
fn monitors_only_the_selected_child_and_reports_exit() -> Result<()> {
    use std::process::Stdio;
    // Run the test binary as a stand-in that exits on EOF from the parent.
    if std::env::var_os("SFRP_TEST_CHILD").is_some() {
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        std::process::exit(17);
    }
    let dir = std::env::temp_dir().join(format!("sfrp process {}", std::process::id()));
    fs::create_dir(&dir)?;
    let exe = dir.join("gta_sa.exe");
    fs::copy(std::env::current_exe()?, &exe)?;
    let mut child = Command::new(&exe)
        .arg("monitors_only_the_selected_child_and_reports_exit")
        .env("SFRP_TEST_CHILD", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let path = exe.canonicalize()?;
    let parent = std::process::id();
    assert!(find_game(Some(child.id()), &path)?.is_none());
    assert!(find_game(Some(parent), &dir)?.is_none());
    let (pid, handle) = find_game(Some(parent), &path)?.context("missing child")?;
    assert_eq!(pid, child.id());
    assert!(check_game(pid, &handle)?.is_none());
    assert_eq!(child.wait()?.code(), Some(17));
    assert!(check_game(pid, &handle)
        .unwrap_err()
        .to_string()
        .contains("0x00000011"));
    let exit = Game { pid, handle }.exit(free_memory());
    assert_eq!(exit.code, Some(17));
    let age = exit.started.elapsed().unwrap_or_default();
    assert!(age < Duration::from_secs(60) && exit.memory > Some(1 << 20));
    drop(child);
    let mut second = Command::new(&exe)
        .arg("monitors_only_the_selected_child_and_reports_exit")
        .env("SFRP_TEST_CHILD", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let running = Game::running(&dir)?.context("missing live process")?;
    assert_eq!(running.pid, second.id());
    assert!(!running.visible()? && running.exit(None).code.is_none());
    running.stop(&AtomicBool::new(false))?;
    second.wait()?;
    assert!(running.exited() && Game::running(&dir)?.is_none());
    drop(running);
    drop(second);
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
#[ignore = "creates a delayed Win32 window and waits through the startup grace period"]
fn slow_game_window() -> Result<()> {
    use std::process::Stdio;
    let test = "launch::slow_game_window";
    let current = std::env::current_exe()?;
    if std::env::var_os("SFRP_TEST_CLI").is_some() {
        if current.file_name().unwrap() == "gta_sa.exe" {
            #[link(name = "user32")]
            extern "system" {
                fn CreateWindowExW(
                    ex: u32,
                    class: *const u16,
                    title: *const u16,
                    style: u32,
                    x: i32,
                    y: i32,
                    w: i32,
                    h: i32,
                    parent: isize,
                    menu: isize,
                    instance: isize,
                    param: isize,
                ) -> isize;
                fn UpdateWindow(handle: isize) -> i32;
            }
            thread::sleep(Duration::from_secs(6));
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let title: Vec<u16> = "GTA: San Andreas (SFRP test)\0".encode_utf16().collect();
            unsafe {
                let hwnd = CreateWindowExW(
                    0,
                    class.as_ptr(),
                    title.as_ptr(),
                    0x10C00000,
                    0,
                    0,
                    280,
                    80,
                    0,
                    0,
                    0,
                    0,
                );
                assert_ne!(hwnd, 0);
                UpdateWindow(hwnd);
            }
            thread::sleep(Duration::from_secs(12));
        } else {
            Command::new(std::env::current_dir()?.join("gta_sa.exe"))
                .arg("--ignored")
                .arg("--exact")
                .arg(test)
                .stdout(Stdio::null())
                .spawn()?;
        }
        return Ok(());
    }
    let dir = std::env::temp_dir().join(format!("sfrp window {}", std::process::id()));
    fs::create_dir(&dir)?;
    let exe = dir.join("gta_sa.exe");
    fs::copy(&current, &exe)?;
    let mut cmd = Command::new(&current);
    cmd.current_dir(&dir)
        .args(["--ignored", "--exact", test])
        .env("SFRP_TEST_CLI", "1")
        .stdout(Stdio::null());
    let start = Instant::now();
    Profile::default().wait_for_game(
        &dir,
        &|_, _| {},
        &exe.canonicalize()?,
        &mut cmd,
        "test",
        &AtomicBool::new(false),
    )?;
    println!("Window confirmed after {:?}", start.elapsed());
    assert!(start.elapsed() >= Duration::from_millis(6500));
    let game = Game::running(&dir)?.context("game missing")?;
    assert!(game.visible()?);
    game.stop(&AtomicBool::new(false))?;
    drop(game);
    fs::remove_dir_all(dir)?;
    Ok(())
}
