use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::Path,
    process::Command,
    thread,
    time::Duration,
};

pub fn home() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("SFRP"))
}

pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    extern "system" {
        fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    }
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    if unsafe { MoveFileExW(wide(from).as_ptr(), wide(to).as_ptr(), 8) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

pub fn busy(e: &io::Error) -> bool {
    e.raw_os_error() == Some(32)
}

pub fn instance(home: &Path, applying: bool) -> io::Result<File> {
    // Shared with Setup. Give the outgoing process time to save its profile.
    let mut retries = if applying { 150 } else { 0 };
    loop {
        let lock = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .share_mode(0)
            .open(home.join("launcher.lock"));
        match lock {
            Err(e) if e.raw_os_error() == Some(32) && retries > 0 => {
                retries -= 1;
                thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

const ICON: &[u8] = include_bytes!("../assets/sfrp.ico");
const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn refresh(home: &Path, exe: &Path) {
    if exe != home.join("sfrp.exe") || !home.join("Uninstall.exe").is_file() {
        return;
    }
    let home = home.to_owned();
    let _ = thread::Builder::new().spawn(move || {
        let hash = format!("{:x}", Sha256::digest(ICON));
        let name = format!("sfrp-{}.ico", &hash[..8]);
        let icon = home.join(&name);
        let stamp = home.join("launcher-shell.txt");
        let id = format!("{VERSION} {name}");
        let intact = fs::read(&icon).is_ok_and(|b| b == ICON);
        if intact && fs::read_to_string(&stamp).is_ok_and(|s| s == id) {
            return;
        }
        if !intact && fs::write(&icon, ICON).is_err() {
            return;
        }
        if fs::write(
            home.join("OFL.txt"),
            include_bytes!("../assets/Manrope-OFL.txt"),
        )
        .is_err()
        {
            return;
        }
        let Some(windows) = std::env::var_os("SystemRoot") else {
            return;
        };
        let status = Command::new(
            Path::new(&windows).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        )
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("shortcuts.ps1"),
        ])
        .env("SFRP_EXE", home.join("sfrp.exe"))
        .env("SFRP_ICON", &icon)
        .env("SFRP_VERSION", VERSION)
        .status();
        if status.is_ok_and(|s| s.success()) {
            let _ = fs::write(stamp, id);
        }
    });
}
