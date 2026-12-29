//! Verified packs and per-game, content-addressed undo log.
use crate::{download, game, hosts, launch};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap as Map, BTreeSet as Set},
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[derive(Deserialize, Clone)]
pub struct OptionSpec {
    pub file: String,
    pub section: String,
    pub key: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub range: Vec<serde_json::Value>,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Pack {
    pub id: String,
    pub title: String,
    pub description: String,
    pub warnings: Vec<String>,
    pub dependencies: Vec<String>,
    pub activation: Vec<String>,
    pub conflicts: Vec<String>,
    pub ini: Vec<OptionSpec>,
    disable_base: Vec<String>,
    identical_base: Vec<String>,
    files: Map<String, String>,
    size: u64,
    sha256: String,
}

pub fn catalog() -> &'static [Pack] {
    static PACKS: OnceLock<Vec<Pack>> = OnceLock::new();
    PACKS.get_or_init(|| {
        serde_json::from_str(include_str!("../assets/bonus.json"))
            .expect("Embedded BONUS catalogue")
    })
}

pub fn pack(id: &str) -> Result<&'static Pack> {
    catalog()
        .iter()
        .find(|m| m.id == id)
        .context("Неизвестный бонус")
}

// The game is 32-bit, so its system libraries live in SysWOW64.
#[cfg(windows)]
pub(crate) fn system32(name: &str) -> bool {
    std::env::var_os("SystemRoot")
        .is_none_or(|dir| Path::new(&dir).join("SysWOW64").join(name).is_file())
}

pub(crate) fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn valid_hash(h: &str) -> bool {
    h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn safe(root: &Path, name: &str) -> Result<PathBuf> {
    ensure!(
        !name.is_empty()
            && !name.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
            && !name.chars().any(char::is_control),
        "Неверный путь {name}"
    );
    let mut path = root.to_owned();
    for part in name.split('/') {
        let stem = part.split('.').next().unwrap().trim().to_ascii_uppercase();
        ensure!(
            !part.is_empty()
                && !part.ends_with([' ', '.'])
                && !matches!(
                    stem.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                )
                && !((stem.starts_with("COM") || stem.starts_with("LPT"))
                    && stem.chars().count() == 4
                    && stem.ends_with(char::is_numeric)),
            "Неверный путь {name}"
        );
        path.push(part);
        match path.symlink_metadata() {
            Ok(meta) => {
                ensure!(!meta.is_symlink(), "Ссылка в пути {name}");
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(
                        meta.file_attributes() & 0x400 == 0,
                        "Точка повторной обработки: {name}"
                    );
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(path)
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let tmp = path.with_file_name(format!(
        ".bonus-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let mut file = File::create_new(&tmp)?;
    let written = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    if let Err(e) = written.and_then(|_| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(tmp);
        return Err(e.into());
    }
    Ok(())
}

type Payload = Map<String, Vec<u8>>;

impl Pack {
    fn unpack(&self, bytes: Vec<u8>) -> Result<Payload> {
        ensure!(
            bytes.len() as u64 == self.size && hash(&bytes) == self.sha256,
            "Ошибка SHA-256 архива"
        );
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
        ensure!(zip.len() == self.files.len(), "Неполный архив");
        let mut payload = Payload::new();
        for i in 0..zip.len() {
            let mut item = zip.by_index(i)?;
            let name = item.name().to_owned();
            let digest = self.files.get(&name).context("Лишний файл в архиве")?;
            ensure!(item.enclosed_name().is_some() && item.is_file() && !item.is_symlink());
            let mut bytes = Vec::new();
            item.read_to_end(&mut bytes)?;
            ensure!(
                &hash(&bytes) == digest && payload.insert(name, bytes).is_none(),
                "Повреждённый архив"
            );
        }
        Ok(payload)
    }

    fn fetch(&self, root: &Path, home: &Path, progress: &download::Progress) -> Result<Payload> {
        // The standard build ships the chat and dialog packs, so they work offline.
        if let Some(bytes) = read(&safe(root, &format!("{DIR}/packs/{}.zip", self.id))?)? {
            if let Ok(payload) = self.unpack(bytes) {
                return Ok(payload);
            }
        }
        let name = format!("bonus/{}.zip", self.id);
        let cache = safe(home, &name)?;
        fs::create_dir_all(cache.parent().unwrap())?;
        safe(home, &format!("bonus/{}.part", self.id))?;
        let asset = download::Asset {
            url: hosts::download(&name),
            size: self.size,
            sha256: self.sha256.clone(),
        };
        download::fetch_with(
            hosts::direct,
            &asset,
            &cache,
            progress,
            &crate::install::Control::default(),
        )?;
        self.unpack(fs::read(cache)?)
    }

    pub(crate) fn paths(&self) -> impl Iterator<Item = &String> {
        // Some Lua scripts edit existing or lazily created configs outside the ZIP.
        self.files.keys().chain(&self.disable_base).chain(
            self.ini
                .iter()
                .map(|s| &s.file)
                .filter(|path| !self.files.contains_key(*path)),
        )
    }

    pub fn group(&self) -> &'static str {
        match self.id.as_str() {
            "aim" | "red" | "vehicle" | "hit" => "Прицел",
            // Shown as a choice in their own section.
            "chat" | "chatpp" | "dialogs" => "Чат и диалоги",
            "binder" | "zoom" | "compass" | "lines" => "Интерфейс",
            "camera" | "climate" | "plants" | "oldsky" | "black" => "Камера и мир",
            "r3" | "window" => "Клиент",
            _ => "Графика",
        }
    }

    fn manual(&self, root: &Path) -> bool {
        // A stock VehFuncs or a shared MixSets alone is not evidence of PROPER.
        let marker = match self.id.as_str() {
            "proper" => "EffectLoader.asi",
            "r3" => "samp.dll",
            "compass" => "radarrect.asi",
            "binder" => "moonloader/AdvancedBinder.lua",
            "vulkan" => "dxgi.dll",
            _ => self.files.keys().next().unwrap().as_str(),
        };
        safe(root, marker)
            .ok()
            .and_then(|p| fs::read(p).ok())
            .is_some_and(|b| hash(&b) == self.files[marker])
    }

    pub fn missing(&self, root: &Path, components: &[Option<PathBuf>]) -> Option<String> {
        if self.id == "oldsky" {
            return Some("Нет проверенного загрузчика TimeCycle24.asi для этой сборки".into());
        }
        let has = |p: &str| safe(root, p).is_ok_and(|p| p.is_file());
        for dep in &self.dependencies {
            let ok = match dep.as_str() {
                "MixSets.asi" => has("MixSets.asi"),
                "freetype.dll" => self.files.contains_key(dep) || has(dep),
                "CLEO" => has("CLEO.asi"),
                "IniFiles.cleo" => has("cleo/IniFiles.cleo"),
                "SA-MP" => has("samp.dll"),
                #[cfg(windows)]
                "VC++ 2015 x86" if !system32("msvcp140.dll") => {
                    return Some("Установите Microsoft Visual C++ 2015–2022 x86".into());
                }
                #[cfg(windows)]
                "d3dx9_43 x86" if !system32("d3dx9_43.dll") => {
                    return Some("Установите DirectX End-User Runtime (June 2010)".into());
                }
                "SAMemory" => has("moonloader/lib/SAMemory/init.lua"),
                "samp.events" => has("moonloader/lib/samp/events.lua"),
                "ImGui" => has("moonloader/lib/imgui.lua") && has("moonloader/lib/MoonImGui.dll"),
                "hooks" | "rkeys" | "vkeys" | "encoding" | "fAwesome6" => {
                    has(&format!("moonloader/lib/{dep}.lua"))
                }
                // LuaJIT/MoonLoader builtins and external system runtimes are listed in the UI.
                _ => game::COMPONENTS
                    .iter()
                    .position(|(name, _)| name == dep)
                    .is_none_or(|i| components[i].is_some()),
            };
            if !ok {
                return Some(format!("Нужен компонент {dep}"));
            }
        }
        None
    }
}

const DIR: &str = ".sfrp-bonus";
const STATE: &str = ".sfrp-bonus/state.json";
const LOG: &str = ".sfrp-bonus/pending.json";

type Snapshot = Option<String>;

#[derive(Serialize, Deserialize, Clone)]
struct Layer {
    owner: String,
    digest: Snapshot,
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct State {
    generation: u64,
    active: Set<String>,
    // Layer zero is the pre-launcher file, including absence.
    layers: Map<String, Vec<Layer>>,
    #[serde(default)]
    created_dirs: Set<String>,
    #[serde(skip)]
    manual: Set<String>,
}

#[derive(Serialize, Deserialize)]
struct Change {
    before: Snapshot,
    after: Snapshot,
}
#[derive(Serialize, Deserialize)]
struct Journal {
    generation: u64,
    changes: Map<String, Change>,
    #[serde(default)]
    dirs: Set<String>,
}

fn prune(root: &Path, dirs: &Set<String>) -> Result<()> {
    // Never remove a populated directory, even if a script created new files.
    for dir in dirs.iter().rev() {
        let prefix = format!("{dir}/");
        ensure!(
            catalog()
                .iter()
                .any(|m| m.paths().any(|p| p.starts_with(&prefix))),
            "Неизвестная папка бонуса"
        );
        let _ = fs::remove_dir(safe(root, dir)?);
    }
    Ok(())
}

fn blob(root: &Path, digest: &str) -> Result<PathBuf> {
    ensure!(valid_hash(digest), "Неверный хеш копии");
    safe(root, &format!("{DIR}/objects/{digest}"))
}

fn backup(root: &Path, data: &[u8]) -> Result<String> {
    let digest = hash(data);
    let path = blob(root, &digest)?;
    if !path.try_exists()? {
        atomic(&path, data)?;
    }
    ensure!(
        hash(&fs::read(path)?) == digest,
        "Повреждена резервная копия"
    );
    Ok(digest)
}

fn restore(root: &Path, name: &str, digest: &Snapshot, source: Option<&Vec<u8>>) -> Result<()> {
    let dest = safe(root, name)?;
    if let Some(h) = digest {
        let stored;
        let data = if let Some(bytes) = source {
            bytes
        } else {
            stored = fs::read(blob(root, h)?)?;
            &stored
        };
        ensure!(hash(data) == *h, "Повреждена копия {name}");
        atomic(&dest, data)?;
    } else if dest.try_exists()? {
        fs::remove_file(dest)?;
    }
    Ok(())
}

fn allowed(name: &str) -> bool {
    catalog().iter().any(|m| m.paths().any(|p| p == name))
}

fn keep(root: &Path, name: &str, data: &[u8]) -> Result<()> {
    let path = safe(root, &format!("{DIR}/changed/{}/{name}", &hash(data)[..16]))?;
    if !path.try_exists()? {
        atomic(&path, data)?;
    }
    ensure!(fs::read(path)? == data);
    Ok(())
}

pub fn closed(root: &Path) -> Result<()> {
    ensure!(
        launch::Game::running(root)?.is_none(),
        "Сначала закройте игру"
    );
    Ok(())
}

fn lock(root: &Path) -> Result<File> {
    let path = safe(root, ".sfrp-bonus/lock")?;
    fs::create_dir_all(path.parent().unwrap())?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    lock.try_lock().context("Бонусы уже изменяются")?;
    Ok(lock)
}

// An INI edit is a single atomic replacement. Its original is already in
// the layer history. Never create .bak files alongside temporary pack files.
pub fn begin_edit(root: &Path, name: &str) -> Result<File> {
    let guard = lock(root)?;
    closed(root)?;
    ensure!(
        !safe(root, LOG)?.try_exists()?,
        "Сначала восстановите бонусы"
    );
    let state = State::load(root)?;
    ensure!(
        state.layers.contains_key(name),
        "Откройте настройки бонуса заново"
    );
    let path = safe(root, name)?;
    if let Some(data) = read(&path)? {
        backup(root, &data)?;
    }
    Ok(guard)
}

pub fn recover(root: &Path) -> Result<()> {
    if root.as_os_str().is_empty() || !safe(root, LOG)?.try_exists()? {
        return Ok(());
    }
    let _lock = lock(root)?;
    closed(root)?;
    rollback(root)
}

pub fn scan_or_recover(root: &Path) -> Result<State> {
    recover(root)?;
    State::scan(root)
}

fn rollback(root: &Path) -> Result<()> {
    let log = safe(root, LOG)?;
    let Some(bytes) = read(&log)? else {
        return Ok(());
    };
    let journal: Journal = serde_json::from_slice(&bytes)?;
    let generation = State::load(root)?.generation;
    if journal.generation == generation {
        for (name, change) in journal.changes {
            ensure!(allowed(&name), "Неизвестный путь в журнале");
            let current = read(&safe(root, &name)?)?;
            let digest = current.as_deref().map(hash);
            if digest == change.before {
                continue;
            }
            if digest != change.after {
                if let Some(data) = current {
                    keep(root, &name, &data)?;
                }
            }
            restore(root, &name, &change.before, None)?;
        }
    } else {
        ensure!(
            generation.checked_sub(1) == Some(journal.generation),
            "Неверная версия журнала"
        );
    }
    prune(root, &journal.dirs)?;
    fs::remove_file(log)?;
    Ok(())
}

impl State {
    fn load(root: &Path) -> Result<Self> {
        let Some(bytes) = read(&safe(root, STATE)?)? else {
            return Ok(Self::default());
        };
        let state: Self = serde_json::from_slice(&bytes)?;
        for (name, layers) in &state.layers {
            ensure!(
                allowed(name) && layers.len() >= 2 && layers[0].owner.is_empty(),
                "Повреждена история бонусов"
            );
            for l in &layers[1..] {
                ensure!(
                    state.active.contains(&l.owner) && pack(&l.owner)?.paths().any(|p| p == name),
                    "Неизвестный файл бонуса"
                );
            }
        }
        for id in &state.active {
            // Newer catalogues may also switch off stock mods, which have no layer yet.
            for name in pack(id)?.files.keys() {
                ensure!(
                    state
                        .layers
                        .get(name)
                        .is_some_and(|ls| ls.iter().any(|l| l.owner == *id)),
                    "Нет копии {name}"
                );
            }
        }
        Ok(state)
    }

    pub fn scan(root: &Path) -> Result<Self> {
        if root.as_os_str().is_empty() {
            return Ok(Self::default());
        }
        ensure!(
            !safe(root, LOG)?.try_exists()?,
            "Нужно восстановить файлы. Закройте игру и откройте настройки заново"
        );
        let mut state = Self::load(root)?;
        for m in catalog() {
            if !state.active.contains(&m.id) && m.manual(root) {
                state.manual.insert(m.id.clone());
            }
        }
        Ok(state)
    }

    pub fn managed(&self, id: &str) -> bool {
        self.active.contains(id)
    }

    pub fn expected(&self, name: &str) -> Option<&Option<String>> {
        Some(&self.layers.get(name)?.last()?.digest)
    }

    pub fn owner(&self, name: &str) -> Option<&str> {
        let (_, layers) = self.layers.iter().find(|(path, _)| {
            path.rsplit('/')
                .next()
                .is_some_and(|p| p.eq_ignore_ascii_case(name))
        })?;
        let top = layers.last()?;
        top.digest.as_ref().map(|_| top.owner.as_str())
    }

    pub fn enabled(&self, id: &str) -> bool {
        self.active.contains(id) || self.manual.contains(id)
    }
    pub fn unmanaged(&self, m: &Pack) -> Option<String> {
        if self.manual.contains(&m.id) {
            return Some("Установлено вручную. Для управления верните исходные файлы".into());
        }
        m.conflicts
            .iter()
            .find(|id| self.manual.contains(*id))
            .map(|id| format!("Сначала удалите вручную «{}»", pack(id).unwrap().title))
    }
    pub fn conflicts(&self, m: &Pack) -> Vec<String> {
        m.conflicts
            .iter()
            .filter(|id| self.enabled(id))
            .cloned()
            .collect()
    }
    pub fn parameters(&self, root: &Path) -> Map<String, Vec<crate::ini::Parameter>> {
        let mut out = Map::new();
        for m in catalog().iter().filter(|m| self.active.contains(&m.id)) {
            let mut options = Vec::new();
            for spec in &m.ini {
                if let Some(option) = crate::ini::bonus(root, spec) {
                    options.push(option);
                }
            }
            for file in m.ini.iter().map(|s| &s.file).collect::<Set<_>>() {
                if let Ok(path) = safe(root, file) {
                    if safe(root, &format!("{file}.sfrp.bak")).is_err() {
                        continue;
                    }
                    options.extend(
                        crate::ini::read(&path)
                            .into_iter()
                            .filter(|p| matches!(p.value, crate::ini::Value::Color(_)))
                            .map(|mut p| {
                                p.bonus_root = Some(root.to_owned());
                                p
                            }),
                    );
                }
            }
            out.insert(m.id.clone(), options);
        }
        out
    }

    pub fn owns(&self, root: &Path, p: &Path) -> bool {
        p.strip_prefix(root).is_ok_and(|rel| {
            let key = rel
                .to_string_lossy()
                .replace('\\', "/")
                .to_ascii_lowercase();
            let key = key.trim_end_matches(".disabled");
            let folder = format!("{key}/");
            self.layers
                .keys()
                .any(|s| s.eq_ignore_ascii_case(key) || s.to_ascii_lowercase().starts_with(&folder))
        })
    }

    fn plan(
        &mut self,
        root: &Path,
        remove: &[String],
        add: Option<&Pack>,
        payload: &Payload,
    ) -> Result<Journal> {
        let mut affected = Set::new();
        for id in remove {
            ensure!(self.active.remove(id), "Бонус уже выключен");
            affected.extend(pack(id)?.paths().cloned());
        }
        if let Some(m) = add {
            ensure!(self.active.insert(m.id.clone()), "Бонус уже включён");
            affected.extend(m.paths().cloned());
        }
        let mut journal = Journal {
            generation: self.generation,
            changes: Map::new(),
            dirs: self.created_dirs.clone(),
        };
        for name in affected {
            let data = read(&safe(root, &name)?)?;
            if data.is_none() {
                for (i, _) in name.match_indices('/') {
                    let dir = &name[..i];
                    if !self.created_dirs.contains(dir) && !safe(root, dir)?.try_exists()? {
                        self.created_dirs.insert(dir.into());
                        journal.dirs.insert(dir.into());
                    }
                }
            }
            let before = data.as_deref().map(|b| backup(root, b)).transpose()?;
            let stack = self.layers.entry(name.clone()).or_insert_with(|| {
                vec![Layer {
                    owner: String::new(),
                    digest: before.clone(),
                }]
            });
            let top = stack.last_mut().unwrap();
            if top.digest != before {
                if let Some(bytes) = &data {
                    keep(root, &name, bytes)?;
                }
                top.digest = before.clone();
            }
            stack.retain(|l| !remove.contains(&l.owner));
            if let Some(m) = add.filter(|m| m.paths().any(|p| p == &name)) {
                // Shared stock components can already contain player settings.
                let digest = if m.disable_base.contains(&name) {
                    None
                } else if !m.files.contains_key(&name)
                    || (m.identical_base.contains(&name) && before.is_some())
                {
                    stack.last().unwrap().digest.clone()
                } else {
                    m.files.get(&name).cloned()
                };
                stack.push(Layer {
                    owner: m.id.clone(),
                    digest,
                });
            }
            let after = stack.last().unwrap().digest.clone();
            if stack.len() == 1 {
                self.layers.remove(&name);
            }
            if before != after {
                if let Some(h) = &after {
                    if let Some(bytes) = payload.get(&name) {
                        ensure!(&hash(bytes) == h);
                    } else {
                        ensure!(
                            &hash(&fs::read(blob(root, h)?)?) == h,
                            "Повреждена копия {name}"
                        );
                    }
                }
                journal.changes.insert(name, Change { before, after });
            }
        }
        self.created_dirs.retain(|dir| {
            let prefix = format!("{dir}/");
            self.layers.keys().any(|s| s.starts_with(&prefix))
        });
        self.generation = self.generation.checked_add(1).context("Неверная версия")?;
        Ok(journal)
    }

    fn commit(&self, root: &Path, journal: Journal, payload: &Payload) -> Result<()> {
        self.apply(root, &journal, payload, true)?;
        prune(root, &journal.dirs)?;
        fs::remove_file(safe(root, LOG)?)?;
        Ok(())
    }

    fn apply(&self, root: &Path, journal: &Journal, payload: &Payload, commit: bool) -> Result<()> {
        let log = safe(root, LOG)?;
        atomic(&log, &serde_json::to_vec(journal)?)?;
        let write = || -> Result<()> {
            for (name, change) in &journal.changes {
                ensure!(
                    read(&safe(root, name)?)?.as_deref().map(hash) == change.before,
                    "Файл {name} изменился"
                );
                restore(root, name, &change.after, payload.get(name))?;
            }
            if commit {
                atomic(&safe(root, STATE)?, &serde_json::to_vec(self)?)?;
            }
            Ok(())
        };
        if let Err(e) = write() {
            rollback(root).context("Повторите восстановление при следующем запуске")?;
            return Err(e);
        }
        Ok(())
    }
}

// Leave the normal rollback journal uncommitted until a stable window appears.
// Holding the edit lock prevents a concurrent scan from undoing the trial.
#[cfg(windows)]
pub struct WindowTrial {
    _guard: File,
    state: State,
}

#[cfg(windows)]
impl WindowTrial {
    pub fn state(&self) -> &State {
        &self.state
    }
    pub fn begin(root: &Path) -> Result<Option<Self>> {
        let mut state = State::scan(root)?;
        if !state.managed("window") {
            return Ok(None);
        }
        let guard = lock(root)?;
        closed(root)?;
        state = State::scan(root)?;
        let payload = Payload::new();
        let journal = state.plan(root, &["window".into()], None, &payload)?;
        state.apply(root, &journal, &payload, false)?;
        Ok(Some(Self {
            _guard: guard,
            state,
        }))
    }

    pub fn finish(self, root: &Path, success: bool) -> Result<()> {
        if success {
            atomic(&safe(root, STATE)?, &serde_json::to_vec(&self.state)?)?;
            fs::remove_file(safe(root, LOG)?)?;
        } else {
            closed(root)?;
            rollback(root)?;
        }
        Ok(())
    }
}

pub fn switch(
    root: &Path,
    home: &Path,
    id: &str,
    enable: bool,
    confirmed: Vec<String>,
    progress: &download::Progress,
) -> Result<()> {
    closed(root)?;
    recover(root)?;
    game::check(root)?;
    let m = pack(id)?;
    if enable {
        if let Some(reason) = m.missing(root, &game::Files::scan(root).components) {
            bail!("{reason}");
        }
    }
    let payload = if enable {
        m.fetch(root, home, progress)?
    } else {
        Payload::new()
    };
    let _lock = lock(root)?;
    closed(root)?;
    rollback(root)?;
    let mut state = State::scan(root)?;
    ensure!(state.enabled(id) != enable, "Состояние уже изменилось");
    if let Some(reason) = state.unmanaged(m) {
        bail!("{reason}");
    }
    let (remove, add) = if enable {
        ensure!(
            state.conflicts(m) == confirmed,
            "Изменились конфликты. Откройте настройки заново"
        );
        if let Some(reason) = m.missing(root, &game::Files::scan(root).components) {
            bail!("{reason}");
        }
        (confirmed, Some(m))
    } else {
        (vec![id.to_owned()], None)
    };
    progress("Сохраняем исходные файлы", 0.8);
    let journal = state.plan(root, &remove, add, &payload)?;
    closed(root)?;
    progress("Применяем изменения", 0.95);
    state.commit(root, journal, &payload)
}

pub fn verify_client(root: &Path) -> Result<bool> {
    ensure!(
        !safe(root, LOG)?.try_exists()?,
        "Восстановите бонусы перед запуском"
    );
    let r3 = pack("r3")?;
    let state = State::load(root)?;
    let matches = |name: &str| -> Result<bool> {
        Ok(read(&safe(root, name)?)?.is_some_and(|b| hash(&b) == r3.files[name]))
    };
    let client = matches("samp.dll")?;
    let funcs = matches("SAMPFUNCS.asi")?;
    if client || funcs || state.enabled("r3") {
        ensure!(
            client && funcs && !safe(root, "Screenshot.asi")?.try_exists()?,
            "Для R3 нужны парные samp.dll и SAMPFUNCS.asi и отключённый Screenshot.asi"
        );
    }
    for id in state.active {
        for name in &pack(&id)?.disable_base {
            ensure!(
                !safe(root, name)?.try_exists()?,
                "Отключите {name} перед запуском"
            );
        }
    }
    Ok(client)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(name: &str) -> Result<PathBuf> {
        let path = std::env::temp_dir().join(format!("bonus-{name}-{}", std::process::id()));
        fs::create_dir(&path)?;
        fs::write(path.join("gta_sa.exe"), b"game")?;
        fs::write(path.join("samp.dll"), b"client")?;
        fs::write(path.join("MixSets.ini"), b"original")?;
        Ok(path)
    }

    #[test]
    fn catalogue_and_paths() -> Result<()> {
        assert_eq!(catalog().len(), 23);
        assert_eq!(catalog().iter().map(|m| m.ini.len()).sum::<usize>(), 24);
        let mut ids = Set::new();
        let root = fixture("paths")?;
        for m in catalog() {
            assert!(ids.insert(&m.id) && valid_hash(&m.sha256) && m.size > 0);
            assert!(m.files.values().all(|s| valid_hash(s)));
            for path in m.paths().chain(m.ini.iter().map(|i| &i.file)) {
                safe(&root, path)?;
            }
            for id in &m.conflicts {
                assert!(pack(id)?.conflicts.contains(&m.id));
            }
        }
        for path in [
            "../file",
            "x/../z",
            "/absolute",
            "C:/test",
            r"x\y",
            "con.txt",
            "a:stream",
            "a./file",
            "x//y",
            "a/./b",
        ] {
            assert!(safe(&root, path).is_err(), "{path}");
        }
        assert!(!pack("vulkan")?.files.keys().any(|s| s.contains("memory")));
        assert!(pack("oldsky")?.missing(&root, &[]).is_some());
        fs::remove_dir_all(root)?;
        Ok(())
    }

    fn apply(root: &Path, s: &mut State, id: &str, remove: &[&str]) -> Result<()> {
        let payload = if id.is_empty() {
            Payload::new()
        } else {
            Map::from([("MixSets.ini".into(), id.as_bytes().to_vec())])
        };
        let spec = if id.is_empty() {
            None
        } else {
            let mut m = pack(id)?.clone();
            m.files.insert("MixSets.ini".into(), hash(id.as_bytes()));
            Some(m)
        };
        let j = s.plan(
            root,
            &remove.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            spec.as_ref(),
            &payload,
        )?;
        s.commit(root, j, &payload)
    }

    #[cfg(windows)]
    #[test]
    fn window_trial_restores_edited_files_even_after_interruption() -> Result<()> {
        let root = fixture("window")?;
        let mut spec = pack("window")?.clone();
        let mut payload = Payload::new();
        for (name, digest) in &mut spec.files {
            *digest = hash(b"pack");
            payload.insert(name.clone(), b"pack".to_vec());
        }
        let mut state = State::default();
        let journal = state.plan(&root, &[], Some(&spec), &payload)?;
        state.commit(&root, journal, &payload)?;
        let ini = root.join("III.VC.SA.WindowedMode.ini");
        fs::write(&ini, b"custom")?;
        for interrupted in [false, true] {
            let trial = WindowTrial::begin(&root)?.unwrap();
            assert!(!ini.exists());
            if interrupted {
                drop(trial);
                recover(&root)?;
            } else {
                trial.finish(&root, false)?;
            }
            assert_eq!(fs::read(&ini)?, b"custom");
            assert!(State::scan(&root)?.managed("window"));
        }
        WindowTrial::begin(&root)?.unwrap().finish(&root, true)?;
        assert!(!State::scan(&root)?.managed("window") && !ini.exists());
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn overlap_both_orders_and_user_edits() -> Result<()> {
        let root = fixture("overlap")?;
        let ini = root.join("MixSets.ini");
        for first in ["fps", "shadow"] {
            let mut s = State::load(&root)?;
            apply(&root, &mut s, "fps", &[])?;
            fs::write(&ini, "edited")?;
            apply(&root, &mut s, "shadow", &[])?;
            assert_eq!(fs::read(&ini)?, b"shadow");
            apply(&root, &mut s, "", &[first])?;
            let (last, text) = if first == "fps" {
                ("shadow", "shadow")
            } else {
                ("fps", "edited")
            };
            assert_eq!(fs::read_to_string(&ini)?, text);
            apply(&root, &mut s, "", &[last])?;
            assert_eq!(fs::read(&ini)?, b"original");
            assert_eq!(
                fs::read(root.join(format!(
                    "{DIR}/changed/{}/MixSets.ini",
                    &hash(b"edited")[..16]
                )))?,
                b"edited"
            );
        }
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn conflict_and_interruption() -> Result<()> {
        let root = fixture("crash")?;
        fs::write(root.join("skygfx.asi"), b"sky")?;
        let mut s = State::default();
        apply(&root, &mut s, "fps", &[])?;
        assert!(!root.join("skygfx.asi").exists());
        assert_eq!(s.conflicts(pack("shadow")?), ["fps"]);
        let mut pending = s.clone();
        let j = pending.plan(&root, &["fps".into()], None, &Payload::new())?;
        atomic(&root.join(LOG), &serde_json::to_vec(&j)?)?;
        let (name, change) = j.changes.first_key_value().unwrap();
        restore(&root, name, &change.after, None)?;
        recover(&root)?;
        assert_eq!(fs::read(root.join("MixSets.ini"))?, b"fps");
        apply(&root, &mut s, "shadow", &["fps"])?;
        assert_eq!(fs::read(root.join("skygfx.asi"))?, b"sky");
        apply(&root, &mut s, "", &["shadow"])?;
        assert_eq!(fs::read(root.join("MixSets.ini"))?, b"original");
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn committed_journal_does_not_undo_a_completed_switch() -> Result<()> {
        let root = fixture("commit")?;
        let mut state = State::default();
        apply(&root, &mut state, "fps", &[])?;
        let j = state.plan(&root, &["fps".into()], None, &Payload::new())?;
        let stale = serde_json::to_vec(&j)?;
        state.commit(&root, j, &Payload::new())?;
        atomic(&root.join(LOG), &stale)?;
        recover(&root)?;
        assert_eq!(fs::read(root.join("MixSets.ini"))?, b"original");
        assert!(!root.join(LOG).exists());
        fs::remove_dir_all(root)?;
        Ok(())
    }

    /// Not a check: run by the maintainer to switch on the packs a new build ships enabled.
    #[test]
    #[ignore = "maintainer tool, needs BUILD_DIR"]
    fn enable_defaults() -> Result<()> {
        let root = PathBuf::from(std::env::var_os("BUILD_DIR").context("BUILD_DIR")?);
        let home = root.join(DIR);
        for id in ["window", "dialogs", "chat"] {
            if !State::scan(&root)?.enabled(id) {
                let state = State::scan(&root)?;
                let conflicts = state.conflicts(pack(id)?);
                switch(&root, &home, id, true, conflicts, &|_, _| {})?;
            }
        }
        let state = State::scan(&root)?;
        assert!(["window", "dialogs", "chat"]
            .iter()
            .all(|id| state.active.contains(*id)));
        assert!(!verify_client(&root)?);
        Ok(())
    }

    #[test]
    #[ignore = "requires local work/game.zip and dist/bonus"]
    fn local_packs() -> Result<()> {
        let home = fixture("local")?;
        let root = home.join("game");
        fs::create_dir(&root)?;
        let mut gamezip = zip::ZipArchive::new(File::open("work/game.zip")?)?;
        for i in 0..gamezip.len() {
            let mut item = gamezip.by_index(i)?;
            if !item.is_file() {
                continue;
            }
            let path = safe(&root, item.name())?;
            fs::create_dir_all(path.parent().unwrap())?;
            std::io::copy(&mut item, &mut File::create_new(path)?)?;
        }
        let profile = game::Profile {
            folder: root.clone(),
            standard: true,
            ..Default::default()
        };
        let progress = |_: &str, _: f32| {};
        profile.verify(&progress)?;
        // The build ships with some packs switched on.
        for id in State::scan(&root)?.active {
            switch(&root, &home, &id, false, vec![], &progress)?;
        }
        assert!(root.join("chat_on_t.asi").is_file());
        fs::create_dir(home.join("bonus"))?;
        for m in catalog() {
            println!("Testing {}", m.id);
            let file = format!("bonus/{}.zip", m.id);
            fs::copy(Path::new("dist").join(&file), home.join(&file))?;
            let payload = m.unpack(fs::read(home.join(&file))?)?;
            if m.id == "fps" {
                let ini = root.join("MixSets.ini");
                let original = fs::read(&ini)?;
                fs::write(&ini, &payload["MixSets.ini"])?;
                let manual = State::scan(&root)?;
                assert!(manual.enabled("fps") && manual.unmanaged(pack("proper")?).is_some());
                assert!(switch(&root, &home, "fps", false, vec![], &progress).is_err());
                fs::write(ini, original)?;
            }
            if m.id == "oldsky" {
                assert!(switch(&root, &home, &m.id, true, vec![], &progress).is_err());
                continue;
            }
            let before = m
                .paths()
                .map(|n| Ok((n, read(&root.join(n))?)))
                .collect::<Result<Vec<_>>>()?;
            switch(&root, &home, &m.id, true, vec![], &progress)?;
            profile.verify(&progress)?;
            for (path, b) in &payload {
                assert_eq!(hash(&fs::read(root.join(path))?), hash(b), "{path}");
            }
            for name in &m.disable_base {
                assert!(!root.join(name).exists());
            }
            let mut params = State::scan(&root)?.parameters(&root);
            let options = params.get_mut(&m.id).unwrap();
            assert!(options.len() >= m.ini.len(), "{}", m.id);
            if m.id == "reshade" {
                assert!(options
                    .iter()
                    .any(|p| matches!(p.value, crate::ini::Value::Color(_))));
            }
            for p in options {
                if p.commented {
                    p.activate()?;
                }
                match &mut p.value {
                    crate::ini::Value::Flag(v) => *v = !*v,
                    crate::ini::Value::Number(_) => {
                        p.value = crate::ini::Value::Number(p.number().unwrap().min)
                    }
                    crate::ini::Value::Color(c) => c[0] ^= 1,
                }
                p.save()?;
            }
            if m.id == "r3" {
                fs::write(root.join("SAMPFUNCS.asi"), b"wrong")?;
                assert!(profile.verify(&progress).is_err());
            }
            switch(&root, &home, &m.id, false, vec![], &progress)?;
            for (n, orig) in before {
                assert!(read(&root.join(n))? == orig, "{n}");
            }
            profile.verify(&progress)?;
        }
        assert!(!root.join("modloader/ReFX").exists());
        assert!(!root.join("modloader/ModPack").exists());
        fs::remove_dir_all(home)?;
        Ok(())
    }
}
