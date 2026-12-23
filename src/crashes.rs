//! Reports about abnormal game exits, kept next to the profile and shown in the settings.
use crate::{bonus, game::Profile};
use anyhow::{ensure, Context, Result};
use std::{
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

const DIR: &str = "crashes";
const KEEP: usize = 20;
/// Leaving earlier than this without a request from the launcher is suspicious.
const SHORT: Duration = Duration::from_secs(40);

pub struct Report {
    pub path: PathBuf,
    pub time: String,
    pub reason: String,
}

/// How the game ended.
pub struct Exit {
    /// Unknown under Wine.
    pub code: Option<u32>,
    pub started: SystemTime,
    /// Least memory left while playing, bytes.
    pub memory: Option<u64>,
}

fn meaning(code: u32) -> &'static str {
    match code {
        0xC000_0005 => "ошибка доступа к памяти",
        0xC000_0017 | 0xC000_012D => "не хватило памяти",
        0xC000_00FD => "переполнение стека",
        0xC000_0374 => "повреждение памяти",
        0xC000_0409 => "аварийная остановка",
        0xC000_0135 | 0xC000_0139 | 0xC000_0142 => "не найдена или не запустилась библиотека",
        0xCFFF_FFFF => "игра перестала отвечать",
        0xE06D_7363 => "необработанная ошибка в игре или моде",
        0x8000_0003 => "точка останова",
        _ => "неизвестная ошибка",
    }
}

fn duration(time: Duration) -> String {
    let s = time.as_secs();
    match (s / 3600, s / 60 % 60) {
        (0, 0) => format!("{s} с"),
        (0, m) => format!("{m} мин {} с", s % 60),
        (h, m) => format!("{h} ч {m} мин"),
    }
}

/// `None` when the game was closed normally.
fn reason(code: Option<u32>, played: Duration, dump: bool) -> Option<String> {
    match code {
        Some(c) if c & 0x8000_0000 != 0 => Some(format!("Код 0x{c:08X}: {}", meaning(c))),
        _ if dump => Some("Сбой игры, есть отчёт CrashInfo".into()),
        Some(c) if c != 0 && played < SHORT => Some(format!("Закрылась при запуске, код {c}")),
        _ if played < SHORT => Some(format!("Закрылась через {}", duration(played))),
        _ => None,
    }
}

fn text(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let bytes = &bytes[bytes.len().saturating_sub(256 * 1024)..];
    Some(match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1251.decode(bytes).0.into_owned(),
    })
}

fn tail(text: &str, lines: usize) -> String {
    let all: Vec<_> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

fn fresh(path: &Path, started: SystemTime) -> bool {
    path.metadata()
        .and_then(|m| m.modified())
        .is_ok_and(|time| time >= started)
}

fn dump(root: &Path, started: SystemTime) -> Option<PathBuf> {
    fs::read_dir(root.join("logs"))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "log") && fresh(p, started))
        .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
}

/// Save a report if the game did not close normally. Returns the reason.
pub fn save(home: &Path, profile: &Profile, exit: &Exit) -> Result<Option<String>> {
    let root = &profile.folder;
    let played = exit.started.elapsed().unwrap_or_default();
    let dump = dump(root, exit.started);
    let Some(reason) = reason(exit.code, played, dump.is_some()) else {
        return Ok(None);
    };
    let now = chrono::Local::now();
    let mut out = format!(
        "{reason}\n{}\n\nСборка: {}\nЛаунчер: {}\nИгра работала: {}\n",
        now.format("%d.%m.%Y %H:%M:%S"),
        root.display(),
        env!("CARGO_PKG_VERSION"),
        duration(played),
    );
    if let Some(memory) = exit.memory {
        let gb = memory as f64 / 1073741824.;
        write!(out, "Меньше всего свободной памяти: {gb:.1} ГБ")?;
        out.push_str(if gb < 1.5 { " (мало)\n" } else { "\n" });
    }
    if let Ok(state) = bonus::State::scan(root) {
        let active: Vec<_> = bonus::catalog()
            .iter()
            .filter(|m| state.enabled(&m.id))
            .map(|m| m.title.as_str())
            .collect();
        writeln!(out, "Включённые бонусы: {}", active.join(", "))?;
    }
    let logs = [
        ("moonloader/moonloader.log", 80),
        ("SAMPFUNCS/SAMPFUNCS.log", 40),
        ("modloader/modloader.log", 30),
    ]
    .map(|(name, lines)| (root.join(name), lines));
    let launch = (home.join("launch.log"), 15);
    for (path, lines) in dump
        .into_iter()
        .map(|p| (p, 400))
        .chain(logs)
        .chain([launch])
    {
        if !fresh(&path, exit.started) {
            continue;
        }
        if let Some(text) = text(&path) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            write!(out, "\n=== {name} ===\n{}\n", tail(&text, lines))?;
        }
    }
    // The report is meant to be sent to other people.
    let password = profile.password.trim();
    if !password.is_empty() {
        out = out.replace(password, "***");
    }
    let dir = home.join(DIR);
    fs::create_dir_all(&dir)?;
    let name = format!("{}.txt", now.format("%Y-%m-%d_%H-%M-%S"));
    bonus::atomic(&dir.join(name), out.as_bytes())?;
    for old in list(home).into_iter().skip(KEEP) {
        let _ = fs::remove_file(old.path);
    }
    Ok(Some(reason))
}

/// Newest first.
pub fn list(home: &Path) -> Vec<Report> {
    let Ok(dir) = fs::read_dir(home.join(DIR)) else {
        return vec![];
    };
    let mut paths: Vec<_> = dir
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "txt"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .rev()
        .filter_map(|path| {
            let text = fs::read_to_string(&path).ok()?;
            let mut lines = text.lines();
            Some(Report {
                reason: lines.next()?.to_owned(),
                time: lines.next()?.to_owned(),
                path,
            })
        })
        .collect()
}

pub fn read(path: &Path) -> Result<String> {
    let text = fs::read_to_string(path).context("Отчёт не найден")?;
    ensure!(text.len() < 1 << 20, "Слишком большой отчёт");
    Ok(text)
}

#[test]
fn only_abnormal_exits_are_reported() {
    let long = Duration::from_secs(3600);
    assert_eq!(reason(Some(0), long, false), None);
    assert_eq!(reason(Some(1), long, false), None);
    assert_eq!(reason(None, long, false), None);
    assert!(reason(None, long, true).is_some());
    assert!(reason(Some(0), Duration::from_secs(20), false).is_some());
    assert!(reason(Some(0xC000_0005), long, false)
        .unwrap()
        .contains("0xC0000005"));
    assert_eq!(duration(Duration::from_secs(3725)), "1 ч 2 мин");
}

#[test]
fn report_collects_fresh_logs_and_hides_the_password() -> Result<()> {
    let home = std::env::temp_dir().join(format!("sfrp-crash-{}", std::process::id()));
    let root = home.join("game");
    fs::create_dir_all(root.join("moonloader"))?;
    fs::create_dir(root.join("logs"))?;
    let started = SystemTime::now() - Duration::from_secs(600);
    fs::write(
        root.join("logs/CrashInfo_1.log"),
        b"The crash address is: 0x1",
    )?;
    fs::write(
        root.join("moonloader/moonloader.log"),
        b"pass s3cret \xef\xf0",
    )?;
    let old = fs::File::create(root.join("logs/old.log"))?;
    old.set_modified(started - Duration::from_secs(60))?;
    let profile = Profile {
        folder: root,
        password: "s3cret".into(),
        ..Default::default()
    };
    let mut exit = Exit {
        code: Some(0xC000_0005),
        started,
        memory: Some(1 << 30),
    };
    assert!(save(&home, &profile, &exit)?.is_some());
    let reports = list(&home);
    let text = read(&reports[0].path)?;
    assert!(reports.len() == 1 && text.starts_with(&reports[0].reason));
    assert!(text.contains("crash address") && text.contains("pass *** пр"));
    assert!(text.contains("(мало)") && !text.contains("old.log"));
    // Another long game that ended normally leaves nothing.
    fs::remove_file(profile.folder.join("logs/CrashInfo_1.log"))?;
    exit.code = Some(0);
    assert!(save(&home, &profile, &exit)?.is_none());
    fs::remove_dir_all(home)?;
    Ok(())
}
