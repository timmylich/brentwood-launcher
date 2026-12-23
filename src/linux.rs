use std::{
    fs::{File, OpenOptions, TryLockError},
    io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

pub fn home() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?;
    Some(config.join("sfrp"))
}

pub fn busy(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::WouldBlock
}

// Plain rename would replace an empty folder created during extraction.
pub fn install_dir(stage: &Path, dest: &Path) -> io::Result<()> {
    use std::ffi::{c_char, CString};
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn renameat2(from: i32, old: *const c_char, to: i32, new: *const c_char, flags: u32)
            -> i32;
    }
    const AT_FDCWD: i32 = -100;
    const RENAME_NOREPLACE: u32 = 1;
    let old = CString::new(stage.as_os_str().as_bytes())?;
    let new = CString::new(dest.as_os_str().as_bytes())?;
    if unsafe {
        renameat2(
            AT_FDCWD,
            old.as_ptr(),
            AT_FDCWD,
            new.as_ptr(),
            RENAME_NOREPLACE,
        )
    } != 0
    {
        let error = io::Error::last_os_error();
        // EINVAL: ntfs-3g and some other filesystems have no RENAME_NOREPLACE.
        if error.raw_os_error() != Some(22) || dest.symlink_metadata().is_ok() {
            return Err(error);
        }
        std::fs::rename(stage, dest)?;
    }
    Ok(())
}

pub fn instance(home: &Path, applying: bool) -> io::Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(home.join("launcher.lock"))?;
    let mut retries = if applying { 150 } else { 0 };
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if retries > 0 => {
                retries -= 1;
                thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e.into()),
        }
    }
}
