use anyhow::{ensure, Result};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[cfg(windows)]
pub fn path() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    #[link(name = "shell32")]
    extern "system" {
        fn SHGetFolderPathW(
            hwnd: isize,
            folder: i32,
            token: isize,
            flags: u32,
            buf: *mut u16,
        ) -> i32;
    }
    let mut buf = [0; 260];
    // CSIDL_PERSONAL follows redirected Documents, including OneDrive. Never create it.
    if unsafe { SHGetFolderPathW(0, 5, 0, 0, buf.as_mut_ptr()) } != 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0)?;
    let dir = PathBuf::from(std::ffi::OsString::from_wide(&buf[..end]));
    dir.is_absolute()
        .then(|| dir.join("GTA San Andreas User Files/gta_sa.set"))
}

fn move_new(from: &Path, to: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        extern "system" {
            fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
        }
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        if unsafe { MoveFileExW(wide(from).as_ptr(), wide(to).as_ptr(), 8) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    #[cfg(not(windows))]
    {
        ensure!(!to.try_exists()?);
        fs::rename(from, to)?;
    }
    Ok(())
}

fn pending(file: &Path) -> PathBuf {
    file.with_extension("set.sfrp-pending")
}

fn archive(from: &Path, file: &Path, kind: &str) -> Result<PathBuf> {
    let dest = file.with_extension(format!(
        "set.{kind}-{}",
        chrono::Utc::now().format("%Y%m%d-%H%M%S-%f")
    ));
    move_new(from, &dest)?;
    Ok(dest)
}

pub fn begin(file: &Path) -> Result<bool> {
    if !file.try_exists()? {
        return Ok(false);
    }
    ensure!(
        fs::symlink_metadata(file)?.is_file(),
        "Проверьте gta_sa.set"
    );
    move_new(file, &pending(file))?;
    Ok(true)
}

pub fn recover(file: &Path) -> Result<()> {
    let saved = pending(file);
    if !saved.try_exists()? {
        return Ok(());
    }
    ensure!(
        fs::symlink_metadata(&saved)?.is_file(),
        "Проверьте копию gta_sa.set"
    );
    if file.try_exists()? {
        ensure!(
            fs::symlink_metadata(file)?.is_file(),
            "Проверьте gta_sa.set"
        );
        archive(file, file, "trial")?;
    }
    move_new(&saved, file)
}

pub fn keep(file: &Path) -> Result<PathBuf> {
    archive(&pending(file), file, "bak")
}

#[test]
fn retry_and_interrupted_recovery_preserve_both_files() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("sfrp-set-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let file = dir.join("gta_sa.set");
    assert!(!begin(&file)?);
    fs::write(&file, b"original")?;
    assert!(begin(&file)? && !file.exists());
    recover(&file)?;
    assert_eq!(fs::read(&file)?, b"original");
    assert!(begin(&file)?);
    fs::write(&file, b"generated")?;
    assert!(begin(&file).is_err());
    recover(&file)?;
    recover(&file)?;
    assert_eq!(fs::read(&file)?, b"original");
    assert!(fs::read_dir(&dir)?
        .flatten()
        .any(|e| fs::read(e.path()).unwrap() == b"generated"));
    assert!(begin(&file)?);
    let copy = keep(&file)?;
    recover(&file)?;
    assert!(!file.exists());
    assert_eq!(fs::read(copy)?, b"original");
    fs::remove_dir_all(dir)?;
    Ok(())
}
