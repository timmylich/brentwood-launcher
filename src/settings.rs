use crate::{
    download, game, ini,
    modloader::{Change, Config},
    ui::*,
    Editor, Files, Launcher,
};
use eframe::egui::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Section {
    Files,
    Ini,
    Bonus,
    Talk,
    Crashes,
    Components,
    Config,
    Mods(game::Kind),
    Launcher,
}

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Self::Files => "Файлы игры",
            Self::Bonus => "Бонусы",
            Self::Talk => "Чат и диалоги",
            Self::Crashes => "Сбои игры",
            Self::Ini => "Параметры модов",
            Self::Components => "Возможности сборки",
            Self::Config => "Конфигурация",
            Self::Mods(kind) => kind.title(),
            Self::Launcher => "Лаунчер",
        }
    }
}

fn number_field(ui: &mut Ui) {
    let widgets = &mut ui.visuals_mut().widgets;
    for (state, border) in [
        (&mut widgets.inactive, LINE),
        (&mut widgets.hovered, LINE_STRONG),
        (&mut widgets.active, TINT),
    ] {
        state.weak_bg_fill = FIELD;
        state.bg_stroke = Stroke::new(1_f32, border);
    }
}

fn group(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    ui.add_space(24.);
    card(ui, body);
}

fn ini_heading(ui: &mut Ui, name: &str, enabled: bool) -> bool {
    ui.add_space(24.);
    let r = space(ui, 32.);
    single(
        ui,
        r.left_center(),
        r.width() - 140.,
        name,
        font(SEMI, 16.),
        WHITE,
    );
    let reset = Rect::from_center_size(r.right_center() - vec2(64., 0.), vec2(128., 32.));
    text(
        ui,
        reset.center(),
        Align2::CENTER_CENTER,
        "Сбросить всё",
        font(SEMI, 14.),
        if enabled { TINT } else { MUTED },
    );
    ui.add_space(8.);
    enabled
        && hit(ui, reset, ("reset-all", name), 6).clicked()
        && rfd::MessageDialog::new()
            .set_title("Сбросить всё?")
            .set_description(format!(
                "Восстановить исходные значения параметров в разделе «{name}»?"
            ))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show()
            == rfd::MessageDialogResult::Yes
}

fn reset_button(ui: &Ui, center: Pos2, id: Id) -> bool {
    let arc = (0..=24)
        .map(|i| center + Vec2::angled(-2.35 + i as f32 * 0.22) * 7.)
        .collect();
    ui.painter().add(Shape::line(arc, (1.7, TINT)));
    ui.painter().add(Shape::line(
        vec![
            center + vec2(-6., -10.),
            center + vec2(-6., -4.),
            center + vec2(0., -4.),
        ],
        (1.7, TINT),
    ));
    hit(
        ui,
        Rect::from_center_size(center, Vec2::splat(32.)),
        id.with("reset"),
        6,
    )
    .on_hover_text("Вернуть исходное значение")
    .clicked()
}

fn parameter(
    ui: &mut Ui,
    option: &mut ini::Parameter,
    index: usize,
    root: &std::path::Path,
) -> Option<anyhow::Result<()>> {
    let enabled = ui.is_enabled();
    let save = |option: &mut ini::Parameter| {
        enabled.then(|| crate::bonus::closed(root).and_then(|_| option.save()))
    };
    let id = ui.make_persistent_id((&option.path, index));
    if option.commented {
        let r = space(ui, 48.);
        single(
            ui,
            r.left_center() + vec2(16., 0.),
            r.width() - 160.,
            &option.label,
            font(MEDIUM, 14.),
            WHITE,
        );
        let button = Rect::from_center_size(r.right_center() - vec2(80., 0.), vec2(128., 34.));
        text(
            ui,
            button.center(),
            Align2::CENTER_CENTER,
            "Задать значение",
            font(SEMI, 13.),
            TINT,
        );
        return hit(ui, button, id, 9)
            .on_hover_text("Снять комментарий MixSets и применить значение профиля")
            .clicked()
            .then(|| option.activate());
    }
    let row = space(ui, 54.);
    // The control keeps its place at the edge whether or not the value was changed.
    let flag = matches!(option.value, ini::Value::Flag(_));
    let reset = row.right_center() - vec2(if flag { 82. } else { 146. }, 0.);
    if option.changed() && reset_button(ui, reset, id) {
        return Some(
            crate::bonus::closed(root).and_then(|_| ini::reset(std::slice::from_mut(option))),
        );
    }
    let label = &option.label;
    let bounds = option.number();
    let alpha = option.alpha();
    if let ini::Value::Flag(active) = &mut option.value {
        let mut child = ui.new_child(UiBuilder::new().max_rect(row).id_salt(id));
        if toggle(&mut child, label, *active) {
            *active = !*active;
            return save(option);
        }
        return None;
    }
    single(
        ui,
        row.left_center() + vec2(16., 0.),
        row.width() - 184.,
        label,
        font(MEDIUM, 14.),
        WHITE,
    );
    let rect = Rect::from_center_size(row.right_center() - vec2(68., 0.), vec2(104., 32.));
    let mut field = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Center))
            .id_salt(id),
    );
    field.spacing_mut().interact_size = rect.size();
    if let ini::Value::Color(color) = &mut option.value {
        use color_picker::{color_edit_button_hsva, Alpha};
        use ecolor::Hsva;
        // Retain hue at zero saturation and RGB even at zero opacity.
        let mut hsv = ui
            .data(|d| d.get_temp::<Hsva>(id))
            .filter(|h| h.to_srgba_unmultiplied() == *color)
            .unwrap_or_else(|| Hsva::from_srgba_unmultiplied(*color));
        let mode = if alpha {
            Alpha::OnlyBlend
        } else {
            Alpha::Opaque
        };
        let response = color_edit_button_hsva(&mut field, &mut hsv, mode)
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Выбрать цвет");
        if response.changed() {
            *color = hsv.to_srgba_unmultiplied();
            ui.data_mut(|d| d.insert_temp(id, hsv));
        }
        if option.pending() && !ui.input(|i| i.pointer.primary_down()) {
            return save(option);
        }
        return None;
    }
    let ini::Value::Number(value) = &mut option.value else {
        unreachable!()
    };
    let before = *value;
    let bounds = bounds?;
    if bounds.min == -1. && bounds.max == 1. {
        let name = |n: i32| match n {
            -1 => "Как в игре",
            0 => "Статические",
            _ => "Динамические",
        };
        ComboBox::from_id_salt(id)
            .selected_text(name(*value as i32))
            .show_ui(&mut field, |ui| {
                for n in -1..=1 {
                    ui.selectable_value(value, n as f64, name(n));
                }
            });
        return if *value != before { save(option) } else { None };
    }
    field.style_mut().drag_value_text_style = TextStyle::Button;
    number_field(&mut field);
    let response = field
        .add(
            DragValue::new(value)
                .range(bounds.min..=bounds.max)
                .speed(10_f64.powi(-(bounds.decimals as i32)))
                .fixed_decimals(bounds.decimals)
                .update_while_editing(false),
        )
        .on_hover_text(format!(
            "{}–{} · Потяните или нажмите для ввода",
            bounds.min, bounds.max
        ));
    // Commit once per drag, or when a typed edit is accepted.
    if response.drag_stopped() || (*value != before && !response.dragged()) {
        return save(option);
    }
    None
}

fn package(ui: &mut Ui, config: &Config, name: &str) -> Option<anyhow::Result<()>> {
    let mut row = space(ui, 54.);
    let mut field = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_center_size(
                row.right_center() - vec2(51., 0.),
                vec2(70., 32.),
            ))
            .id_salt(("priority", name)),
    );
    if !ui.is_rect_visible(row)
        && !ui.memory(|m| m.has_focus(field.next_auto_id()))
        && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released())
    {
        return None;
    }
    let state = config.state(name);
    if let Some(reason) = state.locked {
        single(
            ui,
            row.left_center() + vec2(16., 0.),
            row.width() - 258.,
            name,
            font(MEDIUM, 14.),
            WHITE,
        );
        text(
            ui,
            row.right_center() - vec2(16., 0.),
            Align2::RIGHT_CENTER,
            reason,
            font(MEDIUM, 13.),
            MUTED,
        );
        return None;
    }
    row.max.x -= 90.;
    let mut child = ui.new_child(UiBuilder::new().max_rect(row).id_salt(name));
    if toggle(&mut child, name, state.enabled) {
        return Some(config.save(name, Change::Enable(!state.enabled)));
    }
    field.spacing_mut().interact_size = vec2(70., 32.);
    field.style_mut().drag_value_text_style = TextStyle::Button;
    number_field(&mut field);
    let id = field.id().with("value");
    let mut value = ui.data(|d| d.get_temp::<u8>(id)).unwrap_or(state.priority);
    let response = field
        .add(
            DragValue::new(&mut value)
                .range(1..=100)
                .clamp_existing_to_range(false)
                .update_while_editing(false),
        )
        .on_hover_text("Приоритет · 1–100. Потяните или нажмите для ввода");
    if response.dragged() {
        ui.data_mut(|d| d.insert_temp(id, value));
    } else if response.drag_stopped() || response.changed() {
        ui.data_mut(|d| d.remove::<u8>(id));
        if value != state.priority {
            return Some(config.save(name, Change::Priority(value)));
        }
    }
    None
}

fn note(ui: &mut Ui, art: &Art, label: &str) {
    ui.add_space(24.);
    let g = block(
        ui,
        label,
        font(MEDIUM, 14.),
        WHITE,
        ui.available_width() - 66.,
        usize::MAX,
        2.,
    );
    let r = space(ui, 28. + g.size().y.max(22.));
    fill(ui, r, 12, PANEL, LINE);
    ui.painter()
        .hline(r.shrink(10.).x_range(), r.top() + 1., (2., TINT));
    icon(
        ui,
        &art.launcher_info,
        r.left_center() + vec2(27., 0.),
        22.,
        TINT,
    );
    ui.painter()
        .galley(r.left_center() + vec2(50., -g.size().y / 2.), g, WHITE);
}

impl Launcher {
    fn can_change_folder(&mut self) -> bool {
        if let Err(e) = Editor::ensure_saved(self.editor.as_ref()) {
            self.failed = true;
            self.status = e.to_string();
            return false;
        }
        true
    }
    pub fn pick_folder(&mut self) {
        if !self.can_change_folder() {
            return;
        }
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Папка с gta_sa.exe и samp.dll")
            .pick_folder()
        {
            self.status.clear();
            self.failed = false;
            self.choose(p, false);
        }
    }
    pub fn download_game(&mut self) {
        if !self.can_change_folder() {
            return;
        }
        let path = self.home.join("GTA_CORP");
        self.dialog = Some(crate::screens::Dialog::Destination(
            crate::install::Destination::new(path),
        ));
        self.closing = false;
    }
    pub fn open_folder(&mut self) {
        #[cfg(windows)]
        let opener = "explorer.exe";
        #[cfg(target_os = "linux")]
        let opener = "xdg-open";
        if let Err(e) = std::process::Command::new(opener)
            .arg(&self.profile.folder)
            .spawn()
        {
            self.failed = true;
            self.status = e.to_string();
        }
    }
    fn sections(&self) -> Vec<Section> {
        let mut entries = vec![Section::Files, Section::Bonus, Section::Talk];
        if !self.files.parameters.is_empty() {
            entries.push(Section::Ini);
        }
        if !self.profile.folder.as_os_str().is_empty() {
            entries.push(Section::Components);
        }
        if !self.files.configs.is_empty() {
            entries.push(Section::Config);
        }
        for kind in game::Kind::ALL {
            if self.files.mods.iter().any(|m| m.kind == kind) {
                entries.push(Section::Mods(kind));
            }
        }
        entries.push(Section::Crashes);
        entries.push(Section::Launcher);
        entries
    }

    pub fn step_section(&mut self, back: bool) {
        let entries = self.sections();
        let i = entries.iter().position(|s| *s == self.section).unwrap_or(0);
        self.select(entries[(i + if back { entries.len() - 1 } else { 1 }) % entries.len()]);
    }

    /// The new section slides in from the side of the menu it was picked from.
    pub fn select(&mut self, section: Section) {
        if self.section == section {
            return;
        }
        let entries = self.sections();
        let index = |s| entries.iter().position(|e| *e == s);
        let down = index(section) > index(self.section);
        self.enter_from = vec2(0., if down { 24. } else { -24. });
        self.entered = None;
        self.section = section;
        self.reset_scroll = true;
    }

    pub fn settings_menu(&mut self, ui: &Ui, area: &mut Rect) {
        let entries = self.sections();
        if !entries.contains(&self.section) {
            self.section = Section::Files;
            self.reset_scroll = true;
        }
        let origin = area.min + vec2(0., 26.);
        text(
            ui,
            origin,
            Align2::LEFT_TOP,
            "Настройки",
            font(BOLD, 30.),
            WHITE,
        );
        let step = ((area.height() - 122.) / entries.len() as f32)
            .min(46.)
            .floor();
        let panel = Rect::from_min_size(
            origin + vec2(0., 64.),
            vec2(244., entries.len() as f32 * step + 20.),
        );
        fill(ui, panel, 12, PANEL, LINE);
        let selected = entries.iter().position(|s| *s == self.section).unwrap_or(0);
        let marker = slide(ui.ctx(), "section-marker".into(), selected as f32);
        ui.painter().rect_filled(
            Rect::from_min_size(
                panel.min + vec2(10., 12. + marker * step),
                vec2(224., step - 4.),
            ),
            9,
            ACCENT,
        );
        for (index, entry) in entries.into_iter().enumerate() {
            let r = Rect::from_min_size(
                panel.min + vec2(10., 12. + index as f32 * step),
                vec2(224., step - 4.),
            );
            let covered = (1. - (marker - index as f32).abs()).max(0.);
            text(
                ui,
                r.left_center() + vec2(14., 0.),
                Align2::LEFT_CENTER,
                entry.title(),
                font(SEMI, 14.),
                MUTED.lerp_to_gamma(ON_ACCENT, covered),
            );
            if hit(ui, r, ("section", entry.title()), 9).clicked() {
                self.select(entry);
            }
        }
        area.min.x += 284.;
    }

    pub fn settings(&mut self, ui: &mut Ui) {
        let ready = !self.profile.folder.as_os_str().is_empty();
        let playing = self.running.is_some() || self.launching;
        match self.section {
            Section::Bonus => self.bonuses(ui),
            Section::Talk => self.talk(ui),
            Section::Crashes => self.crash_list(ui),
            Section::Files => {
                group(ui, |ui| {
                    if row(
                        ui,
                        &self.art,
                        &self.art.launcher_cache,
                        if ready {
                            "Изменить папку игры"
                        } else {
                            "Своя сборка"
                        },
                        if ready {
                            if self.profile.standard {
                                "Стандартная сборка"
                            } else {
                                "Своя сборка"
                            }
                        } else {
                            "Укажите папку с gta_sa.exe и samp.dll"
                        },
                    )
                    .clicked()
                    {
                        self.pick_folder();
                    }
                    divider(ui);
                    if row(
                        ui,
                        &self.art,
                        &self.art.download,
                        if self.build_update {
                            "Скачать новую сборку в другую папку"
                        } else if ready {
                            "Скачать стандартную сборку"
                        } else {
                            "Стандартная сборка"
                        },
                        "Скачать 0,63 ГБ  ·  Нужно 2,9 ГБ свободного места",
                    )
                    .clicked()
                    {
                        self.download_game();
                    }
                    if ready && !self.profile.folder.join("moonloader/sfrp.lua").exists() {
                        divider(ui);
                        if playing {
                            note(
                                ui,
                                &self.art,
                                "Чтобы установить мастер-скрипт, закройте игру.",
                            );
                            ui.disable();
                        }
                        if row(
                            ui,
                            &self.art,
                            &self.art.code,
                            "Установить мастер-скрипт Brentwood Project",
                            "Требуются MoonLoader, SAMPFUNCS, ModLoader и mimgui",
                        )
                        .clicked()
                        {
                            let result = crate::bonus::closed(&self.profile.folder)
                                .and_then(|_| game::install(&self.profile.folder));
                            self.failed = result.is_err();
                            self.status = match result {
                                Ok(()) => {
                                    self.files = Files::scan(&self.profile.folder);
                                    "Скрипт установлен. Настройки в игре — /sfrp".into()
                                }
                                Err(e) => e.to_string(),
                            };
                        }
                    }
                });
                if self.build_update {
                    note(ui,&self.art,"Доступна новая стандартная сборка. Установите её в другую папку, чтобы сохранить текущую игру и моды.");
                } else if !ready {
                    note(ui,&self.art,"Мастер-скрипт Brentwood Project входит в стандартную сборку. Для своей сборки его можно установить после выбора папки игры.");
                } else if self.profile.folder.join("moonloader/sfrp.lua").is_file() {
                    note(
                        ui,
                        &self.art,
                        "Тонировка, тюнинг, скины, транспорт и маппинг доступны в игре через /sfrp",
                    );
                }
            }
            Section::Ini => {
                if playing {
                    note(
                        ui,
                        &self.art,
                        "Чтобы изменить параметры модов, закройте игру.",
                    );
                    ui.disable();
                } else {
                    note(ui, &self.art, "Закройте игру. Потяните число или нажмите для ввода. Изменения сохраняются сразу, оригиналы — в копиях .sfrp.bak.");
                }
                for parameters in self.files.parameters.chunk_by_mut(|a, b| a.path == b.path) {
                    let path = parameters[0].path.clone();
                    let name = path
                        .strip_prefix(&self.profile.folder)
                        .unwrap_or(&path)
                        .to_string_lossy();
                    let editing = self.editor.as_ref().is_some_and(|e| e.path == path);
                    let changed = parameters.iter().any(ini::Parameter::changed);
                    if ini_heading(ui, &name, !playing && !editing && changed) {
                        let result = crate::bonus::closed(&self.profile.folder)
                            .and_then(|_| ini::reset(parameters));
                        self.failed = result.is_err();
                        self.status = match result {
                            Ok(()) => format!("Восстановлены исходные значения · {name}"),
                            Err(e) => e.to_string(),
                        };
                    }
                    card(ui, |ui| {
                        if editing {
                            ui.disable();
                        }
                        for (i, option) in parameters.iter_mut().enumerate() {
                            if i > 0 {
                                divider(ui);
                            }
                            if let Some(result) = parameter(ui, option, i, &self.profile.folder) {
                                self.failed = result.is_err();
                                self.status = match result {
                                    Ok(()) => format!("Сохранено · {}", option.label),
                                    Err(e) => e.to_string(),
                                };
                            }
                        }
                    });
                    if editing {
                        note(ui, &self.art, "Файл открыт в разделе «Конфигурация». Закройте редактор, чтобы менять параметры.");
                    }
                }
            }
            Section::Launcher => {
                self.appearance(ui);
                group(ui, |ui| {
                    #[cfg(target_os = "linux")]
                    {
                        let detected = crate::launch::detect()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| "Wine не найден".into());
                        let prefix = self.home.join("wine").display().to_string();
                        for (label, value, hint) in [
                            (
                                "Wine или Proton · путь к программе",
                                &mut self.profile.runner,
                                detected,
                            ),
                            (
                                "Префикс Wine / каталог данных Proton",
                                &mut self.profile.prefix,
                                prefix,
                            ),
                        ] {
                            ui.add_space(12.);
                            ui.label(RichText::new(label).font(font(SEMI, 14.)).color(TINT));
                            ui.add(
                                TextEdit::singleline(value)
                                    .desired_width(f32::INFINITY)
                                    .font(font(REGULAR, 16.))
                                    .hint_text(hint),
                            );
                        }
                        ui.add_space(12.);
                    }
                    if self.running.is_some() {
                        note(ui, &self.art, "Чтобы обновить лаунчер, закройте игру.");
                        ui.disable();
                    }
                    if row(
                        ui,
                        &self.art,
                        &self.art.launcher_info,
                        &self.update.as_ref().map_or_else(
                            || "Проверить обновления".into(),
                            |(v, _)| format!("Обновить до {v}"),
                        ),
                        concat!(
                            "Версия ",
                            env!("CARGO_PKG_VERSION"),
                            "  ·  После обновления лаунчер перезапустится"
                        ),
                    )
                    .clicked()
                    {
                        if let Some((version, notes)) = self.update.clone() {
                            self.closing = false;
                            self.dialog = Some(crate::screens::Dialog::Changes(
                                crate::changes::View::Release {
                                    update: Some(version),
                                    notes,
                                },
                            ));
                        } else {
                            let tx = self.tx.clone();
                            self.start(ui, move |progress| {
                                progress("Поиск обновлений", 0.);
                                let status = match download::available_update()? {
                                    Some((version, notes)) => {
                                        let _ = tx.send(crate::Message::Update(version, notes));
                                        ""
                                    }
                                    None => "Установлена актуальная версия",
                                };
                                Ok((status.into(), None))
                            });
                        }
                    }
                    divider(ui);
                    if row(
                        ui,
                        &self.art,
                        &self.art.launcher_suggest,
                        "История изменений",
                        "Все версии лаунчера",
                    )
                    .clicked()
                    {
                        self.closing = false;
                        self.dialog = Some(crate::screens::Dialog::Changes(
                            crate::changes::View::History,
                        ));
                    }
                })
            }
            Section::Components => group(ui, |ui| {
                let root = &self.profile.folder;
                for (i, ((name, paths), file)) in game::COMPONENTS
                    .into_iter()
                    .zip(&self.files.components)
                    .enumerate()
                {
                    if i > 0 {
                        divider(ui);
                    }
                    let r = space(ui, 60.);
                    let found = file.is_some();
                    let color = if found { LIVE } else { MUTED };
                    ui.painter()
                        .circle_filled(r.left_center() + vec2(20., 0.), 4., color);
                    text(
                        ui,
                        r.left_center() + vec2(36., -10.),
                        Align2::LEFT_CENTER,
                        name,
                        font(MEDIUM, 14.),
                        WHITE,
                    );
                    let location = file
                        .as_ref()
                        .and_then(|p| p.strip_prefix(root).ok())
                        .map(|p| p.to_string_lossy().replace('\\', "/"))
                        .unwrap_or_else(|| {
                            if name == "SAMPFUNCS" && root.join("SAMPFUNCS").is_dir() {
                                "Есть папка SAMPFUNCS, нужен SAMPFUNCS.asi".into()
                            } else {
                                paths[0].into()
                            }
                        });
                    single(
                        ui,
                        r.left_center() + vec2(36., 11.),
                        r.width() - 160.,
                        &location,
                        font(REGULAR, 13.),
                        MUTED,
                    );
                    text(
                        ui,
                        r.right_center() - vec2(16., 0.),
                        Align2::RIGHT_CENTER,
                        if found {
                            "Найдено"
                        } else {
                            "Не найдено"
                        },
                        font(SEMI, 12.),
                        color,
                    );
                }
            }),
            Section::Config => {
                let root = &self.profile.folder;
                if playing {
                    note(ui, &self.art, "Чтобы изменить конфигурацию, закройте игру.");
                } else {
                    note(ui, &self.art, "Закройте игру перед изменениями. При первой записи создаётся копия .sfrp.bak.");
                }
                group(ui, |ui| {
                    let selected = self.editor.as_ref().map(|e| {
                        e.path
                            .strip_prefix(root)
                            .unwrap_or(&e.path)
                            .to_string_lossy()
                    });
                    if row(
                        ui,
                        &self.art,
                        &self.art.code,
                        selected.as_deref().unwrap_or("Выберите файл"),
                        if self.config_list {
                            "Скрыть список"
                        } else {
                            "Открыть список файлов конфигурации"
                        },
                    )
                    .clicked()
                    {
                        self.config_list = !self.config_list;
                    }
                    if self.config_list {
                        divider(ui);
                        scroll("configs")
                            .min_scrolled_height(220.)
                            .max_height(220.)
                            .show(ui, |ui| {
                                for path in &self.files.configs {
                                    let name =
                                        path.strip_prefix(root).unwrap_or(path).to_string_lossy();
                                    let r = space(ui, 44.);
                                    single(
                                        ui,
                                        r.left_center() + vec2(16., 0.),
                                        r.width() - 50.,
                                        &name,
                                        font(MEDIUM, 14.),
                                        WHITE,
                                    );
                                    icon(
                                        ui,
                                        &self.art.launcher_next,
                                        r.right_center() - vec2(25., 0.),
                                        16.,
                                        MUTED,
                                    );
                                    if hit(ui, r, path, 12).clicked() {
                                        match Editor::ensure_saved(self.editor.as_ref())
                                            .and_then(|_| Editor::open(path.clone()))
                                        {
                                            Ok(e) => {
                                                self.editor = Some(e);
                                                self.config_list = false;
                                            }
                                            Err(e) => {
                                                self.failed = true;
                                                self.status = e.to_string();
                                            }
                                        }
                                    }
                                }
                            });
                    }
                    if self.editor.is_some()
                        && row(
                            ui,
                            &self.art,
                            &self.art.ic_close,
                            "Закрыть редактор",
                            "Несохранённые изменения будут потеряны",
                        )
                        .clicked()
                    {
                        self.editor = None;
                    }
                    if let Some(editor) = &mut self.editor {
                        divider(ui);
                        if editor
                            .path
                            .extension()
                            .is_some_and(|s| s.eq_ignore_ascii_case("ini"))
                            && toggle(ui, "Исходный текст", editor.raw)
                        {
                            editor.raw = !editor.raw;
                        }
                        Frame::NONE.inner_margin(16).show(ui, |ui| {
                            scroll(("editor", &editor.path, editor.raw))
                                .min_scrolled_height(220.)
                                .max_height(220.)
                                .drag_to_scroll(false)
                                .show(ui, |ui| {
                                    if editor.raw {
                                        Frame::NONE
                                            .fill(FIELD)
                                            .corner_radius(12)
                                            .inner_margin(12)
                                            .show(ui, |ui| {
                                                ui.add(
                                                    TextEdit::multiline(&mut editor.text)
                                                        .id_salt(&editor.path)
                                                        .font(FontId::proportional(16.))
                                                        .frame(false)
                                                        .desired_width(f32::INFINITY)
                                                        .desired_rows(6),
                                                );
                                            });
                                    } else {
                                        editor.options(ui);
                                    }
                                });
                            ui.add_space(12.);
                            if playing {
                                ui.disable();
                            }
                            let r = space(ui, 52.);
                            let face = primary(ui, r, "save");
                            text(
                                ui,
                                face.center(),
                                Align2::CENTER_CENTER,
                                "Сохранить файл",
                                font(BOLD, 14.),
                                ON_ACCENT,
                            );
                            if press(ui, r, "save", 12).clicked() {
                                let result =
                                    crate::bonus::closed(root).and_then(|_| editor.write());
                                if result.is_ok() {
                                    self.files = Files::scan(root);
                                }
                                self.failed = result.is_err();
                                self.status = match result {
                                    Ok(()) => "Сохранено".into(),
                                    Err(e) => e.to_string(),
                                };
                            }
                        });
                    }
                });
            }
            Section::Mods(kind) => {
                let root = &self.profile.folder;
                let loader = self.files.loader.as_ref();
                if kind == game::Kind::Modloader {
                    match loader {
                        Some(Ok(config)) => note(
                            ui,
                            &self.art,
                            &format!(
                                "Профиль «{}» · Справа задайте приоритет от 1 до 100. При конфликте действует пакет с большим числом.",
                                config.profile
                            ),
                        ),
                        Some(Err(err)) => note(ui, &self.art, &format!("ModLoader · {err}")),
                        None => note(ui, &self.art, "Пакеты в папке modloader не найдены."),
                    }
                } else {
                    note(
                        ui,
                        &self.art,
                        "Закройте игру перед изменениями. Отключение добавляет .disabled к имени файла.",
                    );
                }
                if self.running.is_some() {
                    note(ui, &self.art, "Чтобы изменить модификации, закройте игру.");
                    ui.disable();
                }
                let mut refresh = false;
                let items = self.files.mods.iter().filter(|m| m.kind == kind);
                group(ui, |ui| {
                    for (i, item) in items.enumerate() {
                        let path = &item.path;
                        if i > 0 {
                            divider(ui);
                        }
                        let name = path.strip_prefix(root).unwrap_or(path).to_string_lossy();
                        let managed = matches!(&self.files.bonus,Some(Ok(s)) if s.owns(root,path));
                        if managed {
                            let r = space(ui, 48.);
                            single(
                                ui,
                                r.left_center() + vec2(16., 0.),
                                r.width() - 32.,
                                &format!("{name} · Бонусы"),
                                font(MEDIUM, 14.),
                                MUTED,
                            );
                        } else if let (Some(Ok(config)), Some(folder)) = (
                            loader,
                            path.file_name()
                                .and_then(|v| v.to_str())
                                .filter(|_| kind == game::Kind::Modloader && path.is_dir()),
                        ) {
                            if let Some(result) = package(ui, config, folder) {
                                self.failed = result.is_err();
                                self.status = match result {
                                    Ok(()) => {
                                        refresh = true;
                                        format!("Сохранено · {folder}")
                                    }
                                    Err(e) => format!("{e:#}"),
                                }
                            }
                        } else if !item.optional {
                            let r = space(ui, 48.);
                            single(
                                ui,
                                r.left_center() + vec2(16., 0.),
                                r.width() - 120.,
                                &name,
                                font(MEDIUM, 14.),
                                WHITE,
                            );
                            text(
                                ui,
                                r.right_center() - vec2(16., 0.),
                                Align2::RIGHT_CENTER,
                                if path.is_dir() {
                                    "Пакет"
                                } else {
                                    "Компонент"
                                },
                                font(MEDIUM, 12.),
                                MUTED,
                            );
                        } else if toggle(
                            ui,
                            name.trim_end_matches(".disabled"),
                            !name.ends_with(".disabled"),
                        ) {
                            match game::toggle(path) {
                                Ok(()) => refresh = true,
                                Err(e) => {
                                    self.failed = true;
                                    self.status = e.to_string();
                                }
                            }
                        }
                    }
                });
                if refresh {
                    self.files = Files::scan(root);
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct Switch {
    id: String,
    enable: bool,
    pub conflicts: Vec<String>,
    pub message: String,
}

impl Switch {
    /// Replace one variant with another, an empty id is the standard one.
    fn choice(state: &crate::bonus::State, from: &str, to: &str) -> Self {
        let conflicts = crate::bonus::pack(to).map_or(vec![], |m| state.conflicts(m));
        Self {
            id: if to.is_empty() { from } else { to }.into(),
            enable: !to.is_empty(),
            conflicts,
            message: String::new(),
        }
    }
    pub fn title(&self) -> &'static str {
        if !self.conflicts.is_empty() {
            "Переключить бонусы?"
        } else if self.id == "vulkan" {
            "Включить Vulkan?"
        } else {
            "Включить бонус?"
        }
    }
    pub fn body(&self, ui: &Ui) -> std::sync::Arc<Galley> {
        block(
            ui,
            &self.message,
            font(MEDIUM, 14.),
            rgb(0xe8e8e8),
            406.,
            usize::MAX,
            4.,
        )
    }
    pub fn new(state: &crate::bonus::State, m: &crate::bonus::Pack) -> Self {
        let enable = !state.enabled(&m.id);
        let conflicts = if enable { state.conflicts(m) } else { vec![] };
        let mut message = String::new();
        if enable {
            for id in &conflicts {
                let why = if id == "vulkan" || id == "reshade" {
                    "Оба меняют рендеринг игры."
                } else {
                    "Оба используют MixSets.ini."
                };
                message.push_str(&format!(
                    "«{}» заменит «{}». {why}\n\n",
                    m.title,
                    crate::bonus::pack(id).unwrap().title
                ));
            }
            if !m.warnings.is_empty() {
                message.push_str(&m.warnings.join(" "));
            }
            if !message.is_empty() {
                message.push_str("\n\nИсходные файлы вернутся при отключении. Изменённые копии останутся в .sfrp-bonus/changed.");
            }
        }
        Self {
            id: m.id.clone(),
            enable,
            conflicts,
            message,
        }
    }
}

impl Launcher {
    pub fn switch_bonus(&mut self, ui: &Ui, request: Switch) {
        let root = self.profile.folder.clone();
        let home = self.home.clone();
        self.switching = true;
        self.start(ui, move |progress| {
            crate::bonus::switch(
                &root,
                &home,
                &request.id,
                request.enable,
                request.conflicts,
                progress,
            )?;
            let title = &crate::bonus::pack(&request.id)?.title;
            Ok((
                format!(
                    "{title} · {}",
                    if request.enable {
                        "Включено"
                    } else {
                        "Выключено"
                    }
                ),
                None,
            ))
        });
    }

    pub fn suggested_bonus(
        &self,
        report: &crate::crashes::Report,
    ) -> Option<&'static crate::bonus::Pack> {
        let id = report.disable.as_deref()?;
        if self.busy
            || self.running.is_some()
            || report.folder != crate::crashes::folder_label(&self.profile.folder)
        {
            return None;
        }
        let state = self.files.bonus.as_ref()?.as_ref().ok()?;
        state
            .managed(id)
            .then(|| crate::bonus::pack(id).ok())
            .flatten()
    }

    pub fn disable_bonus(&mut self, ui: &Ui, id: &str) {
        self.switch_bonus(ui, Switch::choice(&crate::bonus::State::default(), id, ""));
    }

    fn crash_list(&mut self, ui: &mut Ui) {
        note(
            ui,
            &self.art,
            "Откройте отчёт, чтобы увидеть причину сбоя и советы. Последние 20 отчётов хранятся только на этом компьютере.",
        );
        if self.crashes.is_empty() {
            ui.add_space(24.);
            let r = space(ui, 96.);
            fill(ui, r, 12, PANEL, LINE);
            text(
                ui,
                r.center(),
                Align2::CENTER_CENTER,
                "Сбоев не было",
                font(MEDIUM, 14.),
                MUTED,
            );
            return;
        }
        let mut open = None;
        let mut disable = None;
        group(ui, |ui| {
            for (i, report) in self.crashes.iter().enumerate() {
                if i > 0 {
                    divider(ui);
                }
                ui.push_id(&report.path, |ui| {
                    if row(
                        ui,
                        &self.art,
                        &self.art.launcher_info,
                        &report.reason,
                        &report.detail,
                    )
                    .clicked()
                    {
                        open = Some(report.path.clone());
                    }
                    if let Some(m) = self.suggested_bonus(report) {
                        let r = space(ui, 36.);
                        let r = r.shrink2(vec2(18., 0.));
                        text(
                            ui,
                            r.left_center(),
                            Align2::LEFT_CENTER,
                            &format!("Отключить «{}»", m.title),
                            font(SEMI, 13.),
                            TINT,
                        );
                        if press(ui, r, "disable-bonus", 6).clicked() {
                            disable = Some(&m.id);
                        }
                    }
                });
            }
        });
        if let Some(id) = disable {
            self.disable_bonus(ui, id);
        }
        if let Some(path) = open {
            match crate::crashes::read(&path) {
                Ok(text) => {
                    self.closing = false;
                    self.dialog = Some(crate::screens::Dialog::Crash { path, text });
                }
                Err(e) => {
                    self.failed = true;
                    self.status = e.to_string();
                    self.crashes = crate::crashes::list(&self.home);
                }
            }
        }
    }

    fn appearance(&mut self, ui: &mut Ui) {
        let mut saved = false;
        let mut picture = false;
        group(ui, |ui| {
            let r = slider(ui, "Затемнение фона лаунчера", &mut self.profile.dim);
            self.preview = r.dragged();
            saved |= r.drag_stopped() || r.clicked();
            divider(ui);
            let r = slider(ui, "Затемнение экрана загрузки", &mut self.profile.load_dim);
            picture = r.drag_stopped() || r.clicked();
            loading_preview(ui, &self.art, self.profile.load_dim);
            ui.add_space(16.);
        });
        if saved || picture {
            self.store();
        }
        if picture {
            self.next_loading_screen();
        }
    }

    pub fn install_update(&mut self, ui: &Ui) {
        let exe = self.exe.clone();
        let ctx = ui.ctx().clone();
        self.start(ui, move |progress| {
            let status = download::update(&exe, progress)?.unwrap_or_else(|| {
                ctx.send_viewport_cmd(ViewportCommand::Close);
                "Перезапускаем лаунчер".into()
            });
            Ok((status, None))
        });
    }

    /// Standard, Chat++ or ImGui: every variant is a pack that excludes the others.
    fn talk(&mut self, ui: &mut Ui) {
        type Choice = (
            &'static str,
            &'static [(&'static str, &'static str)],
            &'static str,
        );
        const CHOICES: [Choice; 2] = [
            (
                "Диалоги",
                &[("Стандартные", ""), ("ImGui", "dialogs")],
                "Обычные окна SA:MP.",
            ),
            (
                "Чат",
                &[("Стандартный", ""), ("Chat++", "chatpp"), ("ImGui", "chat")],
                "Обычный чат SA:MP. Открывается на T в любой раскладке.",
            ),
        ];
        let state = match &self.files.bonus {
            Some(Ok(s)) => s,
            Some(Err(err)) => {
                note(ui, &self.art, &format!("Выбор недоступен · {err:#}"));
                return;
            }
            None => &crate::bonus::State::default(),
        };
        let locked = self.bonus_lock();
        note(
            ui,
            &self.art,
            locked.unwrap_or("Изменения действуют со следующего запуска игры."),
        );
        let mut request = None;
        for (order, (title, options, standard)) in CHOICES.into_iter().enumerate() {
            let pack = |id: &str| crate::bonus::pack(id).ok();
            let selected = options
                .iter()
                .position(|(_, id)| !id.is_empty() && state.enabled(id))
                .unwrap_or(0);
            let reasons: Vec<Option<String>> = options
                .iter()
                .enumerate()
                .map(|(i, (_, id))| {
                    let current = pack(options[selected].1).and_then(|m| state.unmanaged(m));
                    current.or_else(|| {
                        let m = pack(id).filter(|_| self.available && i != selected)?;
                        state
                            .unmanaged(m)
                            .or_else(|| m.missing(&self.profile.folder, &self.files.components))
                    })
                })
                .collect();
            let shown = reveal(ui.ctx(), order);
            ui.add_space(16.);
            ui.push_id(title, |ui| {
                ui.multiply_opacity(shown);
                card(ui, |ui| {
                    Frame::NONE.inner_margin(20).show(ui, |ui| {
                        ui.label(RichText::new(title).font(font(BOLD, 18.)));
                        ui.add_space(14.);
                        let labels: Vec<_> = options
                            .iter()
                            .zip(&reasons)
                            .map(|((label, _), reason)| (*label, reason.is_none()))
                            .collect();
                        ui.add_enabled_ui(locked.is_none(), |ui| {
                            if let Some(i) = segments(ui, title, &labels, selected) {
                                request =
                                    Some(Switch::choice(state, options[selected].1, options[i].1));
                            }
                        });
                        ui.add_space(14.);
                        let mut lines = vec![(
                            pack(options[selected].1)
                                .map_or(standard, |m| m.description.as_str())
                                .to_owned(),
                            TEXT2,
                        )];
                        if let Some(m) = pack(options[selected].1) {
                            lines.extend(m.warnings.iter().map(|w| (w.clone(), MUTED)));
                        }
                        for ((label, _), reason) in options.iter().zip(&reasons) {
                            if let Some(reason) = reason {
                                lines.push((format!("{label} · {reason}"), WARNING));
                            }
                        }
                        for (line, color) in lines {
                            let g = block(
                                ui,
                                &line,
                                font(MEDIUM, 14.),
                                color,
                                ui.available_width(),
                                6,
                                3.,
                            );
                            let r = space(ui, g.size().y + 4.);
                            ui.painter().galley(r.min, g, color);
                        }
                    });
                });
            });
        }
        if let Some(request) = request {
            self.switch_bonus(ui, request);
        }
    }

    fn bonus_lock(&self) -> Option<&'static str> {
        if !self.available {
            Some("Выберите папку игры в разделе «Файлы игры».")
        } else if self.running.is_some() {
            Some("Закройте игру, чтобы изменить моды.")
        } else if self.editor.is_some() {
            Some("Закройте редактор конфигурации перед изменениями.")
        } else {
            None
        }
    }

    fn bonuses(&mut self, ui: &mut Ui) {
        let locked = self.bonus_lock();
        let root = &self.profile.folder;
        let empty = crate::bonus::State::default();
        let state = match &self.files.bonus {
            Some(Ok(s)) => s,
            Some(Err(err)) => {
                note(ui, &self.art, &format!("Бонусы недоступны · {err:#}"));
                return;
            }
            None => &empty,
        };
        note(ui, &self.art, locked.unwrap_or(
            "Бонусы загружаются при первом включении. Изменённые файлы сохраняются в .sfrp-bonus/changed в папке игры."
        ));
        let groups = [
            "Все",
            "Графика",
            "Прицел",
            "Интерфейс",
            "Камера и мир",
            "Клиент",
        ];
        let filter = ui.id().with("bonus-group");
        let mut selected = ui.data(|d| d.get_temp::<usize>(filter)).unwrap_or_default();
        ui.add_space(16.);
        let before = selected;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8., 8.);
            for (i, name) in groups.iter().enumerate() {
                let g = block(
                    ui,
                    name,
                    font(SEMI, 13.),
                    Color32::PLACEHOLDER,
                    f32::INFINITY,
                    1,
                    0.,
                );
                let r = ui.allocate_space(vec2(g.size().x + 28., 32.)).1;
                let on = ui
                    .ctx()
                    .animate_bool_responsive(filter.with(i), selected == i);
                fill(
                    ui,
                    r,
                    16,
                    PANEL.lerp_to_gamma(ACCENT, on),
                    LINE.lerp_to_gamma(ACCENT, on),
                );
                ui.painter().galley(
                    r.center() - g.size() / 2.,
                    g,
                    WHITE.lerp_to_gamma(ON_ACCENT, on),
                );
                if hit(ui, r, ("bonus-group", i), 16).clicked() {
                    selected = i;
                }
            }
        });
        if selected != before {
            restart_reveal(ui.ctx());
        }
        ui.data_mut(|d| d.insert_temp(filter, selected));
        let mut order = 0;
        let mut click = None;
        for (index, &group) in groups.iter().enumerate().skip(1) {
            if selected != 0 && selected != index {
                continue;
            }
            ui.add_space(20.);
            ui.label(RichText::new(group).font(font(BOLD, 20.)).color(WHITE));
            ui.add_space(8.);
            for m in crate::bonus::catalog()
                .iter()
                .filter(|m| m.group() == group)
            {
                let active = state.enabled(&m.id);
                let reason = state.unmanaged(m).or_else(|| {
                    if !active && (self.available || m.id == "oldsky") {
                        m.missing(root, &self.files.components)
                    } else {
                        None
                    }
                });
                let shown = reveal(ui.ctx(), order);
                order += 1;
                ui.push_id(&m.id, |ui| {
                    ui.multiply_opacity(shown);
                    card(ui, |ui| {
                        let mut r = space(ui, if m.activation.is_empty() { 64. } else { 84. });
                        let title = &m.title;
                        let title_rect = Rect::from_min_size(r.min, vec2(r.width() - 64., 32.));
                        single(
                            ui,
                            title_rect.left_center() + vec2(16., 4.),
                            title_rect.width() - 16.,
                            title,
                            font(BOLD, 16.),
                            WHITE,
                        );
                        single(
                            ui,
                            r.min + vec2(16., 42.),
                            r.width() - 90.,
                            &m.description,
                            font(MEDIUM, 13.),
                            rgb(0xe8e8e8),
                        );
                        if !m.activation.is_empty() {
                            single(
                                ui,
                                r.min + vec2(16., 64.),
                                r.width() - 90.,
                                &format!("Включение в игре · {}", m.activation.join(" · ")),
                                font(MEDIUM, 13.),
                                MUTED,
                            );
                        }
                        r.min.x = r.max.x - 72.;
                        let mut right = ui.new_child(UiBuilder::new().max_rect(r).id_salt(&m.id));
                        if locked.is_some() || reason.is_some() {
                            right.disable();
                        }
                        if switch_control(&mut right, r, active) {
                            click = Some(Switch::new(state, m));
                        }
                        let info = if let Some(reason) = reason {
                            reason
                        } else {
                            m.warnings.join(" ")
                        };
                        if !info.is_empty() {
                            let g = block(
                                ui,
                                &info,
                                font(MEDIUM, 13.),
                                MUTED,
                                ui.available_width() - 46.,
                                10,
                                2.,
                            );
                            let row = space(ui, g.size().y + 14.);
                            // Status colours are for dots, not for paragraphs.
                            ui.painter()
                                .circle_filled(row.min + vec2(19., 9.), 3., WARNING);
                            ui.painter().galley(row.min + vec2(30., 0.), g, WHITE);
                        }
                        // Components of the build are checked by the launcher, system ones are not.
                        let system: Vec<_> = m
                            .dependencies
                            .iter()
                            .filter(|d| d.contains("x86") || *d == "Vulkan")
                            .map(String::as_str)
                            .collect();
                        if !system.is_empty() {
                            let r = space(ui, 26.);
                            let deps = format!("Нужны в системе · {}", system.join(", "));
                            single(
                                ui,
                                r.left_center() + vec2(16., -3.),
                                r.width() - 32.,
                                &deps,
                                font(MEDIUM, 12.),
                                MUTED,
                            );
                            ui.interact(r, ui.id().with("deps"), Sense::hover())
                                .on_hover_text(deps);
                        }
                        if let Some(opts) = self.files.options.get_mut(&m.id) {
                            if locked.is_some() {
                                ui.disable();
                            }
                            for (i, opt) in opts.iter_mut().enumerate() {
                                divider(ui);
                                if let Some(result) = parameter(ui, opt, i, root) {
                                    if result.is_ok() && self.files.configs.contains(&opt.path) {
                                        self.files.parameters.retain(|p| p.path != opt.path);
                                        self.files.parameters.extend(ini::read(&opt.path));
                                    }
                                    self.failed = result.is_err();
                                    self.status = result.map_or_else(
                                        |e| format!("{e:#}"),
                                        |_| format!("Сохранено · {}", opt.label),
                                    );
                                }
                            }
                            if opts.len() < m.ini.len() {
                                ui.label(
                                    RichText::new("Некоторые параметры INI недоступны")
                                        .color(MUTED),
                                );
                            }
                        }
                    })
                });
                ui.add_space(8.);
            }
        }
        if let Some(req) = click {
            if req.message.is_empty() {
                self.switch_bonus(ui, req);
            } else {
                self.dialog = Some(crate::screens::Dialog::Bonus(req));
            }
        }
    }
}
