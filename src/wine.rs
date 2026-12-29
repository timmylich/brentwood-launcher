//! Wine starts the Windows helper, which in turn creates GTA through wineserver.
//! Linux parent PIDs and the lifetime of the Proton wrapper do not identify GTA.
use crate::{
    download,
    game::{self, Profile},
};
use anyhow::{ensure, Context, Result};
use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

pub fn detect() -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .map(|p| p.join("wine"))
        .find(|p| {
            p.is_absolute()
                && p.metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

fn windows_path(path: &Path) -> Result<String> {
    let name = path.to_str().context("Путь должен быть в UTF-8")?;
    ensure!(
        path.is_absolute() && !name.contains('\\'),
        "Неверный путь для Wine"
    );
    Ok(format!("Z:{}", name.replace('/', "\\")))
}

impl Profile {
    fn command(&self, home: &Path) -> Result<Command> {
        let runner = if self.runner.trim().is_empty() {
            detect().context("Wine не найден. Укажите путь в разделе «Лаунчер»")?
        } else {
            PathBuf::from(self.runner.trim())
        };
        let prefix = if self.prefix.trim().is_empty() {
            home.join("wine")
        } else {
            PathBuf::from(self.prefix.trim())
        };
        ensure!(
            runner.is_absolute() && runner.is_file() && prefix.is_absolute(),
            "Укажите полный путь к Wine или Proton и префиксу"
        );
        fs::create_dir_all(&prefix)?;
        let mut command = Command::new(&runner);
        if runner.file_name().is_some_and(|s| s == "proton") {
            let steam = env::var_os("STEAM_COMPAT_CLIENT_INSTALL_PATH")
                .map(PathBuf::from)
                .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".steam/steam")))
                .context("Не найдена папка Steam")?;
            command
                .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", steam)
                .env("STEAM_COMPAT_DATA_PATH", &prefix)
                .env("WINEPREFIX", prefix.join("pfx"))
                .arg("run");
        } else {
            command.env("WINEPREFIX", prefix);
        }
        Ok(command)
    }

    pub fn launch(
        &self,
        home: &Path,
        progress: &download::Progress,
        control: &crate::install::Control,
    ) -> Result<(String, Game, Vec<crate::crashes::LogEnd>)> {
        let nick = self.player_name()?;
        let (host, port) = game::server_parts(&self.server)?;
        self.verify(progress).map_err(|e| {
            anyhow::anyhow!("{e:#}. Проверьте папку игры и восстановите исходные файлы")
        })?;
        let folder = self.folder.canonicalize()?;
        let mut command = self.command(home)?;
        let ip = crate::hosts::ip(host, port)?;
        if Self::needs_samp_cli(nick) {
            command
                .current_dir(&folder)
                .arg(download::samp_cli(home, progress, control)?)
                .args([
                    "--host",
                    &ip,
                    "--port",
                    port,
                    "--nickname",
                    nick,
                    "--game-path",
                ])
                .arg(windows_path(&folder.join("gta_sa.exe"))?);
            if !self.password.is_empty() {
                command.arg("--password").arg(&self.password);
            }
        } else {
            command
                .current_dir(home)
                .arg(download::omp(home, progress, control)?)
                .args([
                    "--no-omp",
                    "--host",
                    &ip,
                    "--port",
                    port,
                    "--name",
                    nick,
                    "--gamepath",
                ])
                .arg(windows_path(&folder)?);
            if !self.password.is_empty() {
                command.arg(format!("--password={}", self.password));
            }
        }
        ensure!(Game::running(&folder)?.is_none(), "GTA SA уже работает");
        progress("Запускаем GTA SA через Wine", 0.);
        let previous = crate::crashes::before_launch(&self.folder);
        control.check()?;
        let mut child = command.spawn().context("Ошибка запуска Wine / Proton")?;
        let start = Instant::now();
        let mut exited = None;
        loop {
            if control.stop.load(Ordering::Acquire) {
                // Wine does not prove parentage of a mapped GTA process.
                let _ = child.kill();
                thread::spawn(move || {
                    let _ = child.wait();
                });
                anyhow::bail!("Запуск отменён");
            }
            if let Some(game) = Game::running(&folder)? {
                thread::spawn(move || {
                    let _ = child.wait();
                });
                return Ok((String::new(), game, previous));
            }
            if exited.is_none() {
                if let Some(status) = child.try_wait()? {
                    ensure!(status.success(), "Клиент завершился с ошибкой · {status}");
                    exited = Some(Instant::now());
                }
            }
            if start.elapsed() > Duration::from_secs(120)
                || exited.is_some_and(|t| t.elapsed() > Duration::from_secs(10))
            {
                thread::spawn(move || {
                    let _ = child.wait();
                });
                anyhow::bail!("GTA SA не найдена. Проверьте Wine и поддержку 32-битных игр");
            }
            thread::sleep(Duration::from_millis(250));
        }
    }
}

pub struct Game {
    pid: u32,
    start: u64,
    path: PathBuf,
    started: std::time::SystemTime,
}

/// Memory that can still be allocated, including swap.
pub fn free_memory() -> Option<u64> {
    let info = fs::read_to_string("/proc/meminfo").ok()?;
    let field = |name: &str| -> Option<u64> {
        let line = info.lines().find_map(|l| l.strip_prefix(name))?;
        line.split_whitespace().next()?.parse().ok()
    };
    Some((field("MemAvailable:")? + field("SwapFree:")?) * 1024)
}

fn start_time(pid: u32) -> Option<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(") ")?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

fn mapped(pid: u32, path: &Path) -> bool {
    let Ok(maps) = fs::read_to_string(format!("/proc/{pid}/maps")) else {
        return false;
    };
    maps.lines().any(|line| {
        line.find('/')
            .is_some_and(|i| Path::new(&line[i..]) == path)
    })
}

impl Game {
    pub fn running(folder: &Path) -> Result<Option<Self>> {
        if folder.as_os_str().is_empty() {
            return Ok(None);
        }
        let path = folder.join("gta_sa.exe").canonicalize()?;
        for item in fs::read_dir("/proc")?.flatten() {
            let Ok(pid) = item.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            let Ok(comm) = fs::read_to_string(item.path().join("comm")) else {
                continue;
            };
            let name = comm.trim().to_ascii_lowercase();
            if name != "gta_sa.exe" && !name.starts_with("wine") {
                continue;
            }
            if let Some(start) = start_time(pid) {
                if mapped(pid, &path) {
                    // The folder of a process appears together with the process.
                    let started = item
                        .metadata()
                        .and_then(|m| m.modified())
                        .unwrap_or_else(|_| std::time::SystemTime::now());
                    return Ok(Some(Self {
                        pid,
                        start,
                        path,
                        started,
                    }));
                }
            }
        }
        Ok(None)
    }
    pub fn exited(&self) -> bool {
        start_time(self.pid) != Some(self.start) || !mapped(self.pid, &self.path)
    }
    pub fn exit(&self, memory: Option<u64>) -> crate::crashes::Exit {
        crate::crashes::Exit {
            previous: Vec::new(),
            code: None,
            window: None,
            started: self.started,
            memory,
        }
    }
    pub fn visible(&self) -> Result<bool> {
        Ok(!self.exited())
    }
    pub fn stop(&self, stopped: &AtomicBool) -> Result<()> {
        if self.exited() {
            return Ok(());
        }
        // Never terminate a wineserver, a prefix or an entire process group.
        extern "C" {
            fn kill(pid: i32, signal: i32) -> i32;
        }
        const SIGTERM: i32 = 15;
        let pid = i32::try_from(self.pid)?;
        ensure!(pid > 0, "Неверный идентификатор процесса");
        let sent = unsafe { kill(pid, SIGTERM) } == 0;
        ensure!(sent || self.exited(), "Не удалось завершить GTA SA");
        for _ in 0..50 {
            if self.exited() {
                stopped.store(true, Ordering::Release);
                return Ok(());
            }
            thread::sleep(Duration::from_millis(100));
        }
        anyhow::bail!("GTA SA ещё не завершилась")
    }
}

#[test]
fn wine_paths_and_process_identity() -> Result<()> {
    assert_eq!(
        windows_path(Path::new("/home/Игры/GTA SA"))?,
        r"Z:\home\Игры\GTA SA"
    );
    assert!(windows_path(Path::new("relative")).is_err());
    let pid = std::process::id();
    assert!(start_time(pid).is_some());
    assert!(mapped(pid, &env::current_exe()?));
    assert!(!mapped(pid, Path::new("/tmp/other/gta_sa.exe")));
    Ok(())
}

#[test]
fn monitor_and_stop_only_the_selected_executable() -> Result<()> {
    let dir = env::temp_dir().join(format!("sfrp wine {}", std::process::id()));
    fs::create_dir(&dir)?;
    let path = dir.join("gta_sa.exe");
    fs::copy("/bin/sleep", &path)?;
    // A parallel test may fork while the copy is still open for writing (ETXTBSY).
    let mut child = loop {
        match Command::new(&path).arg("10").spawn() {
            Err(e) if e.raw_os_error() == Some(26) => thread::sleep(Duration::from_millis(20)),
            child => break child?,
        }
    };
    // spawn() can return before the kernel maps the new executable.
    let deadline = Instant::now() + Duration::from_secs(5);
    let game = loop {
        if let Some(game) = Game::running(&dir)? {
            break game;
        }
        ensure!(Instant::now() < deadline, "missing test child");
        thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(game.pid, child.id());
    let stopped = AtomicBool::new(false);
    game.stop(&stopped)?;
    child.wait()?;
    assert!(stopped.load(Ordering::Acquire) && game.exited());
    fs::remove_dir_all(dir)?;
    Ok(())
}
