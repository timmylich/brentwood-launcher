use anyhow::{ensure, Context, Result};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

struct Setting {
    file: &'static str,
    section: &'static str,
    key: &'static str,
    label: &'static str,
    number: Option<Number>,
}

#[derive(Clone, Copy)]
pub struct Number {
    pub min: f64,
    pub max: f64,
    pub decimals: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Flag(bool),
    Number(f64),
    Color([u8; 4]),
}

macro_rules! settings {
    (@number) => { None };
    (@number $min:literal, $max:literal, $decimals:literal) => {
        Some(Number { min: $min, max: $max, decimals: $decimals })
    };
    ($($file:literal => { $($section:literal, $key:literal => $label:literal $(, [$min:literal, $max:literal, $decimals:literal])?),+ }),+ $(,)?) => {
        &[$($(Setting {file: $file, section: $section, key: $key, label: $label,
            number: settings!(@number $($min, $max, $decimals)?)
        }),+),+]
    };
}

const SETTINGS: &[Setting] = settings! {
    "III.VC.SA.WindowedMode.ini" => {
        "MAIN", "ShowBorder" => "Рамка окна игры"
    },
    "GTASA.WidescreenFix.ini" => {
        "MISC", "AllowAltTabbingWithoutPausing" => "Не ставить игру на паузу при Alt+Tab в окне",
        "MISC", "SmartCutsceneBorders" => "Подстраивать полосы в роликах под экран",
        "MAIN", "HudWidthScale" => "Ширина интерфейса (0 — авто)", [0., 2., 2],
        "MAIN", "HudHeightScale" => "Высота интерфейса (0 — авто)", [0., 2., 2],
        "MAIN", "RadarWidthScale" => "Ширина радара (0 — авто)", [0., 2., 2],
        "MAIN", "RadarHeightScale" => "Высота радара (0 — авто)", [0., 2., 2],
        "MAIN", "SubtitlesScale" => "Размер субтитров (0 — авто)", [0., 2., 2]
    },
    "SilentPatchSA.ini" => {
        "SilentPatch", "SkipIntroSplashes" => "Пропускать заставки при запуске",
        "SilentPatch", "ColouredZoneNames" => "Цветные названия районов"
    },
    "SA.GPS.CONF.ini" => {
        "Extras", "Enable distance display" => "Расстояние до цели",
        "Navigation Config", "Respect direction of traffic" => "Учитывать направление движения",
        "Navigation Config", "Enable navigation on bicycles" => "Навигация на велосипеде",
        "Navigation Config", "Enable navigation on boats" => "Навигация на воде",
        "Navigation Config", "Enable navigation for moving targets" => "Маршрут к движущейся цели",
        "Navigation Config", "Navigation line width" => "Толщина линии маршрута", [0.1, 10., 1],
        "Navigation Config", "Navigation line removal proximity" => "Радиус прибытия к цели, м", [1., 100., 1]
    },
    "GameTweaker.ini" => {
        "settings", "noradio" => "Отключить радио",
        "settings", "vehiclenames" => "Показывать названия машин",
        "settings", "areanames" => "Показывать названия районов"
    },
    "SALodLights.ini" => {
        "LodLights", "RenderLodLights" => "Огни вдали",
        "LodLights", "MaxNumberOfLodLights" => "Максимум дальних огней", [1., 5000., 0],
        "LodLights", "CoronaRadiusMultiplier" => "Множитель радиуса свечения", [0.01, 3., 2],
        "LodLights", "SlightlyIncreaseRadiusWithDistance" => "Увеличивать радиус огней с расстоянием",
        "StaticShadows", "RenderStaticShadowsForLODs" => "Статические тени дальних объектов",
        "StaticShadows", "StaticShadowsIntensity" => "Интенсивность теней", [0., 1., 2],
        "StaticShadows", "StaticShadowsDrawDistance" => "Дальность теней", [10., 1000., 1],
        "SearchLights", "RenderSearchlightEffects" => "Лучи прожекторов",
        "SearchLights", "RenderOnlyDuringFoggyWeather" => "Прожекторы только в тумане",
        "SearchLights", "SmoothEffect" => "Сглаживание лучей",
        "SearchLights", "SearchlightEffectVisibilityFactor" => "Яркость лучей прожекторов", [0., 1., 2],
        "DrawDistanceChanger", "Enable" => "Изменять дальность прорисовки",
        "DrawDistanceChanger", "MinDrawDistanceOnTheGround" => "Минимальная дальность на земле", [100., 1000., 1],
        "DrawDistanceChanger", "StaticSunSize" => "Размер солнца", [1., 100., 1],
        "AdaptiveDrawDistance", "Enable" => "Подстраивать дальность под FPS (нужен DrawDistanceChanger)",
        "Misc", "FestiveLights" => "Праздничные огни"
    },
    "RealSkybox.SA.ini" => {
        "Game tweaks", "NoLowClouds" => "Скрыть низкие облака",
        "Game tweaks", "NoHorizonClouds" => "Скрыть облака на горизонте",
        "Game tweaks", "NoVolumetricClouds" => "Скрыть объёмные облака"
    },
    "StarrySkies.ini" => {
        "Preferences", "DisableStars" => "Скрыть звёзды",
        "Preferences", "StarsStartHour" => "Появление звёзд, час", [0., 23., 0],
        "Preferences", "StarsLastHour" => "Исчезновение звёзд, час", [0., 23., 0],
        "Preferences", "BiggestStarsSize" => "Размер крупных звёзд", [0.01, 5., 2],
        "Preferences", "MiddleStarsSize" => "Размер средних звёзд", [0.01, 5., 2],
        "Preferences", "SmallestStarsSize" => "Размер мелких звёзд", [0.01, 5., 2]
    },
    "colormod.ini" => {
        "BLOOM", "Enable" => "Свечение ярких объектов"
    },
    "reffix.ini" => {
        "RefFix", "ForceReflections" => "Принудительные отражения"
    },
};

// Keep borrowed value slices so writes can splice just the numbers, even in legacy files.
type Key = (String, String);
struct Entry<'a> {
    section: String,
    key: String,
    token: &'a str,
}
type Entries<'a> = BTreeMap<Key, Option<Entry<'a>>>;

fn entries(bytes: &[u8]) -> Entries<'_> {
    let mut result = Entries::new();
    if bytes.contains(&0) {
        return result;
    }
    let name = |s: &[u8]| match std::str::from_utf8(s.trim_ascii()) {
        Ok(s) => s.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1251
            .decode(s.trim_ascii())
            .0
            .into_owned(),
    };
    let mut section = String::new();
    for raw in bytes
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(bytes)
        .split(|&b| b == b'\n')
    {
        let line = raw.trim_ascii();
        if line.starts_with(b"[") {
            let Some(end) = line.iter().position(|&b| b == b']') else {
                break;
            };
            section = name(&line[1..end]);
            continue;
        }
        if matches!(line.first(), Some(b';' | b'#' | b'/')) {
            continue;
        }
        let Some(eq) = line.iter().position(|&b| b == b'=') else {
            continue;
        };
        let key = name(&line[..eq]);
        let rhs = line[eq + 1..].trim_ascii();
        let end = rhs
            .iter()
            .position(|&b| matches!(b, b';' | b'#' | b'/'))
            .unwrap_or(rhs.len());
        let id = (section.to_ascii_lowercase(), key.to_ascii_lowercase());
        let valid = !rhs[end..].starts_with(b"/") || rhs[end..].starts_with(b"//");
        let entry = std::str::from_utf8(rhs[..end].trim_ascii_end())
            .ok()
            .filter(|_| valid)
            .map(|token| Entry {
                section: section.clone(),
                key,
                token,
            });
        // A duplicate key is ambiguous, even when only one occurrence is valid.
        result.entry(id).and_modify(|v| *v = None).or_insert(entry);
    }
    result
}

fn tokens<'a>(doc: &Entries<'a>, keys: &[Key]) -> Option<Vec<&'a str>> {
    let mut values = Vec::new();
    for key in keys {
        let token = doc.get(key)?.as_ref()?.token;
        if keys.len() > 1 {
            values.push(token);
        } else if token.contains(',') {
            values.extend(token.split(',').map(str::trim_ascii));
        } else {
            values.extend(token.split_ascii_whitespace());
        }
    }
    Some(values)
}

#[derive(Clone, Copy)]
enum Format {
    Flag,
    Number(Number),
    Color { unit: bool, alpha: bool },
}

fn decimal(s: &str, fraction: bool) -> Option<f64> {
    s.bytes()
        .all(|b| b.is_ascii_digit() || (fraction && b == b'.'))
        .then(|| s.parse().ok())
        .flatten()
}

impl Format {
    fn parse(self, values: &[&str]) -> Option<Value> {
        match (self, values) {
            (Self::Flag, ["1" | "true"]) => Some(Value::Flag(true)),
            (Self::Flag, ["0" | "false"]) => Some(Value::Flag(false)),
            (Self::Number(bounds), [s]) => {
                let n = if bounds.min < 0. && *s == "-1" {
                    -1.
                } else {
                    decimal(s, bounds.decimals > 0)?
                };
                (bounds.min..=bounds.max)
                    .contains(&n)
                    .then_some(Value::Number(n))
            }
            (Self::Color { unit, alpha }, v) if v.len() == 3 + usize::from(alpha) => {
                let mut rgba = [255; 4];
                for (out, token) in rgba.iter_mut().zip(v) {
                    let n = decimal(token, true)?;
                    if n > if unit { 1. } else { 255. } || (!unit && n.fract() != 0.) {
                        return None;
                    }
                    *out = if unit {
                        (n * 255.).round() as u8
                    } else {
                        n as u8
                    };
                }
                Some(Value::Color(rgba))
            }
            _ => None,
        }
    }
}

// Match whole channel families within one section, regardless of line order.
fn channels(doc: &Entries<'_>, (section, key): &Key) -> Option<Vec<Key>> {
    let (prefix, suffixes) = if let Some(prefix) = key.strip_suffix("red") {
        (prefix, ["red", "green", "blue"])
    } else {
        (key.strip_suffix('r')?, ["r", "g", "b"])
    };
    if matches!(
        prefix.trim_end_matches([' ', '_', '-']),
        "gamma" | "contrast" | "brightness"
    ) {
        return None;
    }
    let mut keys = Vec::new();
    for suffix in suffixes.into_iter().chain(["a", "alpha", "opacity"]) {
        let id = (section.clone(), format!("{prefix}{suffix}"));
        if doc.contains_key(&id) {
            keys.push(id);
        } else if keys.len() < 3 {
            return None;
        }
    }
    (keys.len() <= 4).then_some(keys)
}

fn packed_color(section: &str, key: &str) -> bool {
    // Avoid treating unrelated triples (positions, sizes, directions) as colors.
    let hint = |s: &str| {
        ["color", "colour", "rgb", "tint", "palette", "цвет"]
            .iter()
            .any(|word| s.contains(word))
    };
    key == "colfpstext" || (key != "rgb_curve" && (hint(key) || hint(section)))
}

pub struct Parameter {
    pub bonus_root: Option<PathBuf>,
    pub commented: bool,
    pub path: PathBuf,
    keys: Vec<Key>,
    pub label: String,
    format: Format,
    pub value: Value,
    saved: Value,
    raw: Vec<String>,
    original: Option<Vec<String>>,
}

pub fn read(path: &Path) -> Vec<Parameter> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ini"))
    {
        return vec![];
    }
    let Ok(bytes) = fs::read(path) else {
        return vec![];
    };
    let backup = fs::read(crate::game::backup_path(path)).ok();
    let doc = entries(&bytes);
    let defaults = backup.as_deref().map(entries);
    let original = defaults.as_ref().unwrap_or(&doc);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut options = Vec::new();
    let mut add = |keys: Vec<Key>, label: String, format: Format| {
        let current = tokens(&doc, &keys)?;
        let value = format.parse(&current)?;
        let original = tokens(original, &keys)
            .filter(|v| format.parse(v).is_some())
            .map(|v| v.into_iter().map(str::to_owned).collect());
        options.push(Parameter {
            bonus_root: None,
            commented: false,
            path: path.to_owned(),
            keys,
            label,
            format,
            value,
            saved: value,
            raw: current.into_iter().map(str::to_owned).collect(),
            original,
        });
        Some(())
    };
    for s in SETTINGS
        .iter()
        .filter(|s| name.eq_ignore_ascii_case(s.file))
    {
        let id = (s.section.to_ascii_lowercase(), s.key.to_ascii_lowercase());
        add(
            vec![id],
            s.label.to_owned(),
            s.number.map_or(Format::Flag, Format::Number),
        );
    }
    for (id, entry) in &doc {
        let Some(entry) = entry else { continue };
        // GPS [Custom Colors] contains Red, Green and Blue, each a full tuple.
        let (keys, title) = if packed_color(&id.0, &id.1) && entry.token.contains([',', ' ', '\t'])
        {
            (vec![id.clone()], entry.key.as_str())
        } else if let Some(keys) = channels(&doc, id) {
            let suffix = if id.1.ends_with("red") { 3 } else { 1 };
            (
                keys,
                entry.key[..entry.key.len() - suffix].trim_end_matches([' ', '_', '-']),
            )
        } else {
            continue;
        };
        let Some(v) = tokens(&doc, &keys).filter(|v| matches!(v.len(), 3 | 4)) else {
            continue;
        };
        let label = if id.0 == "waypoint config" && id.1 == "waypoint line red" {
            "Цвет маршрута".to_owned()
        } else if title.is_empty() {
            if entry.section.is_empty() {
                "Цвет".to_owned()
            } else {
                entry.section.clone()
            }
        } else if entry.section.is_empty() {
            title.to_owned()
        } else {
            format!("{} · {title}", entry.section)
        };
        // GameTweaker also writes normalized endpoints as bare 0 and 1.
        let baseline = tokens(original, &keys);
        let sample = baseline.as_deref().unwrap_or(&v);
        let unit = (name.eq_ignore_ascii_case("GameTweaker.ini")
            || sample.iter().any(|s| s.contains('.')))
            && sample
                .iter()
                .all(|s| decimal(s, true).is_some_and(|n| n <= 1.));
        add(
            keys,
            label,
            Format::Color {
                unit,
                alpha: v.len() == 4,
            },
        );
    }
    // Keep the primary GPS route next to the other route controls.
    if name.eq_ignore_ascii_case("SA.GPS.CONF.ini") {
        options.sort_by_key(|p| p.keys[0].0 == "custom colors");
    }
    options
}

// Keep trailing zeros, adding precision only when the new value needs it.
fn formatted(old: &str, n: f64, decimals: usize) -> String {
    let places = old.split_once('.').map_or(0, |(_, digits)| digits.len());
    let rounded = format!("{n:.decimals$}");
    let (whole, fraction) = rounded.split_once('.').unwrap_or((&rounded, ""));
    let digits = fraction.trim_end_matches('0');
    let precision = places.max(digits.len());
    if precision == 0 {
        whole.to_owned()
    } else {
        format!("{whole}.{digits:0<precision$}")
    }
}

impl Parameter {
    pub fn number(&self) -> Option<Number> {
        match self.format {
            Format::Number(n) => Some(n),
            _ => None,
        }
    }

    pub fn alpha(&self) -> bool {
        matches!(self.format, Format::Color { alpha: true, .. })
    }

    pub fn changed(&self) -> bool {
        self.original.as_ref().is_some_and(|original| {
            if matches!(self.format, Format::Flag) {
                self.format.parse(&refs(original)) != Some(self.saved)
            } else {
                original
                    .iter()
                    .zip(&self.raw)
                    .any(|(a, b)| a != b && a.parse::<f64>().ok() != b.parse::<f64>().ok())
            }
        })
    }

    pub fn pending(&self) -> bool {
        self.value != self.saved
    }

    fn replacement(&self) -> Result<Vec<String>> {
        let mut out = self.raw.clone();
        match (self.format, self.value) {
            (Format::Flag, Value::Flag(flag)) => {
                out[0] = if out[0].len() == 1 {
                    u8::from(flag).to_string()
                } else {
                    flag.to_string()
                };
            }
            (Format::Number(bounds), Value::Number(n)) => {
                ensure!(
                    (bounds.min..=bounds.max).contains(&n),
                    "Значение вне диапазона"
                );
                out[0] = formatted(&out[0], n, bounds.decimals);
            }
            (Format::Color { unit, .. }, Value::Color(color)) => {
                let Value::Color(saved) = self.saved else {
                    unreachable!()
                };
                for (i, token) in out.iter_mut().enumerate() {
                    if saved[i] != color[i] {
                        *token = if unit {
                            formatted(token, color[i] as f64 / 255., 6)
                        } else {
                            formatted(token, color[i] as f64, 0)
                        };
                    }
                }
            }
            _ => anyhow::bail!("Неверный тип параметра"),
        }
        Ok(out)
    }

    pub fn save(&mut self) -> Result<()> {
        if self.value != self.saved {
            if let Err(err) = write(std::slice::from_mut(self), false) {
                self.value = self.saved;
                return Err(err);
            }
        }
        Ok(())
    }
}

fn refs(values: &[String]) -> Vec<&str> {
    values.iter().map(String::as_str).collect()
}

pub fn reset(parameters: &mut [Parameter]) -> Result<()> {
    write(parameters, true)
}

// Validate the whole edit before writing once, then update the UI only on success.
fn write(parameters: &mut [Parameter], reset: bool) -> Result<()> {
    let Some(first) = parameters.first() else {
        return Ok(());
    };
    let path = &first.path;
    let _guard;
    let mut bytes = if let Some(root) = &first.bonus_root {
        let relative = path
            .strip_prefix(root)?
            .to_string_lossy()
            .replace('\\', "/");
        _guard = crate::bonus::begin_edit(root, &relative)?;
        let mut bytes = bonus_bytes(path)?;
        if first.commented {
            ensure!(uncomment(&mut bytes, &first.keys[0]), "Параметр изменился");
        }
        bytes
    } else {
        fs::read(path)?
    };
    let doc = entries(&bytes);
    let mut edits = vec![];
    let mut updates = vec![];
    for (i, p) in parameters.iter().enumerate() {
        let next = if reset {
            if !p.changed() {
                continue;
            }
            p.original.clone().context("Нет исходного значения")?
        } else {
            p.replacement()?
        };
        let current = tokens(&doc, &p.keys).context("Параметр недоступен")?;
        ensure!(
            p.path == *path && current == p.raw,
            "Параметр изменился. Откройте настройки заново"
        );
        for (old, new) in current.into_iter().zip(&next) {
            if old != new {
                let start = old.as_ptr() as usize - bytes.as_ptr() as usize;
                edits.push((start..start + old.len(), new.clone()));
            }
        }
        let value = p
            .format
            .parse(&refs(&next))
            .context("Недопустимое значение")?;
        updates.push((i, next, value));
    }
    if edits.is_empty() && !first.commented {
        return Ok(());
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    for (range, replacement) in edits {
        bytes.splice(range, replacement.bytes());
    }
    if first.bonus_root.is_some() {
        crate::bonus::atomic(path, &bytes)?;
    } else {
        crate::game::save(path, &bytes)?;
    }
    for (i, raw, value) in updates {
        let p = &mut parameters[i];
        p.commented = false;
        p.value = value;
        p.saved = value;
        p.raw = raw;
    }
    Ok(())
}

// MoonLoader creates this config only after the first command in game.
fn bonus_bytes(path: &Path) -> Result<Vec<u8>> {
    if path.ends_with("moonloader/config/_linesize.ini") && !path.try_exists()? {
        return Ok(b"[main]\r\nlimit=70\r\n".to_vec());
    }
    Ok(fs::read(path)?)
}

// MixSets ships three disabled assignments. Only remove a comment on explicit opt-in.
fn uncomment(bytes: &mut [u8], id: &Key) -> bool {
    let mut section = false;
    for raw in bytes.split_mut(|b| *b == b'\n') {
        let line = raw.trim_ascii();
        if line.starts_with(b"[") {
            section = line.eq_ignore_ascii_case(format!("[{}]", id.0).as_bytes());
        } else if section
            && line.starts_with(b"#")
            && line[1..]
                .split(|b| *b == b'=')
                .next()
                .unwrap()
                .trim_ascii()
                .eq_ignore_ascii_case(id.1.as_bytes())
        {
            let offset = raw.len() - raw.trim_ascii_start().len();
            raw[offset] = b' ';
            return true;
        }
    }
    false
}

pub fn bonus(root: &Path, spec: &crate::bonus::OptionSpec) -> Option<Parameter> {
    let path = crate::bonus::safe(root, &spec.file).ok()?;
    let mut bytes = bonus_bytes(&path).ok()?;
    let id = (
        spec.section.to_ascii_lowercase(),
        spec.key.to_ascii_lowercase(),
    );
    let commented = path.ends_with("MixSets.ini")
        && !entries(&bytes).contains_key(&id)
        && uncomment(&mut bytes, &id);
    let format = match spec.kind.as_str() {
        "bool" => Format::Flag,
        _ => Format::Number(Number {
            min: spec.range.first()?.as_f64()?,
            max: spec.range.last()?.as_f64()?,
            decimals: if spec.kind == "float" { 3 } else { 0 },
        }),
    };
    let keys = vec![id];
    let current = tokens(&entries(&bytes), &keys)?;
    let value = format.parse(&current)?;
    let label = match (spec.section.as_str(), spec.key.as_str()) {
        (_, "NoPostFx") => "Отключить постобработку",
        (_, "RenderLodLights") => "Дальние огни",
        (_, "RenderStaticShadowsForLODs") => "Статические тени вдали",
        (_, "RenderSearchlightEffects") => "Лучи прожекторов",
        ("DrawDistanceChanger", "Enable") => "Изменение дальности прорисовки",
        (_, "BloodAmountUseOne") => "Один уровень интенсивности крови",
        (_, "NoSwingingChassis") => "Отключить раскачивание кузова",
        (_, "PerformanceMode") => "Режим производительности",
        (_, "ShaderPackageListAutoUpdate") => "Автообновление списка шейдеров",
        (_, "NoEffectCache") => "Отключить кэш эффектов",
        (_, "MXAO_GLOBAL_SAMPLE_QUALITY_PRESET") => "Качество затенения MXAO",
        (_, "Subpix") => "Субпиксельное сглаживание FXAA",
        (_, "Strength") => "Интенсивность DPX",
        (_, "NoStencilShadows") => "Отключить трафаретные тени",
        (_, "NoLowPoleShadows") => "Отключить простые тени столбов",
        (_, "UseHighPedShadows") => "Детальные тени персонажей",
        (_, "Key") => "Код клавиши Windows (Z — 90)",
        (_, "ShowBorder") => "Рамка окна",
        (_, "ShowMenu") => "Меню окна",
        (_, "limit") => "Символов в строке",
        ("time", "lock") => "Зафиксировать время",
        ("weather", "lock") => "Зафиксировать погоду",
        ("time", "value") => "Час",
        ("weather", "value") => "Номер погоды",
        _ => &spec.key,
    };
    let raw: Vec<_> = current.into_iter().map(str::to_owned).collect();
    Some(Parameter {
        path,
        keys,
        format,
        value,
        saved: value,
        original: Some(raw.clone()),
        raw,
        label: label.to_owned(),
        commented,
        bonus_root: Some(root.to_path_buf()),
    })
}

impl Parameter {
    pub fn activate(&mut self) -> Result<()> {
        ensure!(self.commented);
        write(std::slice::from_mut(self), false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flip(option: &mut Parameter) -> Result<()> {
        let Value::Flag(flag) = option.value else {
            panic!()
        };
        option.value = Value::Flag(!flag);
        option.save()
    }

    #[test]
    fn gps_channels_and_named_presets_reset_independently() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("sfrp-gps-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let path = dir.join("SA.GPS.CONF.ini");
        let before = b"\xef\xbb\xbf[Extras]\r\nEnable distance display = false\r\n\
            [Navigation Config]\nNavigation line width=2.50\n\
            [Waypoint Config]\nWaypoint line red = 180 ; \xff\nWaypoint line blue=24\n\
            Waypoint line green=25\nWaypoint line opacity = 255\n\
            [Custom Colors]\r\nRed = 255, 0 , 0,\t255 // keep\r\nGreen=0,255,0,255\nBlue=0,0,255";
        fs::write(&path, before)?;
        let mut opts = read(&path);
        assert_eq!(opts.len(), 6);
        assert!(opts.iter().all(|p| !p.changed()));
        assert_eq!(opts[2].value, Value::Color([180, 25, 24, 255]));
        assert!(!opts[3].alpha());
        assert_eq!(opts[5].value, Value::Color([255, 0, 0, 255]));
        opts[2].value = Value::Color([3, 4, 5, 0]);
        opts[2].save()?;
        opts[5].value = Value::Color([1, 120, 3, 45]);
        opts[5].save()?;
        flip(&mut opts[0])?;
        opts[1].value = Value::Number(4.);
        opts[1].save()?;
        let mut opts = read(&path);
        assert_eq!(opts.iter().filter(|p| p.changed()).count(), 4);
        assert_eq!(opts[2].value, Value::Color([3, 4, 5, 0]));
        let text = String::from_utf8_lossy(&fs::read(&path)?).into_owned();
        assert!(text.contains("Red = 1, 120 , 3,\t45 // keep\r\n"));
        reset(&mut opts[5..])?;
        assert!(!opts[5].changed() && opts[2].changed());
        reset(&mut opts)?;
        assert_eq!(fs::read(&path)?, before);
        assert_eq!(fs::read(crate::game::backup_path(&path))?, before);
        assert!(opts.iter().all(|p| !p.changed()));
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn normalized_rgb_preserves_precision_spacing_and_range() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("sfrp-rgb-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let path = dir.join("GameTweaker.ini");
        let before = "[Button]\nr=0\nb=0\na=0\ng=0\n[Theme]\nColor = 0.1234567  0.00\t1 # keep\n";
        fs::write(&path, before)?;
        let mut opts = read(&path);
        assert_eq!(opts.len(), 2);
        assert_eq!(opts[0].value, Value::Color([0; 4]));
        opts[0].value = Value::Color([255, 128, 0, 0]);
        opts[0].save()?;
        assert_eq!(opts[1].value, Value::Color([31, 0, 255, 255]));
        opts[1].value = Value::Color([31, 255, 51, 255]);
        opts[1].save()?;
        assert_eq!(
            fs::read_to_string(&path)?,
            "[Button]\nr=1\nb=0\na=0\ng=0.501961\n[Theme]\nColor = 0.1234567  1.00\t0.2 # keep\n"
        );
        reset(&mut read(&path))?;
        assert_eq!(fs::read_to_string(&path)?, before);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn color_detection_and_reset_reject_ambiguous_edits() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("sfrp-palette-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let path = dir.join("Effects.ini");
        let before = "[HUD]\nColorR=12\nColorG=34\nColorB=56\nColorA=78\n\
            FogColor=0.0,0.5,1.0\nPosition=12 34 56\nKeyFPS=0,0,0,0\n\
            [Bad]\nR=1\nr=2\nG=2\nB=3\nColor=1,2,256\n\
            [Other]\nR=2\nB=3\n[Tweaks]\nBloodRed=-1\nBloodGreen=-1\nBloodBlue=-1";
        fs::write(&path, before)?;
        let mut opts = read(&path);
        assert_eq!(opts.len(), 2);
        assert_eq!(opts[0].value, Value::Color([12, 34, 56, 78]));
        assert_eq!(opts[1].value, Value::Color([0, 128, 255, 255]));
        for p in &mut opts {
            p.value = Value::Color([255, 255, 255, 255]);
            p.save()?;
        }
        let external = fs::read_to_string(&path)?.replace("FogColor=1.0", "FogColor=0.2");
        fs::write(&path, &external)?;
        assert!(reset(&mut opts).is_err());
        assert_eq!(fs::read_to_string(&path)?, external);
        assert!(opts.iter().all(Parameter::changed));
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn switches_preserve_bytes_and_detect_external_changes() -> Result<()> {
        let root = std::env::temp_dir().join(format!("sfrp-ini-{}", std::process::id()));
        let dir = root.join("moonloader/config");
        fs::create_dir(&root)?;
        fs::create_dir_all(&dir)?;
        let path = dir.join("GameTweaker.ini");
        let before =
            b"\xef\xbb\xbf[SETTINGS]\r\n  NoRadio \t= true  ; \xff\r\n[commands]\nnoradio=/noradio";
        fs::write(&path, before)?;
        let mut files = crate::Files::scan(&root);
        assert_eq!(files.parameters.len(), 1);
        let switch = &mut files.parameters[0];
        flip(switch)?;
        assert_eq!(fs::read(&path)?, b"\xef\xbb\xbf[SETTINGS]\r\n  NoRadio \t= false  ; \xff\r\n[commands]\nnoradio=/noradio");
        flip(switch)?;
        assert_eq!(fs::read(&path)?, before);
        assert_eq!(fs::read(dir.join("GameTweaker.ini.sfrp.bak"))?, before);
        fs::write(&path, b"[settings]\nnoradio=0")?;
        assert!(flip(switch).is_err());
        fs::remove_file(&path)?;
        assert!(flip(switch).is_err());
        assert!(crate::Files::scan(&root).parameters.is_empty());
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn numeric_edits_keep_precision_comments_and_backups() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("sfrp-numbers-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let path = dir.join("StarrySkies.ini");
        let before = b"\xef\xbb\xbf[Preferences]\r\nStarsStartHour = 22  // \xff\r\nBiggestStarsSize\t= 1.200000 ; keep\n";
        fs::write(&path, before)?;
        let mut options = read(&path);
        assert_eq!(options.len(), 2);
        options[0].value = Value::Number(0.);
        options[0].save()?;
        options[1].value = Value::Number(0.45);
        options[1].save()?;
        assert_eq!(fs::read(&path)?, b"\xef\xbb\xbf[Preferences]\r\nStarsStartHour = 0  // \xff\r\nBiggestStarsSize\t= 0.450000 ; keep\n");
        assert_eq!(fs::read(dir.join("StarrySkies.ini.sfrp.bak"))?, before);
        options[0].value = Value::Number(24.);
        assert!(options[0].save().is_err());
        assert_eq!(options[0].value, Value::Number(0.));
        fs::write(&path, before)?;
        options[1].value = Value::Number(0.5);
        assert!(options[1].save().is_err());
        assert_eq!(fs::read(&path)?, before);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn invalid_or_ambiguous_numbers_are_not_controls() {
        let hour = SETTINGS.iter().find(|s| s.key == "StarsStartHour").unwrap();
        for value in [
            "",
            "NaN",
            "1e1",
            "24",
            "1.5",
            "-1",
            "1/2",
            "5\nStarsStartHour=6",
        ] {
            let data = format!("[Preferences]\nStarsStartHour={value}");
            let v = tokens(
                &entries(data.as_bytes()),
                &[("preferences".into(), "starsstarthour".into())],
            );
            assert!(v
                .and_then(|v| Format::Number(hour.number.unwrap()).parse(&v))
                .is_none());
        }
    }

    #[test]
    fn lod_lights_section_specific_flags() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("sfrp-lod-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let path = dir.join("SALODLIGHTS.ini");
        let text="[DrawDistanceChanger]\nEnable = 1\n[AdaptiveDrawDistance]\nEnable = 0 // keep\n[Misc]\n#FestiveLights = 0\n";
        fs::write(&path, text)?;
        let mut switches = read(&path);
        assert_eq!(switches.len(), 2);
        flip(&mut switches[1])?;
        assert_eq!(fs::read_to_string(&path)?, text.replace("0 //", "1 //"));
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn only_unambiguous_flags_are_editable() {
        let keys = [("main".into(), "showborder".into())];
        for value in ["0.5", "1/2", "2", "1\nShowBorder=0", ""] {
            let data = format!("[MAIN]\nShowBorder={value}");
            assert!(tokens(&entries(data.as_bytes()), &keys)
                .and_then(|v| Format::Flag.parse(&v))
                .is_none());
        }
        let bytes = b"[MAIN]\nShowBorder = 1 // keep";
        let v = tokens(&entries(bytes), &keys).unwrap();
        assert_eq!(Format::Flag.parse(&v), Some(Value::Flag(true)));
        assert_eq!(v, ["1"]);
    }
}
