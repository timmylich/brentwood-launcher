use super::Exit;
use std::{
    fmt::Write,
    io::Read,
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime},
};

fn details(exit: &Exit) -> Option<String> {
    let exe = std::path::PathBuf::from(std::env::var_os("SystemRoot")?)
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let ticks = |t: SystemTime| {
        (t.duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
            / 100
            + 116444736000000000)
            .to_string()
    };
    let mut child = Command::new(exe)
        .creation_flags(0x08000000)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("system.ps1"),
        ])
        .env("SFRP_PID", exit.pid.to_string())
        .env("SFRP_START", ticks(exit.started))
        .env("SFRP_END", ticks(SystemTime::now()))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.take(32768).read_to_string(&mut text);
        text
    });
    let start = Instant::now();
    while child.try_wait().ok()?.is_none() {
        if start.elapsed() > Duration::from_secs(4) {
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        thread::sleep(Duration::from_millis(40));
    }
    reader.join().ok()
}

pub(super) fn collect(exit: &Exit, out: &mut String, fault: &mut String) {
    #[link(name = "user32")]
    extern "system" {
        fn GetSystemMetrics(index: i32) -> i32;
        fn EnumDisplayDevicesW(
            device: *const u16,
            index: u32,
            info: *mut DisplayDevice,
            flags: u32,
        ) -> i32;
        fn EnumDisplaySettingsW(device: *const u16, mode: u32, info: *mut DisplayMode) -> i32;
    }
    #[repr(C)]
    struct DisplayDevice {
        size: u32,
        name: [u16; 32],
        description: [u16; 128],
        flags: u32,
        id: [u16; 128],
        key: [u16; 128],
    }
    #[repr(C)]
    struct DisplayMode {
        name: [u16; 32],
        spec: u16,
        driver: u16,
        size: u16,
        extra: u16,
        fields: u32,
        settings: [u32; 24],
        width: u32,
        height: u32,
        flags: u32,
        hz: u32,
        rest: [u32; 8],
    }
    let _ = writeln!(
        out,
        "Удалённый сеанс: {}",
        if unsafe { GetSystemMetrics(0x1000) } != 0 {
            "да"
        } else {
            "нет"
        }
    );
    if let Some([total, free]) = crate::launch::physical_memory() {
        let _ = writeln!(out, "ОЗУ: {} МБ, свободно {} МБ", total >> 20, free >> 20);
    }
    for i in 0..64 {
        let mut device: DisplayDevice = unsafe { std::mem::zeroed() };
        device.size = std::mem::size_of::<DisplayDevice>() as u32;
        if unsafe { EnumDisplayDevicesW(std::ptr::null(), i, &mut device, 0) } == 0 {
            break;
        }
        if device.flags & 1 == 0 {
            continue;
        }
        let mut mode: DisplayMode = unsafe { std::mem::zeroed() };
        mode.size = std::mem::size_of::<DisplayMode>() as u16;
        if unsafe { EnumDisplaySettingsW(device.name.as_ptr(), u32::MAX, &mut mode) } != 0 {
            let _ = writeln!(
                out,
                "Экран {}: {}×{} {} Гц",
                i + 1,
                mode.width,
                mode.height,
                mode.hz
            );
        }
    }
    if let Some(info) = details(exit) {
        for line in info.lines() {
            if let Some(s) = line.strip_prefix("FAULT ") {
                *fault = s.into();
            } else {
                let _ = writeln!(out, "{line}");
            }
        }
    }
}
