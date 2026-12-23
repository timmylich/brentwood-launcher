//! Mod Loader's selected folder profile. List sections contain bare names, not key/value pairs.
use anyhow::{ensure, Context, Result};
use encoding_rs::WINDOWS_1251;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub struct Config {
    path: PathBuf,
    original: Option<Vec<u8>>,
    text: String,
    legacy: bool,
    prefix: String,
    pub profile: String,
}

pub struct State {
    pub enabled: bool,
    pub priority: u8,
    pub locked: Option<&'static str>,
}

pub enum Change {
    Enable(bool),
    Priority(u8),
}

fn content(line: &str) -> &str {
    line.trim_start_matches('\u{feff}')
        .split([';', '#'])
        .next()
        .unwrap_or_default()
        .trim()
}

fn entries(text: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut section = "";
    text.lines().filter_map(move |line| {
        let value = content(line);
        if let Some(name) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
            section = name.trim();
            None
        } else if value.is_empty() {
            None
        } else {
            Some((section, value))
        }
    })
}

fn setting<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let section = section.to_lowercase();
    let key = key.to_lowercase();
    entries(text).find_map(|(s, value)| {
        let (k, v) = value.split_once('=')?;
        (s.to_lowercase() == section && k.trim().to_lowercase() == key).then(|| v.trim())
    })
}

fn matches(pattern: &str, name: &str) -> bool {
    let pattern = pattern.to_lowercase();
    let name = name.to_lowercase();
    if !pattern.contains(['*', '?']) {
        return pattern == name;
    }
    // Wildcards apply to the entire folder name.
    let mut pat = pattern.chars().peekable();
    let mut rest = name.chars();
    let mut star = None;
    while let Some(c) = rest.clone().next() {
        match pat.peek() {
            Some('*') => {
                pat.next();
                star = Some((pat.clone(), rest.clone()));
            }
            Some(p) if *p == '?' || *p == c => {
                pat.next();
                rest.next();
            }
            _ => {
                let Some((retry, tail)) = &mut star else {
                    return false;
                };
                if tail.next().is_none() {
                    return false;
                }
                pat = retry.clone();
                rest = tail.clone();
            }
        }
    }
    pat.all(|c| c == '*')
}

impl Config {
    pub fn load(dir: &Path) -> Result<Self> {
        fn read(path: &Path) -> Result<Vec<u8>> {
            use std::io::Read;
            let mut bytes = Vec::new();
            fs::File::open(path)?.take(524289).read_to_end(&mut bytes)?;
            ensure!(
                !bytes.contains(&0) && bytes.len() <= 524288,
                "Неверный формат modloader.ini"
            );
            Ok(bytes)
        }
        let path = dir.join("modloader.ini");
        let original = if path.try_exists()? {
            Some(read(&path)?)
        } else {
            None
        };
        let template = dir.join(".data/modloader.ini.0");
        const DEFAULT: &[u8] = b"[Folder.Config]\r\nProfile = Default\r\n\r\n\
            [Profiles.Default.IgnoreMods]\r\n_ignore\r\n";
        let bytes = match &original {
            Some(b) => b.clone(),
            None if template.try_exists()? => read(&template)?,
            None => DEFAULT.to_vec(),
        };
        // ASCII-only defaults in the Russian Windows build also accept ANSI folder names.
        let legacy = bytes.is_ascii() || std::str::from_utf8(&bytes).is_err();
        let text = if legacy {
            WINDOWS_1251
                .decode_without_bom_handling(&bytes)
                .0
                .into_owned()
        } else {
            String::from_utf8(bytes)?
        };
        let profile = setting(&text, "Folder.Config", "Profile")
            .unwrap_or("Default")
            .to_owned();
        ensure!(
            !profile.is_empty() && !profile.contains(['[', ']']),
            "Проверьте имя профиля ModLoader"
        );
        let prefix = format!("Profiles.{profile}.");
        let has_profile = text.lines().any(|line| {
            content(line)
                .to_lowercase()
                .starts_with(&format!("[{prefix}").to_lowercase())
        });
        let flat = text.lines().any(|line| {
            ["[Config]", "[Priority]", "[IgnoreMods]", "[IncludeMods]"]
                .iter()
                .any(|s| content(line).eq_ignore_ascii_case(s))
        });
        ensure!(
            has_profile || (flat && setting(&text, "Folder.Config", "Profile").is_none()),
            "Профиль {profile} не найден в modloader.ini"
        );
        let prefix = if has_profile { prefix } else { String::new() };
        Ok(Self {
            path,
            original,
            text,
            legacy,
            prefix,
            profile,
        })
    }

    pub fn state(&self, name: &str) -> State {
        let config = format!("{}Config", self.prefix);
        let flag = |key| {
            setting(&self.text, &config, key)
                .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        };
        let section = |key| format!("{}{key}", self.prefix).to_lowercase();
        let priority = setting(&self.text, &section("Priority"), name)
            .unwrap_or("50")
            .parse::<u8>()
            .ok()
            .filter(|&p| p <= 100);
        let mut ignored = false;
        let mut wildcard = false;
        let mut included = false;
        let mut own = false;
        let mut other = false;
        let ignore = section("IgnoreMods");
        let include = section("IncludeMods");
        let exclusive = section("ExclusiveMods");
        for (s, v) in entries(&self.text) {
            let s = s.to_lowercase();
            if s == ignore && matches(v, name) {
                ignored = true;
                wildcard |= v.contains(['*', '?']);
            } else if s == include && matches(v, name) {
                included = true;
            } else if (s.ends_with(".exclusivemods") || s == "exclusivemods") && matches(v, name) {
                own |= s == exclusive;
                other |= s != exclusive;
            }
        }
        let blocked =
            flag("IgnoreAllMods") || flag("IgnoreAllFiles") || wildcard || (other && !own);
        let locked = if blocked {
            Some("Отключено правилом профиля")
        } else if priority.is_none()
            || name.contains([';', '#', '=', '\n', '\r'])
            || name.starts_with('[')
            || name.trim() != name
        {
            Some("Проверьте modloader.ini")
        } else if setting(&self.text, &config, "Parents")
            .is_some_and(|v| !v.eq_ignore_ascii_case("$None") && !v.is_empty())
        {
            Some("Наследуемый профиль")
        } else {
            None
        };
        let priority = priority.unwrap_or(50);
        State {
            enabled: !blocked && !ignored && priority > 0 && (!flag("ExcludeAllMods") || included),
            priority,
            locked,
        }
    }

    pub fn save(&self, name: &str, change: Change) -> Result<()> {
        let state = self.state(name);
        ensure!(state.locked.is_none(), "Проверьте правила профиля");
        let mut text = self.text.clone();
        let section = |key| format!("{}{key}", self.prefix);
        let priority = section("Priority");
        let ignore = section("IgnoreMods");
        match change {
            Change::Enable(enable) => {
                edit(&mut text, &ignore, name, None, !enable);
                if enable {
                    if state.priority == 0 {
                        edit(&mut text, &priority, name, Some(50), true);
                    }
                    if setting(&text, &section("Config"), "ExcludeAllMods")
                        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                    {
                        edit(&mut text, &section("IncludeMods"), name, None, true);
                    }
                }
            }
            Change::Priority(value) => {
                ensure!((1..=100).contains(&value), "Укажите приоритет от 1 до 100");
                if state.priority == 0 {
                    edit(&mut text, &ignore, name, None, true);
                }
                edit(&mut text, &priority, name, Some(value), true);
            }
        }
        let bytes = if self.legacy {
            let (data, _, errors) = WINDOWS_1251.encode(&text);
            ensure!(!errors, "Имя папки не поддерживается в Windows-1251");
            data.into_owned()
        } else {
            text.into_bytes()
        };
        ensure!(bytes.len() <= 524288, "Слишком большой modloader.ini");
        let unchanged = match &self.original {
            Some(original) => {
                fs::metadata(&self.path)?.len() == original.len() as u64
                    && fs::read(&self.path)? == *original
            }
            None => !self.path.try_exists()?,
        };
        ensure!(
            unchanged,
            "modloader.ini изменился. Откройте настройки заново"
        );
        crate::game::save(&self.path, &bytes).context("Не удалось записать modloader.ini")
    }
}

// Change only the matched token. Preserve indentation, trailing comments, BOM and line endings.
fn edit(text: &mut String, section: &str, name: &str, priority: Option<u8>, add: bool) {
    let mut inside = false;
    let mut insert = None;
    let mut next = String::new();
    let mut found = false;
    for line in text.split_inclusive('\n') {
        let value = content(line);
        if let Some(s) = value.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            inside = s.trim().to_lowercase() == section.to_lowercase();
        } else if inside {
            if let Some(p) = priority {
                if let Some((k, v)) = value.split_once('=') {
                    if k.trim().to_lowercase() == name.to_lowercase() {
                        next.push_str(&line.replacen(
                            value,
                            &format!("{k}={}{}", &v[..v.len() - v.trim_start().len()], p),
                            1,
                        ));
                        found = true;
                        continue;
                    }
                }
            } else if !value.is_empty()
                && (if add {
                    matches(value, name)
                } else {
                    value.to_lowercase() == name.to_lowercase()
                })
            {
                if add {
                    return;
                }
                if value.len() != line.trim().len() {
                    next.push_str(&line.replacen(value, "", 1));
                }
                found = true;
                continue;
            }
        }
        next.push_str(line);
        if inside && !value.is_empty() {
            insert = Some(next.len());
        }
    }
    if !found && add {
        let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let pos = insert.unwrap_or(next.len());
        let mut item = String::new();
        if !next[..pos].ends_with('\n') {
            item.push_str(eol);
        }
        if insert.is_none() {
            item.push_str(&format!("{eol}[{section}]{eol}"));
        }
        item.push_str(name);
        if let Some(n) = priority {
            item.push_str(&format!(" = {n}"));
        }
        item.push_str(eol);
        next.insert_str(pos, &item);
    }
    *text = next;
}

#[test]
fn edits_active_profile_without_touching_other_rules() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("sfrp-profile-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let path = dir.join("modloader.ini");
    let original="[Folder.Config]\r\nProfile = Test ; selected\r\n[Profiles.Default.Priority]\r\nТрава = 83\r\n[Profiles.Default.ExclusiveMods]\r\nSnow*\r\n[Profiles.Test.Config]\r\nExcludeAllMods=true\r\n[Profiles.Test.Priority]\r\n  трава  = 0  ; priority\r\n[Profiles.Test.IgnoreMods]\r\nТРАВА  ; keep\r\nCar?*\r\n[Profiles.Test.IncludeMods]\r\n; list\r\n";
    let bytes = WINDOWS_1251.encode(original).0;
    fs::write(&path, &bytes)?;
    let config = Config::load(&dir)?;
    assert!(!config.state("Трава").enabled);
    assert!(config.save("Snow pack", Change::Enable(true)).is_err());
    assert!(config.save("Cars", Change::Enable(true)).is_err());
    config.save("Трава", Change::Enable(true))?;
    assert!(config.save("Трава", Change::Priority(60)).is_err());
    let config = Config::load(&dir)?;
    assert!(config.state("Трава").enabled);
    assert_eq!(config.state("Трава").priority, 50);
    config.save("Трава", Change::Priority(89))?;
    let config = Config::load(&dir)?;
    assert!(config.text.contains("  трава  = 89  ; priority\r\n"));
    assert!(config.text.contains("Трава = 83\r\n"));
    assert!(config.text.contains("  ; keep\r\nCar?*"));
    config.save("Трава", Change::Enable(false))?;
    let config = Config::load(&dir)?;
    assert!(!config.state("Трава").enabled);
    assert_eq!(config.state("Трава").priority, 89);
    assert_eq!(fs::read(crate::game::backup_path(&path))?, bytes.as_ref());
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn fresh_and_flat_profiles() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("sfrp-default-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let path = dir.join("modloader.ini");
    let config = Config::load(&dir)?;
    assert!(config.state("Trees").enabled && !path.exists());
    config.save("Trees", Change::Enable(false))?;
    let config = Config::load(&dir)?;
    assert!(!config.state("Trees").enabled);
    config.save("Trees", Change::Priority(100))?;
    assert_eq!(Config::load(&dir)?.state("Trees").priority, 100);
    fs::write(
        &path,
        "\u{feff}[Config]\nIgnoreAllMods=false\n[Priority]\nTrees=0\n",
    )?;
    Config::load(&dir)?.save("Trees", Change::Priority(1))?;
    let config = Config::load(&dir)?;
    assert!(!config.state("Trees").enabled);
    config.save("Trees", Change::Enable(true))?;
    assert_eq!(
        fs::read_to_string(&path)?,
        "\u{feff}[Config]\nIgnoreAllMods=false\n[Priority]\nTrees=1\n\n[IgnoreMods]\n"
    );
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn template_and_invalid_profiles() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("sfrp-template-{}", std::process::id()));
    fs::create_dir(&dir)?;
    fs::create_dir(dir.join(".data"))?;
    let template = dir.join(".data/modloader.ini.0");
    let path = dir.join("modloader.ini");
    let data = b"[Folder.Config]\nProfile = Test\n[Profiles.Test.Config]\n; preserve\n";
    fs::write(&template, data)?;
    let config = Config::load(&dir)?;
    assert!(!path.exists());
    config.save("Trees", Change::Enable(false))?;
    assert_eq!(fs::read(&template)?, data);
    assert!(fs::read(&path)?.starts_with(data));
    assert!(!Config::load(&dir)?.state("Trees").enabled);
    fs::write(&path, "[Config]\nIgnoreAllMods = true\n")?;
    assert!(Config::load(&dir)?
        .save("Trees", Change::Enable(true))
        .is_err());
    fs::write(&path, "[Folder.Config]\nProfile = Missing\n")?;
    assert!(Config::load(&dir).is_err());
    fs::write(&path, b"[Config]\n\x00")?;
    assert!(Config::load(&dir).is_err());
    fs::remove_dir_all(dir)?;
    Ok(())
}
