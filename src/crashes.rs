//! Reports about abnormal game exits, kept next to the profile and shown in the settings.
use crate::{bonus, game::Profile};
use anyhow::{ensure, Context, Result};
use std::{
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

mod diagnosis;
#[cfg(any(windows, test))]
pub mod settings;
#[cfg(windows)]
mod system;
use diagnosis::{diagnose, Facts};
pub use diagnosis::{Diagnosis, Fix};

const DIR: &str = "crashes";
const KEEP: usize = 20;
/// Leaving earlier than this without a request from the launcher is suspicious.
const SHORT: Duration = Duration::from_secs(40);

pub struct Report {
    pub path: PathBuf,
    pub detail: String,
    pub reason: String,
    pub disable: Option<String>,
    pub folder: String,
}

/// How the game ended.
#[derive(Debug)]
pub struct Exit {
    #[cfg(windows)]
    pub pid: u32,
    #[cfg(windows)]
    pub previous: Vec<LogEnd>,
    pub window: Option<bool>,
    /// Unknown under Wine.
    pub code: Option<u32>,
    pub started: SystemTime,
    /// Least memory left while playing, bytes.
    pub memory: Option<u64>,
}

fn duration(time: Duration) -> String {
    let s = time.as_secs();
    match (s / 3600, s / 60 % 60) {
        (0, 0) => format!("{s} с"),
        (0, m) => format!("{m} мин {} с", s % 60),
        (h, m) => format!("{h} ч {m} мин"),
    }
}

fn abnormal(code: Option<u32>, played: Duration, dump: bool) -> bool {
    code.is_some_and(|c| c & 0x80000000 != 0) || dump || played < SHORT
}

const LOGS: [&str; 4] = [
    "modloader/modloader.log",
    "modloader.log",
    "moonloader/moonloader.log",
    "SAMPFUNCS/SAMPFUNCS.log",
];

// Some loaders append across launches. Match a short suffix at its original
// position so a truncated/replaced log is still read from the beginning.
#[cfg(windows)]
#[derive(Debug)]
pub struct LogEnd {
    path: PathBuf,
    offset: u64,
    sample: Vec<u8>,
}

#[cfg(windows)]
pub fn before_launch(root: &Path) -> Vec<LogEnd> {
    use std::io::{Read, Seek, SeekFrom};
    LOGS.iter()
        .filter_map(|name| {
            let path = root.join(name);
            let mut file = fs::File::open(&path).ok()?;
            let offset = file.metadata().ok()?.len();
            file.seek(SeekFrom::Start(offset.saturating_sub(256)))
                .ok()?;
            let mut sample = Vec::new();
            file.take(256).read_to_end(&mut sample).ok()?;
            Some(LogEnd {
                path,
                offset,
                sample,
            })
        })
        .collect()
}

fn text(path: &Path, _exit: &Exit) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(2 << 20);
    #[cfg(windows)]
    let start = if let Some(old) = _exit
        .previous
        .iter()
        .find(|old| old.path == path && old.offset < len && old.offset > start)
    {
        let mut sample = vec![0; old.sample.len()];
        file.seek(SeekFrom::Start(old.offset.saturating_sub(256)))
            .ok()?;
        file.read_exact(&mut sample).ok()?;
        if sample == old.sample {
            old.offset
        } else {
            start
        }
    } else {
        start
    };
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = vec![];
    file.take(2 << 20).read_to_end(&mut bytes).ok()?;
    Some(match std::str::from_utf8(&bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1251.decode(&bytes).0.into_owned(),
    })
}

fn compact(text: &str) -> String {
    let mut errors = std::collections::VecDeque::new();
    let mut tail = std::collections::VecDeque::new();
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let lower = line.to_lowercase();
        let error = [
            "error",
            "exception",
            "failed",
            "assert",
            "crash address",
            "ошиб",
            "fatal",
            "not found",
            "gta3.img",
            "loading default",
        ]
        .iter()
        .any(|word| lower.contains(word));
        if !error
            && ["installing", "hook", "unloading"]
                .iter()
                .any(|w| lower.contains(w))
        {
            continue;
        }
        let list = if error { &mut errors } else { &mut tail };
        if list.back() != Some(&line) {
            list.push_back(line);
        }
        if list.len() > if error { 20 } else { 6 } {
            list.pop_front();
        }
    }
    errors
        .into_iter()
        .chain(tail)
        .map(|l| l.chars().take(400).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn mask(mut text: String, password: &str, profile: &str) -> String {
    if !profile.is_empty() {
        for path in [profile.to_owned(), profile.replace('\\', "/")] {
            let lower = text.to_ascii_lowercase();
            for (start, part) in lower
                .match_indices(&path.to_ascii_lowercase())
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                text.replace_range(start..start + part.len(), "~");
            }
        }
    }
    if !password.trim().is_empty() {
        text = text.replace(password.trim(), "***");
    }
    text
}

pub fn folder_label(root: &Path) -> String {
    mask(root.display().to_string(), "", &user_home())
}

fn user_home() -> String {
    std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default()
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

fn files(profile: &Profile, state: Option<&bonus::State>, facts: &mut Facts, out: &mut String) {
    let root = &profile.folder;
    let stock: std::collections::BTreeMap<&str, &str> =
        serde_json::from_str(include_str!("../assets/game-files.json")).unwrap();
    for (&name, &digest) in &stock {
        let path = root.join(name);
        let required = matches!(name, "gta_sa.exe" | "samp.dll");
        if !profile.standard && !required {
            continue;
        }
        let layer = state.and_then(|s| s.expected(name));
        if matches!(layer, Some(None))
            || name.to_ascii_lowercase().ends_with(".asi")
                && !path.exists()
                && root.join(format!("{name}.disabled")).is_file()
        {
            continue;
        }
        if layer.is_none()
            && ["window", "chat", "dialogs"]
                .iter()
                .any(|id| bonus::pack(id).is_ok_and(|m| m.paths().any(|n| n == name)))
        {
            continue;
        }
        let issue = match fs::metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => "нет",
            Ok(m) if profile.standard && m.len() < 64 << 20 => {
                let Some(bytes) = fs::read(&path).ok() else {
                    continue;
                };
                let expected = layer.and_then(|v| v.as_deref()).unwrap_or(digest);
                let actual = bonus::hash(&bytes);
                if actual == expected
                    || (name == "gta_sa.exe"
                        && actual
                            == "f01a00ce950fa40ca1ed59df0e789848c6edcf6405456274965885d0929343ac")
                    || (name == "moonloader/sfrp.lua"
                        && crate::game::script_version(&bytes).is_some())
                {
                    continue;
                }
                "изменён"
            }
            _ => continue,
        };
        let _ = writeln!(out, "{name}: {issue}");
        facts.damaged.push(name.into());
    }
    if let Ok(entries) = fs::read_dir(root) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.to_ascii_lowercase().ends_with(".asi")
                && !stock.keys().any(|n| n.eq_ignore_ascii_case(&name))
                && state.and_then(|s| s.owner(&name)).is_none()
            {
                let _ = writeln!(out, "Доп. ASI: {name}");
            }
        }
    }
}

pub struct Saved {
    pub diagnosis: Diagnosis,
    #[cfg(windows)]
    pub path: Option<PathBuf>,
}

#[cfg(windows)]
pub fn record_success(path: &Path, tried: &str, password: &str) -> Result<()> {
    let text = read(path)?;
    let (header, body) = text.split_once("\n\n").context("Нет заголовка")?;
    let header = header
        .lines()
        .filter(|line| !line.starts_with("Проверено: "))
        .collect::<Vec<_>>()
        .join("\n");
    let message = mask(
        format!("Проверено: {tried} — игра запустилась"),
        password,
        &user_home(),
    );
    bonus::atomic(path, format!("{header}\n{message}\n\n{body}").as_bytes())
}

pub fn save(
    home: &Path,
    profile: &Profile,
    exit: &Exit,
    tried: &str,
    trial: Option<&bonus::State>,
) -> Result<Option<Saved>> {
    let root = &profile.folder;
    let played = exit.started.elapsed().unwrap_or_default();
    let dump = dump(root, exit.started);
    if !abnormal(exit.code, played, dump.is_some()) && exit.window != Some(false) {
        return Ok(None);
    }
    let now = chrono::Local::now();
    let mut facts = Facts {
        code: exit.code,
        window: exit.window,
        low: exit.memory.is_some_and(|m| m < 1536 << 20),
        ..Default::default()
    };
    let mut system = String::new();
    let mut game = format!(
        "Сборка: {}\nЛаунчер {} · {}\n",
        root.display(),
        env!("CARGO_PKG_VERSION"),
        duration(played)
    );
    if let Some(code) = exit.code {
        writeln!(game, "Код 0x{code:08X}")?;
    }
    if let Some(window) = exit.window {
        writeln!(game, "Окно: {}", if window { "да" } else { "нет" })?;
    }
    if let Ok(bytes) = crate::install::free_space(root) {
        writeln!(system, "Диск: свободно {} МБ", bytes >> 20)?;
    }
    if let Some(bytes) = exit.memory {
        writeln!(
            system,
            "Минимум доступно с подкачкой: {} МБ{}",
            bytes >> 20,
            if facts.low { " (мало)" } else { "" }
        )?;
    }
    let probe = root.join(format!(
        ".sfrp-write-{}-{}",
        std::process::id(),
        now.timestamp_micros()
    ));
    match fs::File::create_new(&probe) {
        Ok(file) => {
            drop(file);
            let _ = fs::remove_file(probe);
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            facts.unwritable = true;
            writeln!(game, "Папка защищена от записи")?;
        }
        _ => {}
    }
    let scanned = if trial.is_none() {
        bonus::State::scan(root).ok()
    } else {
        None
    };
    let state = trial.or(scanned.as_ref());
    if let Some(state) = state {
        let mut active = vec![];
        for m in bonus::catalog().iter().filter(|m| state.enabled(&m.id)) {
            active.push(m.title.as_str());
            for name in m.paths().filter(|n| state.owner(n) == Some(&m.id)) {
                facts
                    .owners
                    .push((name.clone(), m.id.clone(), m.title.clone()));
            }
        }
        writeln!(
            game,
            "Бонусы: {}",
            if active.is_empty() {
                "нет".into()
            } else {
                active.join(", ")
            }
        )?;
    }
    files(profile, state, &mut facts, &mut game);
    let mut logs = String::new();
    for path in dump.into_iter().chain(LOGS.map(|p| root.join(p))) {
        if !fresh(&path, exit.started) {
            continue;
        }
        let Some(raw) = text(&path, exit) else {
            continue;
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let body = compact(&raw);
        if !body.is_empty() {
            writeln!(logs, "\n=== {name} ===\n{body}")?;
        }
        if name.eq_ignore_ascii_case("modloader.log") {
            if facts.modlog.is_empty() {
                facts.modlog = raw;
            }
        } else if path.parent() == Some(root.join("logs").as_path()) {
            facts.dump = raw;
        }
    }
    #[cfg(windows)]
    {
        if let Ok(other) = crate::launch::other_game() {
            facts.other = other;
            writeln!(game, "Другая GTA: {}", if other { "да" } else { "нет" })?;
        }
        let missing = |name: &str| !root.join(name).is_file() && !bonus::system32(name);
        facts.missing_vc = missing("msvcp140.dll") || missing("vcruntime140.dll");
        facts.missing_dx = missing("d3dx9_43.dll");
        if facts.missing_vc {
            writeln!(game, "Нет VC++ x86")?;
        }
        if facts.missing_dx {
            writeln!(game, "Нет d3dx9_43.dll")?;
        }
        if !cfg!(test) {
            if let Some(path) = settings::path() {
                match fs::metadata(path) {
                    Ok(meta) => {
                        write!(game, "gta_sa.set: {} Б", meta.len())?;
                        if let Ok(t) = meta.modified() {
                            write!(
                                game,
                                " · {}",
                                chrono::DateTime::<chrono::Local>::from(t)
                                    .format("%d.%m.%Y %H:%M:%S")
                            )?;
                        }
                        game.push('\n');
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        game.push_str("gta_sa.set: нет\n")
                    }
                    _ => {}
                }
            }
            system::collect(exit, &mut system, &mut facts.fault);
            if !facts.fault.is_empty() {
                writeln!(game, "Application Error: {}", facts.fault)?;
            }
        }
    }
    let d = diagnose(&facts);
    let mut out = format!(
        "{}\n{}\n{}\n",
        d.problem,
        now.format("%d.%m.%Y %H:%M:%S"),
        d.advice
    );
    if let Some(Fix::Disable(id)) = &d.fix {
        writeln!(out, "Отключить: {id}")?;
    }
    if !tried.is_empty() {
        writeln!(out, "Проверено: {tried}")?;
    }
    write!(out, "\n{system}\n{game}{logs}")?;
    let out = mask(out, &profile.password, &user_home());
    // A read-only profile must not suppress diagnosis or safe retries.
    let dir = home.join(DIR);
    let path = dir.join(format!("{}.txt", now.format("%Y-%m-%d_%H-%M-%S-%f")));
    let written = fs::create_dir_all(&dir).is_ok() && bonus::atomic(&path, out.as_bytes()).is_ok();
    if written {
        for old in list(home).into_iter().skip(KEEP) {
            let _ = fs::remove_file(old.path);
        }
    }
    Ok(Some(Saved {
        diagnosis: d,
        #[cfg(windows)]
        path: written.then_some(path),
    }))
}

/// Newest first.
pub fn list(home: &Path) -> Vec<Report> {
    let Ok(dir) = fs::read_dir(home.join(DIR)) else {
        return vec![];
    };
    let mut paths: Vec<_> = dir
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "txt")
                && p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| {
                    ["%Y-%m-%d_%H-%M-%S-%f", "%Y-%m-%d_%H-%M-%S"]
                        .iter()
                        .any(|format| chrono::NaiveDateTime::parse_from_str(s, format).is_ok())
                })
        })
        .collect();
    paths.sort();
    paths
        .into_iter()
        .rev()
        .filter_map(|path| {
            use std::io::Read;
            let mut header = Vec::new();
            fs::File::open(&path)
                .ok()?
                .take(8192)
                .read_to_end(&mut header)
                .ok()?;
            let text = String::from_utf8_lossy(&header);
            let mut lines = text.lines();
            Some(Report {
                reason: lines.next()?.to_owned(),
                detail: format!("{} · {}", lines.next()?, lines.next().unwrap_or_default()),
                disable: text
                    .lines()
                    .nth(3)
                    .and_then(|s| s.strip_prefix("Отключить: "))
                    .map(str::to_owned),
                folder: text
                    .lines()
                    .find_map(|s| s.strip_prefix("Сборка: "))
                    .unwrap_or_default()
                    .into(),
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
    assert!(!abnormal(Some(0), long, false));
    assert!(!abnormal(Some(1), long, false));
    assert!(!abnormal(None, long, false));
    assert!(abnormal(None, long, true));
    assert!(abnormal(Some(0), Duration::from_secs(20), false));
    assert!(abnormal(Some(0xC0000005), long, false));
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
        #[cfg(windows)]
        pid: 0,
        #[cfg(windows)]
        previous: vec![],
        window: None,
        code: Some(0xC000_0005),
        started,
        memory: Some(1 << 30),
    };
    assert!(save(&home, &profile, &exit, "", None)?.is_some());
    let reports = list(&home);
    let text = read(&reports[0].path)?;
    assert!(reports.len() == 1 && text.starts_with(&reports[0].reason));
    assert!(text.contains("crash address") && text.contains("pass *** пр"));
    assert!(text.contains("(мало)") && !text.contains("old.log"));
    #[cfg(windows)]
    {
        record_success(&reports[0].path, "без gta_sa.set", "s3cret")?;
        assert!(read(&reports[0].path)?.contains("игра запустилась"));
        let log = profile.folder.join("modloader.log");
        fs::write(&log, "Unhandled exception at 0x1 in Old.asi (+0x2)\n")?;
        exit.previous = before_launch(&profile.folder);
        use std::io::Write as _;
        fs::OpenOptions::new()
            .append(true)
            .open(&log)?
            .write_all(b"new run")?;
        assert_eq!(self::text(&log, &exit).unwrap(), "new run");
        fs::write(&log, "truncated")?;
        assert_eq!(self::text(&log, &exit).unwrap(), "truncated");
    }
    // Another long game that ended normally leaves nothing.
    fs::remove_file(profile.folder.join("logs/CrashInfo_1.log"))?;
    exit.code = Some(0);
    assert!(save(&home, &profile, &exit, "", None)?.is_none());
    fs::remove_dir_all(home)?;
    Ok(())
}

#[test]
fn privacy_and_noise() {
    assert_eq!(
        mask(
            r"C:\Users\Alice\game c:/users/alice test".into(),
            "test",
            r"C:\Users\Alice"
        ),
        r"~\game ~ ***"
    );
    let log = "error: broken\nInstalling A\nHook A\nUnloading B\n1\n2\n3\n4\n5\n6\n7\n";
    assert_eq!(compact(log), "error: broken\n2\n3\n4\n5\n6\n7");
}
