use anyhow::{ensure, Context, Result};
use encoding_rs::WINDOWS_1251;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub use crate::hosts::SERVER;
pub fn dim() -> u8 {
    60
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Profile {
    /// Shade over the launcher background and over the loading screen, percent.
    #[serde(default = "dim")]
    pub dim: u8,
    #[serde(default = "dim")]
    pub load_dim: u8,
    /// Version whose changes the player has already seen.
    #[serde(default)]
    pub seen: String,
    pub folder: PathBuf,
    #[serde(default)]
    pub standard: bool,
    pub nick: String,
    #[serde(default)]
    pub nicks: Vec<String>,
    pub server: String,
    #[serde(skip)]
    pub password: String,
    #[cfg(target_os = "linux")]
    #[serde(default)]
    pub runner: String,
    #[cfg(target_os = "linux")]
    #[serde(default)]
    pub prefix: String,
}
pub fn check(root: &Path) -> Result<()> {
    for name in ["gta_sa.exe", "samp.dll"] {
        ensure!(root.join(name).is_file(), "В папке нет {name}");
    }
    Ok(())
}
pub fn server_parts(address: &str) -> Result<(&str, &str)> {
    let (host, port) = address
        .trim()
        .rsplit_once(':')
        .context("Введите адрес:порт")?;
    ensure!(
        !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
            && port.parse::<u16>().is_ok_and(|n| n > 0),
        "Неверный адрес или порт"
    );
    Ok((host, port))
}
impl Profile {
    pub fn verify(&self, progress: &crate::download::Progress) -> Result<()> {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        check(&self.folder)?;
        let r3 = crate::bonus::verify_client(&self.folder)?;
        // Only compare immutable components of the bundled release. A custom
        // installation can legitimately have a different client version.
        for (i, (name, expected)) in [
            (
                "gta_sa.exe",
                [
                    // One byte differs: video modes are listed only in 32 bit.
                    "c93f7b0972d9db502a70d5861ecfc0cf9a4f307831a7b328811bc73a833d4132",
                    // Builds installed before 1.1.
                    "f01a00ce950fa40ca1ed59df0e789848c6edcf6405456274965885d0929343ac",
                ]
                .as_slice(),
            ),
            (
                "samp.dll",
                &["c36b1477708d2c084d48478dd6f9004507eaf69bdbb8dc2394abf57dda76ab01"],
            ),
        ]
        .into_iter()
        .enumerate()
        {
            progress(&format!("Проверяем {name}"), i as f32 / 2.);
            let mut file = fs::File::open(self.folder.join(name))?;
            let mut header = [0; 2];
            file.read_exact(&mut header)
                .with_context(|| format!("Не удалось прочитать {name}"))?;
            ensure!(header == *b"MZ", "Повреждён файл {name}");
            if self.standard && !(name == "samp.dll" && r3) {
                let mut hash = Sha256::new();
                hash.update(header);
                std::io::copy(&mut file, &mut hash)?;
                ensure!(
                    expected.contains(&format!("{:x}", hash.finalize()).as_str()),
                    "Файл {name} отличается от стандартной сборки"
                );
            }
        }
        if self.standard {
            for (name, bytes) in [
                (
                    "moonloader/sfrp.lua",
                    include_bytes!("../assets/sfrp.lua").as_slice(),
                ),
                (
                    "moonloader/lib/MoonAdditions.dll",
                    include_bytes!("../assets/MoonAdditions.dll").as_slice(),
                ),
            ] {
                ensure!(
                    fs::read(self.folder.join(name)).is_ok_and(|b| {
                        b == bytes || (name.ends_with(".lua") && script_version(&b).is_some())
                    }),
                    "Проверьте мастер-скрипт Brentwood Project ({name})"
                );
            }
        }
        progress("Проверка завершена", 1.);
        Ok(())
    }
    pub fn player_name(&self) -> Result<&str> {
        let nick = self.nick.trim();
        if let Some(c) = nick
            .chars()
            .find(|c| !c.is_ascii_alphanumeric() && !"_[]().$@=".contains(*c))
        {
            anyhow::bail!(
                "Недопустимый символ «{c}». Используйте латиницу, цифры и _ [ ] ( ) . $ @ ="
            );
        }
        ensure!(
            (3..=24).contains(&nick.len()),
            "Введите ник от 3 до 24 символов"
        );
        Ok(nick)
    }
    /// open.mp CLI takes only letters, digits, _ and []. SA:MP and the server take the rest too.
    pub fn needs_samp_cli(nick: &str) -> bool {
        nick.contains(['.', '(', ')', '$', '@', '='])
    }
    pub fn remember_nick(&mut self) {
        if let Ok(nick) = self.player_name() {
            let nick = nick.to_owned();
            self.nicks.retain(|n| !n.eq_ignore_ascii_case(&nick));
            self.nicks.insert(0, nick);
        }
    }
}

// The installer needs the first four components and supplies MoonAdditions and SFRP.
pub const COMPONENTS: [(&str, &[&str]); 7] = [
    ("MoonLoader", &["MoonLoader.asi", "scripts/MoonLoader.asi"]),
    (
        "SAMPFUNCS",
        &[
            "SAMPFUNCS.asi",
            "scripts/SAMPFUNCS.asi",
            "SAMPFUNCS/SAMPFUNCS.asi",
        ],
    ),
    ("ModLoader", &["modloader.asi", "scripts/modloader.asi"]),
    (
        "mimgui",
        &[
            "moonloader/lib/mimgui/init.lua",
            "moonloader/lib/mimgui.lua",
        ],
    ),
    (
        "MoonAdditions",
        &[
            "moonloader/lib/MoonAdditions.dll",
            "moonloader/MoonAdditions.dll",
        ],
    ),
    ("Мастер-скрипт Brentwood Project", &["moonloader/sfrp.lua"]),
    (
        "ASI Loader",
        &[
            "vorbisFile.dll",
            "dinput8.dll",
            "dsound.dll",
            "winmm.dll",
            "version.dll",
            "d3d9.dll",
        ],
    ),
];

fn packages(root: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(entries) = fs::read_dir(root.join("modloader")) {
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with('.')
                && !name.eq_ignore_ascii_case("_ignore")
                && e.file_type().is_ok_and(|t| t.is_dir())
            {
                paths.push(e.path());
            }
        }
    }
    paths.sort();
    paths
}

fn components(root: &Path, packs: &[PathBuf]) -> [Option<PathBuf>; COMPONENTS.len()] {
    COMPONENTS.map(|(name, paths)| {
        if name == "ASI Loader" {
            // Stock vorbisFile.dll and graphics wrappers alone are not ASI loaders.
            return paths.iter().map(|file| root.join(file)).find(|path| {
                if !path
                    .metadata()
                    .is_ok_and(|m| m.is_file() && m.len() <= 8 * 1024 * 1024)
                {
                    return false;
                }
                if path.ends_with("vorbisFile.dll") && root.join("vorbisHooked.dll").is_file() {
                    return true;
                }
                fs::read(path).is_ok_and(|b| {
                    [
                        b"ASI Loader".as_slice(),
                        b"A\0S\0I\0 \0L\0o\0a\0d\0e\0r",
                        b"*.asi",
                    ]
                    .iter()
                    .any(|marker| {
                        b.windows(marker.len())
                            .any(|w| w.eq_ignore_ascii_case(marker))
                    })
                })
            });
        }
        std::iter::once(root)
            .chain(packs.iter().map(PathBuf::as_path))
            .flat_map(|dir| paths.iter().map(move |file| dir.join(file)))
            .find(|p| p.is_file())
    })
}

pub fn install(root: &Path) -> Result<()> {
    check(root)?;
    for ((_, paths), found) in COMPONENTS
        .into_iter()
        .zip(components(root, &packages(root)))
        .take(4)
    {
        ensure!(found.is_some(), "Требуется {}", paths[0])
    }
    let ml = root.join("moonloader");
    fs::create_dir_all(ml.join("lib"))?;
    for (name, data) in [
        (
            "lib/MoonAdditions.dll",
            include_bytes!("../assets/MoonAdditions.dll").as_slice(),
        ),
        ("sfrp.lua", include_bytes!("../assets/sfrp.lua").as_slice()),
    ] {
        let p = ml.join(name);
        if fs::read(&p).is_ok_and(|b| {
            b == data || (name == "sfrp.lua" && script_version(&b) > script_version(data))
        }) {
            continue;
        }
        save(&p, data)?;
    }
    Ok(())
}
// The master script replaces itself in game, so its bytes may legitimately differ from ours.
pub(crate) fn script_version(bytes: &[u8]) -> Option<semver::Version> {
    bytes.split(|&b| b == b'\n').find_map(|line| {
        let version = line
            .strip_prefix(b"local VERSION = \"")?
            .split(|&b| b == b'"')
            .next()?;
        semver::Version::parse(std::str::from_utf8(version).ok()?).ok()
    })
}
pub(crate) fn backup_path(path: &Path) -> PathBuf {
    let mut backup = path.as_os_str().to_owned();
    backup.push(".sfrp.bak");
    backup.into()
}

pub(crate) fn save(path: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let tmp = path.with_file_name(format!(".sfrp-{}.tmp", std::process::id()));
    let backup = backup_path(path);
    if path.try_exists()? && !backup.try_exists()? {
        let mut original = fs::File::open(path)?;
        let mut copy = fs::File::create_new(&tmp)?;
        let result = std::io::copy(&mut original, &mut copy).and_then(|_| copy.sync_all());
        drop(copy);
        if let Err(e) = result.and_then(|_| crate::shell::move_new(&tmp, &backup)) {
            let _ = fs::remove_file(&tmp);
            return Err(e.into());
        }
    }
    let mut f = fs::File::create_new(&tmp)?;
    let result = f.write_all(data).and_then(|_| f.sync_all());
    drop(f);
    if let Err(e) = result.and_then(|_| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(tmp);
        return Err(e.into());
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Cleo,
    Lua,
    Asi,
    Sampfuncs,
    Modloader,
}
impl Kind {
    pub const ALL: [Kind; 5] = [
        Self::Cleo,
        Self::Lua,
        Self::Asi,
        Self::Sampfuncs,
        Self::Modloader,
    ];
    pub fn title(self) -> &'static str {
        match self {
            Self::Cleo => "CLEO",
            Self::Lua => "MoonLoader (Lua)",
            Self::Asi => "ASI",
            Self::Sampfuncs => "SAMPFUNCS",
            Self::Modloader => "ModLoader",
        }
    }
}
pub struct Modification {
    pub kind: Kind,
    pub path: PathBuf,
    pub optional: bool,
}
#[derive(Default)]
pub struct Files {
    pub bonus: Option<Result<crate::bonus::State>>,
    pub options: std::collections::BTreeMap<String, Vec<crate::ini::Parameter>>,
    pub parameters: Vec<crate::ini::Parameter>,
    pub configs: Vec<PathBuf>,
    pub mods: Vec<Modification>,
    pub loader: Option<Result<crate::modloader::Config>>,
    pub components: [Option<PathBuf>; COMPONENTS.len()],
}
impl Files {
    pub fn scan(root: &Path) -> Self {
        let mut files = Self::default();
        if root.as_os_str().is_empty() {
            return files;
        }
        let state = crate::bonus::scan_or_recover(root);
        if let Ok(state) = &state {
            files.options = state.parameters(root);
        }
        files.bonus = Some(state);
        let packs = packages(root);
        if !packs.is_empty() {
            files.loader = Some(crate::modloader::Config::load(&root.join("modloader")));
        }
        files.components = components(root, &packs);
        for dir in [
            "",
            "scripts",
            "cleo",
            "moonloader",
            "moonloader/config",
            "SAMPFUNCS",
            "modloader",
            "modloader/Windowed Mode",
        ] {
            let entries = fs::read_dir(root.join(dir));
            #[cfg(target_os = "linux")]
            let entries = match (dir, entries) {
                ("SAMPFUNCS", Err(_)) => fs::read_dir(root.join("sampfuncs")),
                (_, entries) => entries,
            };
            let Ok(entries) = entries else {
                continue;
            };
            for e in entries.flatten() {
                let p = e.path();
                if !e.file_type().is_ok_and(|t| t.is_file()) {
                    continue;
                }
                let name = e.file_name().to_string_lossy().to_lowercase();
                let active = name.trim_end_matches(".disabled");
                if [".ini", ".cfg", ".conf", ".json"]
                    .iter()
                    .any(|s| name.ends_with(s))
                    && e.metadata().is_ok_and(|m| m.len() < 524288)
                {
                    files.parameters.extend(crate::ini::read(&p));
                    files.configs.push(p)
                } else {
                    let kind = match active {
                        "cleo.asi" => Kind::Cleo,
                        "moonloader.asi" => Kind::Lua,
                        "sampfuncs.asi" => Kind::Sampfuncs,
                        "modloader.asi" => Kind::Modloader,
                        _ => match active.rsplit_once('.').map(|(_, ext)| ext) {
                            Some("cs" | "cs3" | "cs4" | "cleo") => Kind::Cleo,
                            Some("lua" | "luac") => Kind::Lua,
                            Some("asi") => Kind::Asi,
                            Some("sf") => Kind::Sampfuncs,
                            _ => continue,
                        },
                    };
                    let optional = !matches!(
                        active,
                        "moonloader.asi"
                            | "sampfuncs.asi"
                            | "modloader.asi"
                            | "sfrp.lua"
                            | "fixrce_miturbo.asi"
                            | "cleo.asi"
                    );
                    files.mods.push(Modification {
                        kind,
                        path: p,
                        optional,
                    });
                }
            }
        }
        files.configs.sort();
        if let Some(path) = files.components[4].clone() {
            files.mods.push(Modification {
                kind: Kind::Lua,
                path,
                optional: false,
            });
        }
        files
            .mods
            .extend(packs.into_iter().map(|path| Modification {
                kind: Kind::Modloader,
                path,
                optional: false,
            }));
        files
            .mods
            .sort_by(|a, b| (a.kind, &a.path).cmp(&(b.kind, &b.path)));
        files
    }
}
pub fn toggle(p: &Path) -> Result<()> {
    let name = p
        .file_name()
        .context("Не указано имя файла")?
        .to_string_lossy();
    let new = if let Some(s) = name.strip_suffix(".disabled") {
        p.with_file_name(s)
    } else {
        p.with_file_name(format!("{name}.disabled"))
    };
    ensure!(!new.exists(), "Файл уже существует");
    fs::rename(p, new)?;
    Ok(())
}
pub struct Editor {
    pub raw: bool,
    pub path: PathBuf,
    pub text: String,
    saved: String,
    original: Vec<u8>,
    legacy: bool,
    crlf: bool,
}
impl Editor {
    pub fn open(path: PathBuf) -> Result<Self> {
        let original = fs::read(&path)?;
        ensure!(!original.contains(&0), "Двоичный формат");
        let legacy = std::str::from_utf8(&original).is_err();
        let text = if legacy {
            WINDOWS_1251
                .decode_without_bom_handling(&original)
                .0
                .into_owned()
        } else {
            String::from_utf8(original.clone())?
        };
        let crlf = text.contains("\r\n");
        let text = text.replace("\r\n", "\n");
        Ok(Self {
            raw: !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("ini"))
                || !text.contains('='),
            path,
            saved: text.clone(),
            text,
            original,
            legacy,
            crlf,
        })
    }
    pub fn options(&mut self, ui: &mut eframe::egui::Ui) {
        use crate::ui::*;
        use eframe::egui::*;
        let mut offset = 0;
        let mut change = None;
        for line in self.text.split_inclusive('\n') {
            let start = offset;
            offset += line.len();
            let line = line.trim_end();
            if line.trim_start().starts_with('[') {
                let r = space(ui, 36.);
                single(ui, r.left_center(), r.width(), line, font(SEMI, 14.), TINT);
                continue;
            }
            let Some((key, rhs)) = line.split_once('=') else {
                continue;
            };
            if key.trim().is_empty() || key.trim_start().starts_with([';', '#', '/']) {
                continue;
            }
            let value = rhs.split([';', '#']).next().unwrap_or_default().trim();
            let first = start + key.len() + 1 + rhs.len() - rhs.trim_start().len();
            let r = space(ui, 42.);
            let id = ui.id().with(start);
            if !ui.is_rect_visible(r) && !ui.memory(|m| m.has_focus(id)) {
                continue;
            }
            let mut edited = value.to_owned();
            let field = Rect::from_center_size(r.right_center() - vec2(110., 0.), vec2(220., 36.));
            single(
                ui,
                r.left_center(),
                r.width() - 232.,
                key.trim(),
                font(MEDIUM, 13.),
                WHITE,
            );
            fill(ui, field, 10, FIELD, LINE);
            let mut input = ui.new_child(UiBuilder::new().max_rect(field));
            if input
                .add(
                    TextEdit::singleline(&mut edited)
                        .id(id)
                        .font(FontId::proportional(16.))
                        .frame(false)
                        .margin(Margin::symmetric(10, 0))
                        .vertical_align(Align::Center)
                        .min_size(field.size())
                        .desired_width(f32::INFINITY),
                )
                .changed()
            {
                change = Some((first..first + value.len(), edited));
            }
        }
        if let Some((range, value)) = change {
            self.text.replace_range(range, &value)
        }
    }
    pub fn ensure_saved(editor: Option<&Self>) -> Result<()> {
        ensure!(
            editor.is_none_or(|e| e.text == e.saved),
            "Сначала сохраните файл или закройте редактор"
        );
        Ok(())
    }
    pub fn write(&mut self) -> Result<()> {
        ensure!(
            fs::read(&self.path)? == self.original,
            "Файл изменился. Откройте заново"
        );
        let text = if self.crlf {
            self.text.replace('\n', "\r\n")
        } else {
            self.text.clone()
        };
        if self
            .path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("json"))
        {
            serde_json::from_str::<serde_json::Value>(&text)?;
        }
        let bytes = if self.legacy {
            let (bytes, _, errors) = WINDOWS_1251.encode(&text);
            ensure!(!errors, "Символы не поддерживаются в Windows-1251");
            bytes.into_owned()
        } else {
            text.into_bytes()
        };
        save(&self.path, &bytes)?;
        self.original = bytes;
        self.saved.clone_from(&self.text);
        Ok(())
    }
}

#[test]
fn editor_protects_unsaved_text() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("sfrp-editor-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let path = dir.join("draft.ini");
    fs::write(&path, b";\xef\xf0\r\nx=1\r\n")?;
    let mut editor = Editor::open(path)?;
    Editor::ensure_saved(Some(&editor))?;
    editor.text.push_str("y=2\n");
    assert!(Editor::ensure_saved(Some(&editor)).is_err());
    editor.write()?;
    Editor::ensure_saved(Some(&editor))?;
    editor.write()?;
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn backup_is_published_once() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("sfrp-backup-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let path = dir.join("a.ini");
    fs::write(&path, b"original")?;
    save(&path, b"first")?;
    save(&path, b"second")?;
    assert_eq!(fs::read(backup_path(&path))?, b"original");
    assert_eq!(fs::read(&path)?, b"second");
    assert_eq!(fs::read_dir(&dir)?.count(), 2);
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn self_updated_script_is_accepted() {
    let ours = script_version(include_bytes!("../assets/sfrp.lua"));
    assert!(ours.is_some());
    assert!(script_version(b"-- \xff\r\nlocal VERSION = \"999.0.0\"\r\n") > ours);
    assert!(script_version(b"print('other')").is_none());
}

#[test]
fn nickname_history_and_cli_rules() -> Result<()> {
    let mut p: Profile =
        serde_json::from_str(r#"{"nick":"Alex_Smith","folder":"","server":"host:7777"}"#)?;
    for name in [
        "Alex_Smith",
        "[SF]Jack",
        " alex_smith ",
        "Alex.White",
        "ab",
        "Bad-Name",
        "Bad Name",
        "Имя_Имя",
    ] {
        p.nick = name.into();
        p.remember_nick();
    }
    let restored: Profile = serde_json::from_slice(&serde_json::to_vec(&p)?)?;
    assert_eq!(restored.nicks, ["Alex.White", "alex_smith", "[SF]Jack"]);
    assert!(p.player_name().is_err());
    for (nick, samp) in [("Alex_[SF]1", false), ("(A)$b@c=d.e", true)] {
        p.nick = nick.into();
        assert_eq!(p.player_name()?, nick);
        assert_eq!(Profile::needs_samp_cli(nick), samp);
    }
    Ok(())
}

#[test]
fn custom_layout_and_components() -> Result<()> {
    let root = std::env::temp_dir().join(format!("sfrp-mods-{}", std::process::id()));
    fs::create_dir(&root)?;
    for file in [
        "gta_sa.exe",
        "samp.dll",
        "MoonLoader.asi",
        "scripts/modloader.asi",
        "scripts/patch.ASI",
        "SAMPFUNCS/Test.sf",
        "cleo/Car.cs.disabled",
        "moonloader/lib/mimgui/init.lua",
        "moonloader/Test.luac",
        "modloader/Pack/data.txt",
        "modloader/.data/hidden.asi",
        "modloader/.profiles/hidden",
    ] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, [])?;
    }
    assert!(install(&root).is_err()); // An SF directory alone is insufficient.
    fs::write(root.join("scripts/SAMPFUNCS.asi"), [])?;
    install(&root)?;
    fs::write(root.join("vorbisFile.dll"), b"stock")?;
    assert!(Files::scan(&root).components[6].is_none());
    fs::write(root.join("vorbisHooked.dll"), [])?;
    let files = Files::scan(&root);
    assert!(files.components.iter().all(Option::is_some));
    assert_eq!(
        files.components[1],
        Some(root.join("scripts/SAMPFUNCS.asi"))
    );
    assert!(files
        .mods
        .iter()
        .any(|m| m.kind == Kind::Lua && !m.optional && m.path.ends_with("MoonAdditions.dll")));
    for (kind, count) in [
        (Kind::Cleo, 1),
        (Kind::Lua, 4),
        (Kind::Asi, 1),
        (Kind::Sampfuncs, 2),
        (Kind::Modloader, 2),
    ] {
        assert_eq!(files.mods.iter().filter(|m| m.kind == kind).count(), count);
    }
    fs::rename(
        root.join("scripts/SAMPFUNCS.asi"),
        root.join("modloader/Pack/SAMPFUNCS.asi"),
    )?;
    assert!(Files::scan(&root).components[1].is_some());
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn profile_does_not_persist_password() {
    let p = Profile {
        password: "example".into(),
        ..Default::default()
    };
    assert!(!serde_json::to_string(&p).unwrap().contains("password"));
}
#[test]
fn edit_and_toggle() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("sfrp-test-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let path = dir.join("example.ini");
    let data = b";\xef\xf0\xe8\xe2\xe5\xf2\r\nx=1\r\n";
    fs::write(&path, data)?;
    let mut editor = Editor::open(path.clone())?;
    editor.text = editor.text.replace("x=1", "x=0");
    editor.write()?;
    assert_eq!(fs::read(dir.join("example.ini.sfrp.bak"))?, data);
    assert_eq!(
        fs::read(&path)?,
        data.map(|b| if b == b'1' { b'0' } else { b })
    );
    fs::write(&path, "changed")?;
    assert!(editor.write().is_err());
    let plugin = dir.join("example.asi");
    fs::write(&plugin, [])?;
    toggle(&plugin)?;
    toggle(&dir.join("example.asi.disabled"))?;
    assert!(plugin.exists());
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn server_dialog_and_launch_validate_the_same_address() {
    assert_eq!(
        server_parts(SERVER).unwrap(),
        SERVER.split_once(':').unwrap()
    );
    assert_eq!(
        server_parts(" 127.0.0.1:1234 ").unwrap(),
        ("127.0.0.1", "1234")
    );
    for address in [
        ":7777",
        "host",
        "host:0",
        "host:65536",
        "host:abc",
        "a b:7777",
    ] {
        assert!(server_parts(address).is_err());
    }
}
