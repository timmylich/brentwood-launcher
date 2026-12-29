use crate::game::script_version;
use crate::hosts;
use crate::install::{Control, Job};
use anyhow::{bail, ensure, Context, Result};
use ed25519_dalek::{Signature, VerifyingKey};
use reqwest::{
    blocking::Client,
    header::{CONTENT_RANGE, RANGE},
    StatusCode,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{Seek, SeekFrom};
#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

pub fn client() -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(3600))
        .build()?)
}
#[derive(Deserialize)]
pub struct Asset {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}
pub type Progress<'a> = dyn Fn(&str, f32) + 'a;

fn valid(path: &Path, a: &Asset) -> Result<bool> {
    if !path.exists() || path.metadata()?.len() != a.size {
        return Ok(false);
    }
    Ok(fingerprint(path)? == a.sha256)
}
pub(crate) fn fetch_with(
    http: fn() -> Result<Client>,
    a: &Asset,
    path: &Path,
    progress: &Progress,
    control: &Control,
) -> Result<()> {
    control.check()?;
    progress("Проверяем файлы", 0.);
    if valid(path, a)? {
        return Ok(());
    }
    let part = path.with_extension("part");
    let mut pos = part.metadata().map_or(0, |m| m.len());
    if pos == a.size && valid(&part, a)? {
        fs::rename(part, path)?;
        return Ok(());
    }
    if pos >= a.size {
        pos = 0;
    }
    transfer(&http()?, a, &part, pos, progress, control)?;
    fs::rename(part, path)?;
    Ok(())
}

fn transfer(
    client: &Client,
    a: &Asset,
    part: &Path,
    pos: u64,
    progress: &Progress,
    control: &Control,
) -> Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(part)?;
    crate::install::identity(&file)?;
    receive(client, a, &mut file, pos, progress, control)
}

fn response(
    client: &Client,
    a: &Asset,
    mut pos: u64,
) -> Result<(reqwest::blocking::Response, u64)> {
    let mut request = client.get(&a.url);
    if pos > 0 {
        request = request.header(RANGE, format!("bytes={pos}-"))
    }
    let reply = request.send()?;
    if pos > 0 && reply.status() == StatusCode::RANGE_NOT_SATISFIABLE {
        return response(client, a, 0);
    }
    hosts::binary(&reply)?;
    let response = reply;
    match response.status() {
        StatusCode::OK => pos = 0,
        StatusCode::PARTIAL_CONTENT => ensure!(
            response
                .headers()
                .get(CONTENT_RANGE)
                .and_then(|s| s.to_str().ok())
                == Some(&format!("bytes {pos}-{}/{}", a.size - 1, a.size)),
            "Некорректный диапазон"
        ),
        _ => bail!("HTTP {}", response.status()),
    }
    ensure!(
        response
            .content_length()
            .is_none_or(|len| len == a.size - pos),
        "Неверный размер ответа"
    );
    Ok((response, pos))
}

fn receive(
    client: &Client,
    a: &Asset,
    file: &mut File,
    pos: u64,
    progress: &Progress,
    control: &Control,
) -> Result<()> {
    if let Some(url) = hosts::legacy(&a.url) {
        // Bound time to first bytes, never impose a two-second limit on the whole ZIP.
        if stream(client, a, file, pos, progress, control, true).is_ok() {
            return Ok(());
        }
        control.check()?;
        let mirror = Asset {
            url,
            size: a.size,
            sha256: a.sha256.clone(),
        };
        return stream(
            client,
            &mirror,
            file,
            file.metadata()?.len().min(a.size),
            progress,
            control,
            false,
        );
    }
    stream(client, a, file, pos, progress, control, false)
}

fn stream(
    client: &Client,
    a: &Asset,
    file: &mut File,
    mut pos: u64,
    progress: &Progress,
    control: &Control,
    quick: bool,
) -> Result<()> {
    use std::{sync::mpsc, time::Instant};
    control.check()?;
    let resumed = if pos == a.size {
        true
    } else {
        // Only the reader can block in HTTP. The worker owns the file and can
        // release it promptly even if the server stalls before sending headers.
        let (tx, rx) = mpsc::sync_channel(2);
        let http = client.clone();
        let remote = Asset {
            url: a.url.clone(),
            size: a.size,
            sha256: a.sha256.clone(),
        };
        std::thread::spawn(move || {
            let read = || -> Result<()> {
                let (mut body, offset) = response(&http, &remote, pos)?;
                let mut buf = vec![0; 256 * 1024];
                loop {
                    let n = body.read(&mut buf)?;
                    if tx.send(Ok((offset, buf[..n].to_vec()))).is_err() || n == 0 {
                        return Ok(());
                    }
                }
            };
            if let Err(e) = read() {
                let _ = tx.send(Err(e));
            }
        });
        let mut started = None;
        let mut last = Instant::now();
        let mut offset = 0;
        loop {
            control.check()?;
            let (start, bytes) = match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(item) => item?,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    ensure!(
                        !quick || last.elapsed() < hosts::QUICK,
                        "Сервер не отвечает"
                    );
                    continue;
                }
                Err(_) => bail!("Соединение прервано"),
            };
            if started.is_none() {
                if start == 0 {
                    ensure!(
                        !bytes.trim_ascii_start().starts_with(b"<"),
                        "Вместо файла получена веб-страница"
                    );
                }
                pos = start;
                offset = start;
                file.set_len(pos)?;
                file.seek(SeekFrom::Start(pos))?;
            }
            let clock = started.get_or_insert_with(Instant::now);
            if bytes.is_empty() {
                break;
            }
            pos += bytes.len() as u64;
            ensure!(pos <= a.size, "Неверный размер файла");
            file.write_all(&bytes)?;
            if last.elapsed() >= Duration::from_millis(200) || pos == a.size {
                let speed = (pos - offset) as f64 / clock.elapsed().as_secs_f64().max(0.001);
                let eta = ((a.size - pos) as f64 / speed).ceil() as u64;
                progress(
                    &format!(
                        "{} / {} МБ   ·   {:.1} МБ/с   ·   Осталось {}:{:02}",
                        pos / 1048576,
                        a.size / 1048576,
                        speed / 1048576.,
                        eta / 60,
                        eta % 60
                    ),
                    pos as f32 / a.size as f32,
                );
                last = Instant::now();
            }
        }
        offset > 0
    };
    ensure!(pos == a.size, "Соединение прервано. Повторите загрузку");
    progress("Проверяем SHA-256", 1.);
    file.rewind()?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 256 * 1024];
    loop {
        control.check()?;
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    if format!("{:x}", hash.finalize()) != a.sha256 {
        file.set_len(0)?;
        if resumed && !quick {
            return stream(client, a, file, 0, progress, control, false);
        }
        bail!("Ошибка SHA-256. Повторите загрузку");
    }
    Ok(())
}

pub fn game(job: &Job, progress: &Progress, control: &Control) -> Result<PathBuf> {
    let a = crate::install::asset();
    let mut file = job.open()?;
    let pos = file.metadata()?.len();
    ensure!(pos <= a.size, "Неверный размер файла");
    progress("Подключаемся к серверу", pos as f32 / a.size as f32);
    receive(&hosts::direct()?, &a, &mut file, pos, progress, control)?;
    control
        .extracting
        .store(true, std::sync::atomic::Ordering::Release);
    extract(file, job, &a.sha256, progress, control)
}

fn extract(
    file: File,
    job: &Job,
    sha256: &str,
    progress: &Progress,
    control: &Control,
) -> Result<PathBuf> {
    let dest = &job.dest;
    ensure!(!dest.try_exists()?, "Папка уже существует");
    let mut archive = zip::ZipArchive::new(file)?;
    let (stage, mut log) = job.start_stage()?;
    let mut record = |path: &Path, file: Option<&File>| -> Result<()> {
        let name = path
            .strip_prefix(&stage)?
            .to_string_lossy()
            .replace('\\', "/");
        let id = file.map(crate::install::identity).transpose()?;
        writeln!(log, "{}", serde_json::to_string(&(name, id))?)?;
        Ok(())
    };
    let mut dirs = std::collections::BTreeSet::new();
    let result = (|| -> Result<()> {
        let mut buf = vec![0; 256 * 1024];
        for i in 0..archive.len() {
            control.check()?;
            progress("Распаковываем сборку", i as f32 / archive.len() as f32);
            let mut item = archive.by_index(i)?;
            let out = stage.join(item.enclosed_name().context("Некорректный путь ZIP")?);
            let parent = if item.is_dir() {
                out.as_path()
            } else {
                out.parent().context("Некорректный путь ZIP")?
            };
            let mut dir = stage.clone();
            for component in parent.strip_prefix(&stage)?.components() {
                dir.push(component);
                if !dirs.contains(&dir) {
                    fs::create_dir(&dir)?;
                    record(&dir, None)?;
                    dirs.insert(dir.clone());
                }
            }
            if item.is_dir() {
                continue;
            }
            let mut file = File::create_new(&out)?;
            record(&out, Some(&file))?;
            loop {
                control.check()?;
                let n = item.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                file.write_all(&buf[..n])?;
            }
        }
        crate::game::Profile {
            folder: stage.clone(),
            standard: true,
            ..Default::default()
        }
        .verify(progress)?;
        let marker = stage.join(".sfrp-build");
        let mut file = File::create_new(&marker)?;
        record(&marker, Some(&file))?;
        file.write_all(sha256.as_bytes())?;
        drop(file);
        control.check()?;
        ensure!(!dest.try_exists()?, "Папка уже существует");
        #[cfg(windows)]
        fs::rename(&stage, dest)?;
        #[cfg(target_os = "linux")]
        crate::shell::move_new(&stage, dest)?;
        Ok(())
    })();
    drop(log);
    let _ = job.clean_stage();
    result?;
    Ok(dest.to_owned())
}

pub fn newer_build(folder: &Path) -> bool {
    // Unmarked installations predate the marker and used the original ZIP.
    let id = fs::read_to_string(folder.join(".sfrp-build")).unwrap_or_else(|_| {
        "892db85c244af361f55cc41a4b16afe5e238d35be953130f98abbbd0ac706192".into()
    });
    let pinned: Asset = serde_json::from_str(include_str!("../assets/game.json")).unwrap();
    // The same build in the Deflate archive of 1.1.0-1.1.2, nothing to download again.
    let repacked = "6de811870c91f9e475f8bc6f992605e334d82d6a2256a9144489e9ff34d87e6c";
    id.trim() != pinned.sha256 && id.trim() != repacked
}

fn small(url: &str, timeout: Duration) -> Result<Vec<u8>> {
    let response = hosts::direct()?.get(url).timeout(timeout).send()?;
    hosts::binary(&response)?;
    let mut data = Vec::new();
    response.take(5_000_001).read_to_end(&mut data)?;
    ensure!(data.len() <= 5_000_000, "Слишком большой файл");
    Ok(data)
}

fn script_from_github(current: &semver::Version) -> Result<Option<Vec<u8>>> {
    let version = small(
        &format!("{}version.txt", hosts::SCRIPT),
        Duration::from_secs(3),
    )?;
    let latest = semver::Version::parse(std::str::from_utf8(&version)?.trim())?;
    if latest <= *current {
        return Ok(None);
    }
    let script = small(
        &format!("{}sfrp.lua", hosts::SCRIPT),
        Duration::from_secs(12),
    )?;
    ensure!(
        script_version(&script).as_ref() == Some(&latest),
        "В sfrp.lua другая версия"
    );
    Ok(Some(script))
}

fn script_from_archive(current: &semver::Version) -> Result<Option<Vec<u8>>> {
    let archive = hosts::fallback(&hosts::download("master-script.zip"), small)?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive))?;
    let mut script = Vec::new();
    zip.by_name("sfrp.lua")?
        .take(5_000_000)
        .read_to_end(&mut script)?;
    let latest = script_version(&script).context("Нет версии в sfrp.lua")?;
    Ok((latest > *current).then_some(script))
}

/// Replaces an outdated master script. Offline the installed one keeps working.
pub fn refresh_script(root: &Path) -> Result<()> {
    let path = root.join("moonloader/sfrp.lua");
    // Never add the script to a build without it, or replace a foreign file.
    let Some(current) = fs::read(&path).ok().as_deref().and_then(script_version) else {
        return Ok(());
    };
    let script = script_from_github(&current).or_else(|_| script_from_archive(&current))?;
    if let Some(script) = script {
        crate::game::save(&path, &script)?;
    }
    Ok(())
}

pub fn omp(home: &Path, progress: &Progress, control: &Control) -> Result<PathBuf> {
    let exe = home.join("omp-launcher.exe");
    let launcher = Asset {
        url: hosts::OMP.into(),
        size: 8699120,
        sha256: "8a877b1062972bb28302f3354dbf4428779d593f56014e35928062becf430daa".into(),
    };
    fetch_with(client, &launcher, &exe, progress, control)?;
    Ok(exe)
}

// open.mp v1.7.0 rejects periods before creating the game. Keep its normal
// path for other names, and pin both the compatibility archive and its EXE.
pub fn samp_cli(home: &Path, progress: &Progress, control: &Control) -> Result<PathBuf> {
    let exe = home.join("samp_launcher.exe");
    let binary = Asset {
        url: String::new(),
        size: 14848,
        sha256: "75782b094db95e64573672b0f97a3636394d8575a102c1dd83855e89e6eb4b7f".into(),
    };
    if !valid(&exe, &binary)? {
        let archive = home.join("samp_launcher.zip");
        let cli = Asset {
            url: hosts::SAMP.into(),
            size: 7207,
            sha256: "ec101999e5063a761e488591abd15a11f31ac133c52f09dd140fd66e60f65ba4".into(),
        };
        fetch_with(client, &cli, &archive, progress, control)?;
        let mut zip = zip::ZipArchive::new(File::open(&archive)?)?;
        let mut item = zip.by_name("samp_launcher.exe")?;
        let tmp = exe.with_extension("tmp");
        std::io::copy(&mut item, &mut File::create(&tmp)?)?;
        ensure!(valid(&tmp, &binary)?, "Ошибка SHA-256 клиента SA:MP");
        fs::rename(tmp, &exe)?;
        drop(item);
        drop(zip);
        let _ = fs::remove_file(archive);
    }
    Ok(exe)
}

#[derive(Deserialize)]
struct Envelope {
    payload: String,
    signature: String,
}
#[derive(Deserialize)]
struct Release {
    version: semver::Version,
    size: u64,
    sha256: String,
    #[serde(default)]
    notes: Vec<String>,
}
fn verify(env: Envelope) -> Result<Release> {
    ensure!(
        env.signature.len() == 128 && env.signature.is_ascii(),
        "Некорректная подпись"
    );
    let mut bytes = [0; 64];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&env.signature[i * 2..i * 2 + 2], 16)?
    }
    VerifyingKey::from_bytes(include_bytes!("../assets/update.pub"))?
        .verify_strict(env.payload.as_bytes(), &Signature::from_bytes(&bytes))?;
    release_payload(&env.payload)
}

fn release_payload(payload: &str) -> Result<Release> {
    #[cfg(windows)]
    return Ok(serde_json::from_str(payload)?);
    #[cfg(target_os = "linux")]
    {
        // Bind the platform inside the signature too. Neither client accepts
        // the other platform's signed payload as a release for itself.
        #[derive(Deserialize)]
        struct LinuxPayload {
            linux_x86_64: Release,
        }
        Ok(serde_json::from_str::<LinuxPayload>(payload)?.linux_x86_64)
    }
}
impl Release {
    fn newer(&self, current: &semver::Version) -> bool {
        self.version.cmp_precedence(current).is_gt()
    }
    fn asset(&self) -> Asset {
        Asset {
            #[cfg(windows)]
            url: hosts::download(&format!("sfrp-{}.exe", self.version)),
            #[cfg(target_os = "linux")]
            url: hosts::download(&format!("sfrp-{}-linux-x86_64", self.version)),
            size: self.size,
            sha256: self.sha256.clone(),
        }
    }
}

fn update_client() -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(300))
        .build()?)
}

fn check_release() -> Result<Option<Release>> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let url = hosts::download(&format!("launcher.json?t={}", now.as_millis()));
    let client = update_client()?;
    hosts::fallback(&url, |endpoint, timeout| {
        let response = client
            .get(endpoint)
            .header(reqwest::header::CACHE_CONTROL, "no-cache")
            .timeout(timeout)
            .send()?;
        let result = parse_release(response)?;
        ensure!(endpoint != url || result.is_some(), "Нет манифеста");
        Ok(result)
    })
}

fn parse_release(response: reqwest::blocking::Response) -> Result<Option<Release>> {
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    ensure!(
        response.status() == StatusCode::OK,
        "Сервер обновлений · HTTP {}",
        response.status()
    );
    hosts::binary(&response)?;
    let mut bytes = Vec::new();
    response.take(8193).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 8192, "Слишком большой файл launcher.json");
    #[cfg(windows)]
    let envelope = serde_json::from_slice(&bytes)?;
    #[cfg(target_os = "linux")]
    let envelope = {
        #[derive(Deserialize)]
        struct Index {
            linux_x86_64: Option<Envelope>,
        }
        let Some(entry) = serde_json::from_slice::<Index>(&bytes)?.linux_x86_64 else {
            return Ok(None);
        };
        entry
    };
    let mut release = verify(envelope)?;
    ensure!(
        release.size > 0
            && release.sha256.len() == 64
            && release.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
        "Неверные параметры обновления"
    );
    release.sha256.make_ascii_lowercase();
    Ok(Some(release))
}

/// Version and its notes from the signed manifest.
pub fn available_update() -> Result<Option<(String, Vec<String>)>> {
    let current = semver::Version::parse(env!("CARGO_PKG_VERSION"))?;
    Ok(check_release()?
        .filter(|r| r.newer(&current))
        .map(|r| (r.version.to_string(), r.notes)))
}

pub fn update(current: &Path, progress: &Progress) -> Result<Option<String>> {
    progress("Поиск обновлений", 0.);
    let Some(r) = check_release()? else {
        return Ok(Some("Обновления пока не опубликованы".into()));
    };
    if !r.newer(&semver::Version::parse(env!("CARGO_PKG_VERSION"))?) {
        return Ok(Some("Установлена актуальная версия".into()));
    }
    install_release(current, &r, progress)?;
    Ok(None) // The verified child will take over after the UI exits.
}

fn fingerprint(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    std::io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn install_release(current: &Path, r: &Release, progress: &Progress) -> Result<()> {
    ensure!(
        !current.metadata()?.permissions().readonly(),
        "Файл лаунчера доступен только для чтения"
    );
    #[cfg(windows)]
    let stage = current.with_extension("update.exe");
    #[cfg(target_os = "linux")]
    let stage = {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            current.file_name().is_some_and(|n| n == "sfrp"),
            "Сохраните имя программы sfrp"
        );
        let stage = current.with_file_name("sfrp.update.bin");
        for p in [&stage, &stage.with_extension("part")] {
            if let Ok(meta) = p.symlink_metadata() {
                ensure!(
                    meta.is_file() && meta.nlink() == 1,
                    "Неверный путь обновления"
                );
            }
        }
        stage
    };
    let asset = r.asset();
    fetch_with(update_client, &asset, &stage, progress, &Control::default()).context(
        "Не удалось загрузить обновление. Проверьте подключение и права записи в папку лаунчера",
    )?;
    // Deny writes and replacement from the final integrity check through CreateProcess.
    #[cfg(windows)]
    let _pin = OpenOptions::new().read(true).share_mode(1).open(&stage)?;
    ensure!(valid(&stage, &asset)?, "Ошибка проверки обновления");
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&stage, fs::Permissions::from_mode(0o755))?;
    }
    progress("Перезапускаем лаунчер", 1.);
    std::process::Command::new(&stage)
        .arg("--apply-update")
        .arg(fingerprint(current)?)
        .spawn()
        .context("Не удалось запустить обновление")?;
    Ok(())
}

// Windows can rename a running source image, but cannot replace a running target.
// The child holds the profile lock and has initialized its window before committing.
pub fn apply_update(stage: &Path, expected: &str) -> Result<PathBuf> {
    ensure!(
        stage
            .file_stem()
            .and_then(|s| Path::new(s).extension())
            .is_some_and(|ext| ext == "update"),
        "Неверный путь обновления"
    );
    #[cfg(windows)]
    let target = stage.with_extension("").with_extension("exe");
    #[cfg(target_os = "linux")]
    let target = {
        ensure!(
            stage.file_name().is_some_and(|s| s == "sfrp.update.bin"),
            "Неверное имя обновления"
        );
        stage.with_file_name("sfrp")
    };
    ensure!(
        fingerprint(&target)? == expected,
        "Версия лаунчера изменилась во время обновления"
    );
    fs::rename(stage, &target)
        .context("Не удалось заменить лаунчер. Закройте другие копии и проверьте права записи")?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_payload_is_platform_specific() {
        let windows = r#"{"version":"1.1.0","size":42,"sha256":"abc"}"#;
        let linux = format!(r#"{{"linux_x86_64":{windows}}}"#);
        assert_eq!(release_payload(windows).is_ok(), cfg!(windows));
        assert_eq!(release_payload(&linux).is_ok(), cfg!(target_os = "linux"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_update_replaces_only_expected_binary() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("sfrp-update-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let target = dir.join("sfrp");
        let stage = dir.join("sfrp.update.bin");
        fs::write(&target, b"old")?;
        fs::write(&stage, b"new")?;
        assert!(apply_update(&stage, "stale").is_err());
        assert_eq!(fs::read(&target)?, b"old");
        assert_eq!(apply_update(&stage, &fingerprint(&target)?)?, target);
        assert_eq!(fs::read(&target)?, b"new");
        fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[test]
    fn update_precedence_and_url() -> Result<()> {
        let current = semver::Version::parse("0.2.0")?;
        for (version, newer) in [
            ("0.1.9", false),
            ("0.2.0", false),
            ("0.2.0+build", false),
            ("0.2.0-rc.1", false),
            ("0.2.1", true),
            ("1.0.0", true),
        ] {
            let release = Release {
                version: version.parse()?,
                size: 100,
                sha256: "a".repeat(64),
                notes: vec![],
            };
            assert_eq!(release.newer(&current), newer);
            #[cfg(target_os = "linux")]
            assert_eq!(
                release.asset().url,
                hosts::download(&format!("sfrp-{version}-linux-x86_64"))
            );
            #[cfg(windows)]
            assert_eq!(
                release.asset().url,
                hosts::download(&format!("sfrp-{version}.exe"))
            );
        }
        Ok(())
    }

    #[test]
    fn manifest_errors_and_redirects() -> Result<()> {
        use std::{io::BufRead, net::TcpListener};
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/launcher.json", listener.local_addr()?);
        let server = std::thread::spawn(move || -> Result<()> {
            for (status, body) in [
                ("404 Not Found", ""),
                ("302 Found\r\nLocation: https://example.invalid/", ""),
                ("200 OK", "{"),
                ("200 OK", &"x".repeat(8193)),
            ] {
                let (mut stream, _) = listener.accept()?;
                for line in std::io::BufReader::new(&stream).lines() {
                    if line?.is_empty() {
                        break;
                    }
                }
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )?;
            }
            Ok(())
        });
        assert!(update_client()?.get(&url).send().is_err());
        let http = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(2))
            .build()?;
        assert!(parse_release(http.get(&url).send()?)?.is_none());
        for expected in ["302", "EOF", "Слишком большой"] {
            let result = parse_release(http.get(&url).send()?);
            assert!(result.err().unwrap().to_string().contains(expected));
        }
        server.join().unwrap()?;
        assert!(http.get(&url).send().is_err());
        Ok(())
    }

    #[test]
    fn resume_and_integrity() -> Result<()> {
        use std::{
            io::{BufRead, BufReader},
            net::TcpListener,
            thread,
        };
        let dir = std::env::temp_dir().join(format!("sfrp-fetch-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let control = Control::default();
        let file = dir.join("test.exe");
        let part = file.with_extension("part");
        let http = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()?;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let asset = Asset {
            url: format!("http://{}/file", listener.local_addr()?),
            size: 6,
            sha256: format!("{:x}", Sha256::digest(b"abcdef")),
        };
        let server = thread::spawn(move || -> Result<()> {
            let partial = "206 Partial Content\r\nContent-Range: bytes 3-5/6";
            for (range, status, body) in [
                (true, partial, "def"),
                (
                    true,
                    "206 Partial Content\r\nContent-Range: bytes 2-4/6",
                    "def",
                ),
                (true, "200 OK", "abcdef"),
                (true, partial, "def"),
                (false, "200 OK", "abcdef"),
                (true, "416 Range Not Satisfiable", ""),
                (false, "200 OK", "abcdef"),
                (false, "200 OK", "broken"),
                (false, "200 OK", "abc"),
                (true, partial, "def"),
            ] {
                let (mut stream, _) = listener.accept()?;
                let request = BufReader::new(&stream)
                    .lines()
                    .map_while(std::io::Result::ok)
                    .take_while(|l| !l.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                assert_eq!(request.to_lowercase().contains("range: bytes=3-"), range);
                let len = if body == "abc" { 6 } else { body.len() };
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}"
                )?;
            }
            Ok(())
        });
        for (prefix, ok) in [
            ("abc", true),
            ("abc", false),
            ("bad", true),
            ("bad", true),
            ("abc", true),
            ("", false),
        ] {
            fs::write(&part, prefix)?;
            assert_eq!(
                transfer(
                    &http,
                    &asset,
                    &part,
                    prefix.len() as u64,
                    &|_, _| {},
                    &control
                )
                .is_ok(),
                ok
            );
            assert_eq!(valid(&part, &asset)?, ok);
        }
        assert!(transfer(&http, &asset, &part, 0, &|_, _| {}, &control).is_err());
        assert_eq!(fs::read(&part)?, b"abc");
        transfer(&http, &asset, &part, 3, &|_, _| {}, &control)?;
        assert!(valid(&part, &asset)?);
        server.join().unwrap()?;
        fs::write(&part, b"abcdef")?;
        fetch_with(client, &asset, &file, &|_, _| {}, &control)?;
        assert!(valid(&file, &asset)? && !part.exists());
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn cancel_extraction_preserves_foreign_files() -> Result<()> {
        let root = std::env::temp_dir().join(format!("sfrp-cancel-{}", std::process::id()));
        fs::create_dir(&root)?;
        let mut zip = zip::ZipWriter::new(File::create_new(root.join("test.zip"))?);
        for name in ["folder/first", "replace", "folder/second"] {
            let zstd = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Zstd);
            zip.start_file(name, zstd)?;
            zip.write_all(b"data")?;
        }
        drop(zip.finish()?);
        let control = Control::default();
        let dest = root.join("game");
        let job = Job::begin(&root, dest.clone())?;
        let stage = job.part().with_extension("stage").join("game");
        let result = extract(
            File::open(root.join("test.zip"))?,
            &job,
            "ignored",
            &|_, p| {
                if p > 0.5 {
                    fs::rename(stage.join("replace"), root.join("moved")).unwrap();
                    fs::write(stage.join("replace"), b"foreign").unwrap();
                    fs::write(stage.join("mine"), b"keep").unwrap();
                    control.pause();
                }
            },
            &control,
        );
        assert!(result.is_err() && !dest.exists() && !stage.exists());
        // Set aside with the files that are not ours.
        let stage = fs::read_dir(&root)?
            .flatten()
            .map(|e| e.path().join("game"))
            .find(|p| p.is_dir())
            .unwrap();
        assert!(!stage.join("folder").exists());
        assert_eq!(fs::read(stage.join("mine"))?, b"keep");
        assert_eq!(fs::read(stage.join("replace"))?, b"foreign");
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    #[ignore = "live master script"]
    fn fresh_script() -> Result<()> {
        let old = semver::Version::new(1, 0, 0);
        let github = script_from_github(&old)?.context("GitHub")?;
        let archive = script_from_archive(&old)?.context("dl.bw-p.net")?;
        println!(
            "{:?} {:?}",
            script_version(&github),
            script_version(&archive)
        );
        let root = std::env::temp_dir().join(format!("sfrp-script-{}", std::process::id()));
        let path = root.join("moonloader/sfrp.lua");
        fs::create_dir_all(path.parent().unwrap())?;
        refresh_script(&root)?;
        assert!(!path.exists());
        fs::write(&path, "local VERSION = \"1.0.0\"\n")?;
        refresh_script(&root)?;
        assert!(fs::read(&path)? == github);
        // A newer local script is not rolled back.
        let newer = "local VERSION = \"999.0.0\"\n";
        fs::write(&path, newer)?;
        refresh_script(&root)?;
        assert_eq!(fs::read_to_string(&path)?, newer);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn reject_bad_signature() {
        assert!(verify(Envelope {
            payload: "{}".into(),
            signature: "00".repeat(64)
        })
        .is_err());
    }
    #[test]
    #[cfg(windows)]
    #[ignore = "requires python sign.py"]
    fn signed_release() -> Result<()> {
        let mut env: Envelope = serde_json::from_slice(&fs::read("dist/launcher.json")?)?;
        let release = verify(serde_json::from_slice(&fs::read("dist/launcher.json")?)?)?;
        assert_eq!(release.version.to_string(), env!("CARGO_PKG_VERSION"));
        let versioned = Path::new("dist").join(format!("sfrp-{}.exe", release.version));
        assert!(valid(&versioned, &release.asset())?);
        let exe = Path::new("target/release/sfrp.exe");
        assert!(valid(
            exe,
            &Asset {
                url: String::new(),
                size: release.size,
                sha256: release.sha256.clone()
            }
        )?);
        assert!(release.newer(&"0.2.0".parse()?));
        assert!(!release.newer(&release.version));
        let dir = std::env::temp_dir().join(format!("sfrp-update-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let stub = dir.join("sfrp.exe");
        fs::copy(std::env::current_exe()?, &stub)?;
        let old = fingerprint(&stub)?;
        let stage = stub.with_extension("update.exe");
        fs::copy(&versioned, &stage)?;
        assert!(apply_update(&stage, "stale").is_err());
        let lock = OpenOptions::new().read(true).share_mode(1).open(&stub)?;
        assert!(apply_update(&stage, &old).is_err());
        drop(lock);
        assert_eq!(fingerprint(&stub)?, old);
        assert_eq!(apply_update(&stage, &old)?, stub);
        assert!(valid(&stub, &release.asset())? && !stage.exists());
        fs::remove_dir_all(dir)?;
        env.payload.push(' ');
        assert!(verify(env).is_err());
        Ok(())
    }
    #[test]
    #[ignore = "uses local packaging archive"]
    fn install_archive() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("sfrp-install-{}", std::process::id()));
        let base = dir.as_path();
        fs::create_dir(base)?;
        let dest = base.join("GTA_CORP");
        let job = Job::begin(base, dest.clone())?;
        let url = crate::install::asset().url;
        fs::copy(
            Path::new("work").join(url.rsplit('/').next().unwrap()),
            job.part(),
        )?;
        let root = game(&job, &|_, _| {}, &Control::default())?;
        assert!(Job::pending(base).unwrap().completed());
        job.finalize(base)?;
        assert!(Job::pending(base).is_none());
        assert!(!newer_build(&root));
        fs::write(root.join(".sfrp-build"), "older")?;
        assert!(newer_build(&root));
        crate::game::install(&root)?;
        crate::game::Profile {
            folder: root.clone(),
            standard: true,
            ..Default::default()
        }
        .verify(&|_, _| {})?;
        let files = crate::game::Files::scan(&root);
        assert!(files.mods.len() > 20 && files.configs.len() > 10);
        assert!(Job::begin(base, dest).is_err());
        fs::remove_dir_all(base)?;
        Ok(())
    }
    #[test]
    #[ignore = "live downloads"]
    fn openmp_download() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("sfrp-cli-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let root = dir.as_path();
        samp_cli(root, &|_, _| {}, &Control::default())?;
        let exe = omp(root, &|_, _| {}, &Control::default())?;
        let mut part = File::create(exe.with_extension("part"))?;
        std::io::copy(&mut File::open(&exe)?.take(1000000), &mut part)?;
        drop(part);
        fs::remove_file(exe)?;
        omp(root, &|_, _| {}, &Control::default())?;
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
