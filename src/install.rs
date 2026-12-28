use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

// Pinned archive expands to 2,089,144,276 bytes. Leave room for cluster rounding.
pub const REQUIRED: u64 = 3_435_973_837;

#[cfg(windows)]
pub(crate) fn free_space(dir: &Path) -> Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            dir: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let name: Vec<_> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut bytes = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            name.as_ptr(),
            &mut bytes,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    ensure!(ok != 0, "Не удалось проверить свободное место");
    Ok(bytes)
}

#[cfg(target_os = "linux")]
pub(crate) fn free_space(dir: &Path) -> Result<u64> {
    let output = std::process::Command::new("df")
        .env("LC_ALL", "C")
        .args(["--output=avail", "-B1", "--"])
        .arg(dir)
        .output()?;
    ensure!(
        output.status.success(),
        "Не удалось проверить свободное место"
    );
    Ok(std::str::from_utf8(&output.stdout)?
        .lines()
        .last()
        .context("Нет данных о диске")?
        .trim()
        .parse()?)
}

#[cfg(windows)]
fn system_dir(path: &Path) -> bool {
    let name = path.to_string_lossy().to_lowercase();
    let plain = Path::new(name.strip_prefix(r"\\?\").unwrap_or(&name));
    [
        "SystemRoot",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
    ]
    .iter()
    .filter_map(std::env::var_os)
    .any(|p| plain.starts_with(p.to_string_lossy().to_lowercase()))
        || plain.components().nth(2).is_some_and(|c| {
            matches!(
                c.as_os_str().to_str(),
                Some(
                    "windows"
                        | "program files"
                        | "program files (x86)"
                        | "programdata"
                        | "system volume information"
                        | "$recycle.bin"
                )
            )
        })
}

#[cfg(target_os = "linux")]
fn system_dir(path: &Path) -> bool {
    // Removable drives and the home directory of immutable distributions.
    if ["/run/media", "/var/home"]
        .iter()
        .any(|p| path.starts_with(p))
    {
        return false;
    }
    [
        "/bin", "/boot", "/dev", "/etc", "/lib", "/lib64", "/proc", "/root", "/run", "/sbin",
        "/sys", "/usr", "/var",
    ]
    .iter()
    .any(|p| path.starts_with(p))
}

pub fn space(dest: &Path) -> Result<u64> {
    ensure!(
        dest.is_absolute() && dest.file_name().is_some(),
        "Введите полный путь к новой папке"
    );
    ensure!(
        !dest.components().any(|c| c == Component::ParentDir),
        "Укажите путь без «..»"
    );
    let name = dest.to_string_lossy();
    #[cfg(windows)]
    ensure!(
        matches!(dest.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_))),
        "Выберите локальный диск"
    );
    // The 32-bit game and its plugins still use MAX_PATH. The longest game file is 73 characters.
    ensure!(
        name.encode_utf16().count() <= 180,
        "Слишком длинный путь для GTA SA (до 180 символов)"
    );
    for part in dest.components() {
        if let Component::Normal(part) = part {
            let part = part.to_string_lossy();
            let base = part
                .split('.')
                .next()
                .unwrap_or("")
                .trim_end()
                .to_uppercase();
            ensure!(
                !part.ends_with([' ', '.'])
                    && !part.contains(['<', '>', ':', '"', '|', '?', '*', '\\'])
                    && !part.chars().any(char::is_control)
                    && !matches!(
                        base.as_str(),
                        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                    )
                    && !(base.chars().count() == 4
                        && (base.starts_with("COM") || base.starts_with("LPT"))
                        && base.ends_with([
                            '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '¹', '²', '³'
                        ])),
                "Недопустимое имя папки"
            );
        }
    }
    ensure!(!system_dir(dest), "Выберите папку вне системных каталогов");
    ensure!(
        matches!(dest.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound),
        "Путь уже занят. Укажите новую папку, например GTA_CORP_2"
    );
    let parent = dest
        .ancestors()
        .skip(1)
        .find(|p| p.exists())
        .context("Диск недоступен")?;
    ensure!(parent.is_dir(), "Родительский путь не является папкой");
    let canonical = parent.canonicalize()?;
    ensure!(
        !system_dir(&canonical),
        "Выберите папку вне системных каталогов"
    );
    ensure!(
        !parent.metadata()?.permissions().readonly() || cfg!(windows),
        "Папка только для чтения"
    );
    free_space(&canonical)
}

pub fn prepare(dest: &Path, saved: u64) -> Result<()> {
    let needed = REQUIRED.saturating_sub(saved);
    ensure!(space(dest)? >= needed, "Недостаточно свободного места");
    let parent = dest.parent().context("Нет родительской папки")?;
    fs::create_dir_all(parent).context("Не удалось создать папку")?;
    ensure!(space(dest)? >= needed, "Недостаточно свободного места");
    let probe = parent.join(format!(".sfrp-write-{}", std::process::id()));
    drop(fs::File::create_new(&probe).context("Нет доступа для записи")?);
    fs::remove_file(probe)?;
    Ok(())
}

pub struct Destination {
    pub path: String,
    pub space: Result<u64>,
    pub error: String,
}

impl Destination {
    pub fn new(path: PathBuf) -> Self {
        Self {
            space: space(&path),
            path: path.to_string_lossy().into_owned(),
            error: String::new(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Job {
    pub dest: PathBuf,
    token: u128,
    identity: (u64, u64),
}

#[cfg(windows)]
pub(super) fn identity(file: &fs::File) -> Result<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(handle: *mut std::ffi::c_void, info: *mut [u32; 13]) -> i32;
    }
    // BY_HANDLE_FILE_INFORMATION contains 13 DWORDs, including volume and file index.
    let mut info = [0; 13];
    ensure!(
        unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } != 0
            && info[10] == 1,
        "Не удалось проверить файл загрузки"
    );
    Ok((info[7] as u64, ((info[11] as u64) << 32) | info[12] as u64))
}

#[cfg(target_os = "linux")]
pub(super) fn identity(file: &fs::File) -> Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = file.metadata()?;
    ensure!(m.nlink() == 1, "Обнаружена дополнительная ссылка на файл");
    Ok((m.dev(), m.ino()))
}

pub fn asset() -> crate::download::Asset {
    let mut a: crate::download::Asset =
        serde_json::from_str(include_str!("../assets/game.json")).unwrap();
    a.url = crate::hosts::download(a.url.rsplit('/').next().unwrap());
    a
}

fn record(home: &Path, dest: &Path) -> PathBuf {
    let mut key = Sha256::new();
    key.update(asset().sha256);
    key.update(dest.as_os_str().as_encoded_bytes());
    home.join(format!("transfer-{:x}.json", key.finalize()))
}

impl Job {
    pub fn part(&self) -> PathBuf {
        self.dest
            .with_file_name(format!(".sfrp-{:x}.part", self.token))
    }
    pub fn open(&self) -> Result<fs::File> {
        let part = self.part();
        ensure!(part.symlink_metadata()?.is_file(), "Файл загрузки заменён");
        let file = fs::OpenOptions::new().read(true).write(true).open(part)?;
        ensure!(identity(&file)? == self.identity, "Файл загрузки заменён");
        Ok(file)
    }
    pub fn saved(&self) -> u64 {
        self.open()
            .and_then(|f| Ok(f.metadata()?.len()))
            .unwrap_or(0)
            .min(asset().size)
    }
    pub fn load(home: &Path, dest: &Path) -> Option<Self> {
        let job: Self = serde_json::from_slice(&fs::read(record(home, dest)).ok()?).ok()?;
        if job.dest != dest || !dest.is_absolute() || dest.file_name().is_none() {
            return None;
        }
        job.open().ok()?;
        Some(job)
    }
    pub fn pending(home: &Path) -> Option<Self> {
        let dest = fs::read_to_string(home.join("paused.txt")).ok()?;
        Self::load(home, Path::new(&dest))
    }
    pub fn begin(home: &Path, dest: PathBuf) -> Result<Self> {
        let old = Self::load(home, &dest);
        prepare(&dest, old.as_ref().map_or(0, Self::saved))?;
        let job = if let Some(job) = old {
            job
        } else {
            let mut job = Self {
                dest,
                token: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_nanos(),
                identity: (0, 0),
            };
            let file = fs::File::create_new(job.part())?;
            job.identity = identity(&file)?;
            if let Err(e) = fs::write(record(home, &job.dest), serde_json::to_vec(&job)?) {
                if job.open().is_ok() {
                    let _ = fs::remove_file(job.part());
                }
                return Err(e).context("Не удалось сохранить сведения о загрузке");
            }
            job
        };
        fs::write(
            home.join("paused.txt"),
            job.dest.to_string_lossy().as_bytes(),
        )?;
        Ok(job)
    }
    pub fn finish(&self, home: &Path, delete: bool) -> Result<()> {
        if delete {
            let _owned = self.open()?;
            fs::remove_file(self.part())?;
            fs::remove_file(record(home, &self.dest))?;
        }
        fs::remove_file(home.join("paused.txt"))?;
        Ok(())
    }
}

#[derive(Default, Clone)]
pub struct Control {
    pub stop: Arc<AtomicBool>,
    pub extracting: Arc<AtomicBool>,
}

impl Control {
    pub fn check(&self) -> Result<()> {
        ensure!(
            !self.stop.load(Ordering::Acquire),
            "Загрузка приостановлена"
        );
        Ok(())
    }
    pub fn pause(&self) {
        self.stop.store(true, Ordering::Release);
    }
}

pub struct Transfer {
    pub job: Job,
    pub control: Control,
    pub cancel: bool,
}
impl Transfer {
    pub fn new(job: Job) -> Self {
        Self {
            job,
            control: Control::default(),
            cancel: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_partial_ownership() -> Result<()> {
        let home = std::env::temp_dir().join(format!("sfrp-path-{}", std::process::id()));
        fs::create_dir(&home)?;
        let dest = home.join("Игры с пробелами").join("Сборка");
        assert!(space(&dest)? > 0);
        assert!(!dest.parent().unwrap().exists());
        for bad in [
            PathBuf::from("relative"),
            home.clone(),
            home.join("..").join("game"),
            home.join("x".repeat(196)),
            home.join("nul.txt"),
            home.join("bad:game"),
        ] {
            assert!(space(&bad).is_err(), "{bad:?}");
        }
        #[cfg(windows)]
        assert!(space(Path::new(r"C:\WiNdOwS\newgame")).is_err());
        #[cfg(target_os = "linux")]
        {
            assert!(space(Path::new("/usr/newgame")).is_err());
            assert!(!system_dir(Path::new("/run/media/user/disk/game")));
            assert!(!system_dir(Path::new("/var/home/user/game")));
            assert!(system_dir(Path::new("/var/lib/game")));
        }
        let unrelated = home.join("unrelated.part");
        fs::write(&unrelated, b"keep")?;
        let job = Job::begin(&home, dest.clone())?;
        fs::write(job.part(), b"abc")?;
        assert_eq!(Job::pending(&home).unwrap().saved(), 3);
        job.finish(&home, false)?;
        assert!(Job::pending(&home).is_none());
        let again = Job::begin(&home, dest)?;
        assert_eq!(again.part(), job.part());
        let moved = home.join("moved");
        fs::rename(job.part(), &moved)?;
        fs::write(job.part(), b"mine")?;
        assert!(again.finish(&home, true).is_err());
        assert_eq!(fs::read(job.part())?, b"mine");
        fs::remove_file(job.part())?;
        fs::rename(moved, job.part())?;
        again.finish(&home, true)?;
        assert!(!job.part().exists());
        assert_eq!(fs::read(unrelated)?, b"keep");
        fs::remove_dir_all(home)?;
        Ok(())
    }
}
