use crate::changes::View as Changes;
use crate::hosts;
use crate::{feed, game, ui::*, window, Files, Launcher, Page};
use eframe::egui::*;
use std::time::Instant;

pub enum Dialog {
    Server {
        address: String,
        password: String,
        error: String,
    },
    Destination(crate::install::Destination),
    Transfer(crate::install::Transfer),
    Bonus(crate::settings::Switch),
    Changes(Changes),
    Crash {
        path: std::path::PathBuf,
        text: String,
    },
    Help,
    Setup,
    Stop,
}

fn button(ui: &Ui, frame: Rect, x: f32, y: f32, width: f32, label: &str, accent: bool) -> bool {
    let r = Rect::from_min_size(frame.min + vec2(x, y), vec2(width, 46.));
    let face = if accent {
        raised(ui, r, label, [WHITE, rgb(0xfff4e5), WHITE])
    } else {
        fill(ui, r, 9, FIELD, LINE);
        r
    };
    text(
        ui,
        face.center(),
        Align2::CENTER_CENTER,
        label,
        font(SEMI, 14.),
        if accent { BG } else { WHITE },
    );
    if accent {
        press(ui, r, label, 12).clicked()
    } else {
        hit(ui, r, label, 9).clicked()
    }
}

fn open_folder(dir: &std::path::Path) {
    let opener = if cfg!(windows) {
        "explorer.exe"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(opener).arg(dir).spawn();
}

fn server_name(address: &str) -> &str {
    if address == game::SERVER {
        "Brentwood Project"
    } else {
        address
    }
}

fn margin(window: Rect) -> f32 {
    ((window.width() - 1128.) * 0.5).max(32.)
}

impl Launcher {
    pub fn back(&mut self, ctx: &Context) {
        if ctx.memory(|m| m.any_popup_open()) {
            ctx.memory_mut(|m| m.close_popup());
            return;
        }
        ctx.memory_mut(|m| m.stop_text_input());
        if let Some(Dialog::Transfer(t)) = &mut self.dialog {
            t.cancel = !t.cancel;
            if t.cancel {
                t.control.pause();
            }
        } else if self.dialog.is_some() {
            self.closing = true;
        } else if self.page == Page::Settings {
            if self.section == crate::settings::Section::Config && self.config_list {
                self.config_list = false;
            } else {
                self.navigate(self.before_settings);
                self.reset_scroll = false;
            }
        } else if self.page == Page::News {
            self.navigate(Page::Home);
        }
    }

    pub fn navigate(&mut self, page: Page) {
        if self.page != page {
            if page == Page::Settings {
                self.before_settings = self.page;
            }
            self.entered = None;
            self.enter_from = vec2(0., 12.);
            self.page = page;
        }
        self.reset_scroll = true;
        if page == Page::Settings {
            self.files = Files::scan(&self.profile.folder);
        }
    }

    pub fn render(&mut self, ctx: &Context) {
        CentralPanel::default()
            .frame(Frame::NONE.fill(BG))
            .show(ctx, |ui| {
                let window = ui.max_rect();
                let home = self.scene(ctx);
                backdrop(ui, &self.art, window, home, self.profile.dim);
                if self.page != Page::Home {
                    ui.painter().hline(window.x_range(), 64., (1., LINE));
                }
                self.header(ui, window);
                let mut area = window;
                area.min.y += 64.;
                area.max.y -= 56.;
                if self.entered.is_none() {
                    restart_reveal(ctx);
                }
                let elapsed = self
                    .entered
                    .get_or_insert_with(Instant::now)
                    .elapsed()
                    .as_secs_f32();
                let t = if still(ctx) {
                    1.
                } else {
                    emath::easing::cubic_out((elapsed / 0.3).min(1.))
                };
                if t < 1. {
                    ctx.request_repaint();
                }
                if self.page != Page::Home {
                    // Reserve the scrollbar gutter even when a taller window hides it.
                    let width = if self.page == Page::News {
                        feed::news_width(area.width())
                    } else {
                        896.
                    };
                    area = Rect::from_center_size(area.center(), vec2(width, area.height()));
                    if self.page == Page::Settings {
                        self.settings_menu(ui, &mut area);
                    }
                }
                let mut page = ui.new_child(
                    UiBuilder::new()
                        .id_salt(self.page as u8)
                        .max_rect(area.translate(self.enter_from * (1. - t))),
                );
                page.set_clip_rect(area);
                page.set_opacity(t);
                if self.page == Page::Home {
                    self.home_screen(&mut page);
                } else {
                    let mut scroller = scroll("page").auto_shrink([false, false]);
                    {
                        scrollbar(&mut page, 14.);
                        scroller = scroller.scroll_bar_visibility(
                            scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                        );
                    }
                    if std::mem::take(&mut self.reset_scroll) {
                        scroller = scroller.vertical_scroll_offset(0.);
                    }
                    scroller.show(&mut page, |ui| {
                        ui.set_max_width(area.width() - 20.);
                        ui.add_space(26.);
                        let title = space(ui, 40.);
                        let news = self.page == Page::News;
                        text(
                            ui,
                            title.min,
                            Align2::LEFT_TOP,
                            if news {
                                "Новости"
                            } else {
                                self.section.title()
                            },
                            font(BOLD, 30.),
                            WHITE,
                        );
                        if news {
                            feed::news(ui, &self.art, self.feed.as_ref());
                        } else {
                            if self.busy {
                                ui.disable();
                            }
                            self.settings(ui);
                        }
                        ui.add_space(16.);
                    });
                }
                self.status_bar(ui, window);
                let t = ctx.animate_bool_responsive(
                    "modal".into(),
                    self.dialog.is_some() && !self.closing,
                );
                if self.dialog.is_some() {
                    ui.painter()
                        .rect_filled(window, 0, BG.gamma_multiply(t * 0.76));
                    self.modal(ui, t);
                }
            });
    }

    /// 1 while the whole scene is visible, 0 behind the other pages.
    fn scene(&self, ctx: &Context) -> f32 {
        let shown = self.page == Page::Home || self.preview;
        slide(ctx, "backdrop-home".into(), f32::from(u8::from(shown)))
    }

    fn header(&mut self, ui: &Ui, window: Rect) {
        let ctx = ui.ctx();
        let bar = Rect::from_min_size(window.min, vec2(window.width(), 64.));
        let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if self.dialog.is_none() {
            window::frame(ui, bar, max);
        }
        let pad = margin(window);
        let logo = Rect::from_center_size(bar.left_center() + vec2(pad + 16., 0.), vec2(26., 32.));
        Image::new(&self.art.launcher_logo).paint_at(ui, logo);
        text(
            ui,
            logo.right_center() + vec2(10., 0.),
            Align2::LEFT_CENTER,
            "Brentwood Project",
            font(BOLD, 16.),
            WHITE,
        );
        let brand = Rect::from_min_size(logo.min, vec2(196., 32.));
        if hit(ui, brand, "brand", 6)
            .on_hover_text(hosts::LABEL)
            .clicked()
        {
            hosts::open(ctx, hosts::SITE);
        }

        let mut x = bar.right() - pad - 182. - 458.;
        // One underline travels between the tabs and fades out in Settings.
        let page = if self.page == Page::Settings {
            self.before_settings
        } else {
            self.page
        };
        let tab = f32::from(u8::from(page == Page::News));
        let line = x + 12. + 96. * slide(ctx, "tab".into(), tab);
        let shown = ctx.animate_bool_responsive("tab-shown".into(), self.page != Page::Settings);
        ui.painter()
            .hline(line..=line + 61., 52., (2., TINT.gamma_multiply(shown)));
        for (name, width, page, url) in [
            ("Главная", 84., Some(Page::Home), ""),
            ("Новости", 86., Some(Page::News), ""),
            ("Форум", 74., None, hosts::FORUM),
        ] {
            let r = Rect::from_min_size(pos2(x, 16.), vec2(width, 36.));
            x += width + 12.;
            text(
                ui,
                r.center(),
                Align2::CENTER_CENTER,
                name,
                font(SEMI, 14.),
                if page == Some(self.page) || ui.rect_contains_pointer(r) {
                    WHITE
                } else {
                    TEXT2.gamma_multiply(0.8)
                },
            );
            let response = hit(ui, r, name, 6);
            if let Some(page) = page {
                if response.clicked() {
                    self.navigate(page);
                }
            } else if response.on_hover_text(url).clicked() {
                hosts::open(ctx, url);
            }
        }
        let cabinet = Rect::from_min_size(pos2(x + 8., 16.), vec2(170., 36.));
        // Glass over the scene as on the site, a plain panel elsewhere. "Играть" stays the only accent.
        let home = self.scene(ctx);
        let glass = Color32::from_black_alpha;
        let face = raised(
            ui,
            cabinet,
            "cabinet",
            [
                RAISED.lerp_to_gamma(glass(102), home),
                LINE_STRONG.lerp_to_gamma(glass(153), home),
                LINE.lerp_to_gamma(glass(153), home),
            ],
        );
        centered(
            ui,
            face,
            &self.art.launcher_user,
            16.,
            7.,
            "Личный кабинет",
            font(SEMI, 14.),
            WHITE,
            WHITE,
        );
        if press(ui, cabinet, "cabinet", 12).clicked() {
            hosts::open(ctx, hosts::CABINET);
        }
        let labels = [
            "Закрыть",
            if max {
                "Восстановить"
            } else {
                "Развернуть"
            },
            "Свернуть",
            "Настройки",
        ];
        let gear = ctx.animate_bool_responsive("gear".into(), self.page == Page::Settings);
        for (i, label) in labels.into_iter().enumerate() {
            let center = bar.right_center()
                - vec2(
                    pad + 18. + i as f32 * 40. + if i == 3 { 10. } else { 0. },
                    0.,
                );
            let r = Rect::from_center_size(center, Vec2::splat(36.));
            fill(
                ui,
                r,
                6,
                Color32::TRANSPARENT,
                if i == 3 {
                    LINE_STRONG.lerp_to_gamma(TINT, gear)
                } else {
                    Color32::TRANSPARENT
                },
            );
            match i {
                0 => icon(ui, &self.art.ic_close, center, 18., WHITE),
                1 => {
                    let square =
                        Rect::from_center_size(center, Vec2::splat(if max { 10. } else { 12. }));
                    if max {
                        ui.painter().rect_stroke(
                            square.translate(vec2(1.5, -1.5)),
                            2,
                            (1.4, WHITE),
                            StrokeKind::Middle,
                        );
                    }
                    ui.painter().rect(
                        if max {
                            square.translate(vec2(-1.5, 1.5))
                        } else {
                            square
                        },
                        2,
                        if max { FIELD } else { Color32::TRANSPARENT },
                        (1.4, WHITE),
                        StrokeKind::Middle,
                    );
                }
                2 => {
                    ui.painter()
                        .line_segment([center - vec2(6., 0.), center + vec2(6., 0.)], (1.5, WHITE));
                }
                _ => icon(
                    ui,
                    &self.art.launcher_settings,
                    center,
                    17.,
                    WHITE.lerp_to_gamma(TINT, gear),
                ),
            }
            if hit(ui, r, label, 6).on_hover_text(label).clicked() {
                match i {
                    0 => ctx.send_viewport_cmd(ViewportCommand::Close),
                    1 => ctx.send_viewport_cmd(ViewportCommand::Maximized(!max)),
                    2 => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                    _ if self.page == Page::Settings => {
                        self.navigate(self.before_settings);
                        self.reset_scroll = false;
                    }
                    _ => self.navigate(Page::Settings),
                }
            }
        }
    }

    fn status_bar(&mut self, ui: &Ui, window: Rect) {
        let ctx = ui.ctx();
        let ready = self.available;
        let r = Rect::from_min_max(window.left_bottom() - vec2(0., 56.), window.max);
        ui.painter().rect_filled(r, 0, BG.gamma_multiply(0.6));
        ui.painter().hline(r.x_range(), r.top(), (1., LINE));
        let inner = r.shrink2(vec2(margin(window), 0.));
        let origin = inner.left_center();
        let action = Rect::from_center_size(inner.right_center() - vec2(385., 0.), vec2(154., 34.));
        let status_width = action.left() - origin.x - 12.;
        let message = if !self.status.is_empty() {
            &self.status
        } else if self.game_visible {
            "GTA SA запущена"
        } else if self.running.is_some() {
            "Ожидаем окно GTA SA"
        } else if ready {
            "Игра готова к запуску"
        } else {
            "Выберите сборку для первого запуска"
        };
        let inset = if self.failed {
            icon(
                ui,
                &self.art.launcher_info,
                origin + vec2(10., 0.),
                20.,
                TINT,
            );
            28.
        } else {
            0.
        };
        // The second line always tells which build is selected.
        let starting = self.launching || (self.running.is_some() && !self.game_visible);
        let line = if self.profile.folder.as_os_str().is_empty() {
            0.
        } else {
            9.
        };
        single(
            ui,
            origin + vec2(inset, -line),
            status_width - inset,
            message,
            font(SEMI, 13.),
            if self.failed || starting {
                WHITE
            } else {
                TEXT2
            },
        );
        if line > 0. {
            let folder = self.profile.folder.to_string_lossy().into_owned();
            let size = block(
                ui,
                &folder,
                font(MEDIUM, 12.),
                MUTED,
                status_width - inset,
                1,
                0.,
            )
            .size();
            let path = Rect::from_center_size(
                origin + vec2(inset + size.x / 2., line),
                size + vec2(8., 4.),
            );
            let locked = self.busy || self.running.is_some() || self.dialog.is_some();
            single(
                ui,
                origin + vec2(inset, line),
                status_width - inset,
                &folder,
                font(MEDIUM, 12.),
                if ui.rect_contains_pointer(path) && !locked {
                    TINT
                } else {
                    MUTED
                },
            );
            if !locked
                && press(ui, path, "change-folder", 4)
                    .on_hover_text("Изменить папку игры")
                    .clicked()
            {
                self.pick_folder();
                return;
            }
        }
        let info = Rect::from_min_size(origin - vec2(0., 17.), vec2(status_width, 17.));
        if !self.status.is_empty() {
            ui.interact(info, "status".into(), Sense::hover())
                .on_hover_text(message);
        }
        if self.busy {
            text(
                ui,
                action.right_center(),
                Align2::RIGHT_CENTER,
                &format!("{:.0}%", 100. * self.progress),
                font(BOLD, 14.),
                TINT,
            );
        } else if !self.status.is_empty() {
            if let Some(m) = self
                .crashes
                .first()
                .filter(|r| self.failed && self.status.starts_with(&r.reason))
                .and_then(|r| self.suggested_bonus(r))
            {
                let fix = Rect::from_min_size(action.min, vec2(118., action.height()));
                text(
                    ui,
                    fix.center(),
                    Align2::CENTER_CENTER,
                    "Отключить мод",
                    font(SEMI, 13.),
                    TINT,
                );
                if press(ui, fix, "disable-bonus", 6)
                    .on_hover_text(&m.title)
                    .clicked()
                {
                    self.disable_bonus(ui, &m.id);
                }
            }
            let close =
                Rect::from_center_size(action.right_center() - vec2(15., 0.), Vec2::splat(30.));
            icon(ui, &self.art.ic_close, close.center(), 16., MUTED);
            if hit(ui, close, "dismiss", 15)
                .on_hover_text("Скрыть сообщение")
                .clicked()
            {
                self.status.clear();
                self.failed = false;
            }
        } else {
            let label = if ready {
                "Папка игры"
            } else {
                "Выбрать сборку"
            };
            centered(
                ui,
                action,
                &self.art.launcher_cache,
                17.,
                8.,
                label,
                font(SEMI, 13.),
                TINT,
                TINT,
            );
            if hit(ui, action, "folder", 6).clicked() {
                if ready {
                    self.open_folder();
                } else {
                    self.dialog = Some(Dialog::Setup);
                }
            }
        }
        if self.busy {
            let track = Rect::from_min_size(inner.min, vec2(inner.width(), 4.));
            ui.painter().rect_filled(track, 3, FIELD);
            let goal = self.progress;
            let p = ctx.animate_value_with_time("progress".into(), goal.clamp(0., 1.), 0.18);
            let mut filled = track;
            filled.set_width(track.width() * p);
            if p > 0. {
                ui.painter().rect_filled(filled, 3, ACCENT);
            }
            let phase = ctx.input(|i| i.time as f32 * 0.7).fract();
            let clip = if goal == 0. { track } else { filled };
            let x = track.left() - 100. + (track.width() + 200.) * phase;
            let mut light = Mesh::default();
            for (dx, a) in [(-100., 0.), (0., 0.84), (100., 0.)] {
                for y in [track.top(), track.bottom()] {
                    light.colored_vertex(pos2(x + dx, y), rgb(0xffc873).gamma_multiply(a));
                }
            }
            for j in [0, 2] {
                light.add_triangle(j, j + 1, j + 2);
                light.add_triangle(j + 1, j + 2, j + 3);
            }
            ui.painter().with_clip_rect(clip).add(light);
            ctx.request_repaint();
        }
        let mut x = inner.right() - 292.;
        for (name, image, url, width) in [
            (
                "Telegram",
                Some(&self.art.launcher_telegram),
                hosts::CHANNEL,
                110.,
            ),
            ("VK", None, hosts::VK, 52.),
            (hosts::LABEL, None, hosts::SITE, 106.),
        ] {
            let link = Rect::from_min_size(pos2(x, inner.center().y - 18.), vec2(width, 36.));
            let color = if ui.rect_contains_pointer(link) {
                WHITE
            } else {
                TEXT2.gamma_multiply(0.8)
            };
            if let Some(icon) = image {
                centered(ui, link, icon, 16., 7., name, font(SEMI, 13.), color, color);
            } else {
                text(
                    ui,
                    link.center() - vec2(if url == hosts::SITE { 8. } else { 0. }, 0.),
                    Align2::CENTER_CENTER,
                    name,
                    font(SEMI, 13.),
                    color,
                );
                if url == hosts::SITE {
                    let tip = link.center() + vec2(33., -4.);
                    ui.painter()
                        .line_segment([tip - vec2(8., -8.), tip], (1.5, color));
                    ui.painter().add(Shape::line(
                        vec![tip - vec2(7., 0.), tip, tip + vec2(0., 7.)],
                        (1.5, color),
                    ));
                }
            }
            if hit(ui, link, name, 6).on_hover_text(url).clicked() {
                hosts::open(ctx, url);
            }
            x += width + 12.;
        }
    }

    fn home_screen(&mut self, ui: &mut Ui) {
        let window = ui.max_rect();
        let area = window.shrink2(vec2(margin(window), 0.));
        let width = 448.;
        let left = pos2(area.left(), area.center().y - 218.);
        let news_area = Rect::from_min_max(
            left + vec2(width + 32., 0.),
            area.right_center() + vec2(0., 218.),
        );
        let news = feed::preview(ui, &self.art, self.feed.as_ref(), news_area);
        // One event ends level with the news cards. More of them grow down to the status bar,
        // and only then the list scrolls.
        let top = left.y + 362.;
        let events =
            feed::events_height(self.feed.as_ref()).min((window.bottom() - top - 16.).max(74.));
        let strip = Rect::from_min_size(pos2(left.x, top), vec2(width, events));
        let form = strip.top() - left.y - 128.;
        feed::events(ui, self.feed.as_ref(), strip);
        // One line, as in the site hero.
        let brand = block(
            ui,
            "Brentwood ",
            font(EXTRA, 50.),
            WHITE,
            f32::INFINITY,
            1,
            0.,
        );
        let y = 17. - brand.size().y / 2.;
        text(
            ui,
            left + vec2(brand.size().x, y),
            Align2::LEFT_TOP,
            "Project",
            font(EXTRA, 50.),
            TINT,
        );
        ui.painter().galley(left + vec2(0., y), brand, WHITE);
        let title = Rect::from_min_size(left - vec2(0., 17.), vec2(width, 68.));
        if press(ui, title, "site", 6)
            .on_hover_text(hosts::LABEL)
            .clicked()
        {
            hosts::open(ui.ctx(), hosts::SITE);
        }
        let copy = block(
            ui,
            "Погрузись в атмосферу заката Лос-Сантоса. Полностью ролевой сервер с максимальной свободой действий.",
            font(MEDIUM, 18.),
            WHITE.gamma_multiply(0.9),
            width,
            3,
            3.,
        );
        ui.painter().galley(left + vec2(0., 74.), copy, WHITE);

        let a = &self.art;
        let mut controls =
            ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(left, vec2(width, 436.))));
        if self.busy {
            controls.disable();
        }
        let parent = &*ui;
        let ui = &mut controls;
        let nick_rect = Rect::from_min_size(left + vec2(0., form), vec2(width - 180., 48.));
        let nick = input(
            ui,
            nick_rect,
            "nickname",
            &mut self.profile.nick,
            "Ник аккаунта",
            &a.launcher_user,
            false,
        );
        let enter = ui.input(|i| i.key_pressed(Key::Enter))
            && (nick.lost_focus() || ui.memory(|m| m.focused().is_none()));
        nick.clone()
            .on_hover_text("3–24 символа · Латиница, цифры и _ [ ] ( ) . $ @ =");
        let history =
            Rect::from_center_size(nick_rect.right_center() - vec2(21., 0.), Vec2::splat(36.));
        icon(ui, &a.launcher_down, history.center(), 16., MUTED);
        let popup = nick.id.with("history");
        let button = hit(ui, history, "nick-list", 6).on_hover_text("Использованные ники");
        let filtered = popup.with("filtered");
        let query = self.profile.nick.trim().to_ascii_lowercase();
        let matches = |name: &str| name.to_ascii_lowercase().contains(&query);
        if button.clicked() {
            let was_filtered = ui.data(|d| d.get_temp::<bool>(filtered).unwrap_or(false));
            ui.data_mut(|d| d.insert_temp(filtered, false));
            ui.memory_mut(|m| {
                if was_filtered {
                    m.open_popup(popup)
                } else {
                    m.toggle_popup(popup)
                }
            });
        } else if nick.changed() {
            ui.data_mut(|d| d.insert_temp(filtered, true));
            if self.profile.nicks.iter().any(|n| matches(n)) {
                ui.memory_mut(|m| m.open_popup(popup));
            } else if ui.memory(|m| m.is_popup_open(popup)) {
                ui.memory_mut(|m| m.close_popup());
            }
        }
        if enter && ui.memory(|m| m.is_popup_open(popup)) {
            ui.memory_mut(|m| m.close_popup());
        }
        let filter = ui.data(|d| d.get_temp::<bool>(filtered).unwrap_or(false));
        let typed = nick.changed();
        let mut change = None;
        let mut anchor = button;
        anchor.rect = nick_rect;
        popup_above_or_below_widget(
            ui,
            popup,
            &anchor,
            AboveOrBelow::Above,
            PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                if self.profile.nicks.is_empty() {
                    ui.label("Здесь появятся ники после игры");
                }
                ScrollArea::vertical().max_height(190.).show(ui, |ui| {
                    for (i, name) in self.profile.nicks.iter().enumerate() {
                        if filter && !matches(name) {
                            continue;
                        }
                        let row = space(ui, 36.);
                        let delete = Rect::from_center_size(
                            row.right_center() - vec2(18., 0.),
                            Vec2::splat(32.),
                        );
                        let pick = Rect::from_min_max(row.min, delete.left_bottom());
                        single(
                            ui,
                            pick.left_center() + vec2(8., 0.),
                            pick.width() - 14.,
                            name,
                            font(MEDIUM, 14.),
                            if *name == self.profile.nick {
                                TINT
                            } else {
                                WHITE
                            },
                        );
                        icon(ui, &a.ic_close, delete.center(), 16., MUTED);
                        if hit(ui, pick, ("pick", i), 6).on_hover_text(name).clicked() {
                            change = Some((i, false));
                        }
                        if hit(ui, delete, ("forget", i), 6)
                            .on_hover_text("Удалить из списка")
                            .clicked()
                        {
                            change = Some((i, true));
                        }
                    }
                });
            },
        );
        let server = Rect::from_min_size(left + vec2(0., form + 60.), vec2(width - 180., 48.));
        fill(ui, server, 10, GLASS, LINE);
        icon(
            ui,
            &a.ic_server,
            server.left_center() + vec2(28., 0.),
            20.,
            MUTED,
        );
        single(
            ui,
            server.left_center() + vec2(50., 0.),
            server.width() - 92.,
            &self.profile.server,
            font(MEDIUM, 16.),
            TEXT2,
        );
        icon(
            ui,
            &a.launcher_down,
            server.right_center() - vec2(21., 0.),
            16.,
            MUTED,
        );
        if hit(ui, server, "server", 6)
            .on_hover_text("Изменить адрес и пароль сервера")
            .clicked()
        {
            self.dialog = Some(Dialog::Server {
                address: self.profile.server.clone(),
                password: self.profile.password.clone(),
                error: String::new(),
            });
        }
        let play = Rect::from_min_size(nick_rect.right_top() + vec2(12., 0.), vec2(168., 48.));
        let running = self.running.is_some() || self.launching;
        let play_ui = if running { parent } else { &*ui };
        let face = if running {
            raised(play_ui, play, "stop", [DANGER, DANGER_HOVER, DANGER_HOVER])
        } else {
            primary(play_ui, play, "play")
        };
        let label = if running { WHITE } else { ON_ACCENT };
        centered(
            play_ui,
            face,
            if running {
                &a.ic_close
            } else {
                &a.launcher_play
            },
            16.,
            8.,
            if running {
                "Остановить"
            } else if self.busy {
                "Подождите…"
            } else {
                "Играть"
            },
            font(BOLD, 16.),
            label,
            label,
        );
        let start = press(play_ui, play, "play", 12)
            .on_hover_text(if running {
                "Остановить"
            } else {
                "Играть  ·  Enter"
            })
            .on_disabled_hover_text("Дождитесь завершения операции")
            .clicked()
            || (enter && !running);
        let help = Rect::from_min_size(server.right_top() + vec2(12., 0.), vec2(168., 40.));
        text(
            ui,
            help.center(),
            Align2::CENTER_CENTER,
            "Не запускается игра?",
            font(MEDIUM, 14.),
            TEXT2.gamma_multiply(0.8),
        );
        if hit(ui, help, "help", 6).clicked() {
            self.dialog = Some(Dialog::Help);
        }
        if typed {
            self.store();
        }
        if let Some((i, remove)) = change {
            if remove {
                let name = self.profile.nicks.remove(i);
                if self.profile.nick.trim().eq_ignore_ascii_case(&name) {
                    self.profile.nick.clear();
                }
            } else {
                self.profile.nick = self.profile.nicks[i].clone();
            }
            ui.memory_mut(|m| m.close_popup());
            self.store();
        }
        if news {
            self.navigate(Page::News);
        }
        if (self.busy && !running) || self.dialog.is_some() || !start {
            return;
        }
        if self.launching {
            self.stopped
                .store(true, std::sync::atomic::Ordering::Release);
            self.status = "Останавливаем запуск…".into();
        } else if running {
            self.dialog = Some(Dialog::Stop);
        } else if !self.available {
            self.dialog = Some(Dialog::Setup);
        } else {
            self.profile.remember_nick();
            self.store();
            let p = self.profile.clone();
            let home = self.home.clone();
            self.stopped = Default::default();
            let control = crate::install::Control {
                stop: self.stopped.clone(),
                ..Default::default()
            };
            let tx = self.tx.clone();
            self.launching = true;
            self.start(ui, move |progress| {
                progress("Проверяем мастер-скрипт", 0.);
                let _script = crate::download::refresh_script(&p.folder);
                #[cfg(windows)]
                if let Err(e) = _script {
                    crate::launch::log(&home, format_args!("Мастер-скрипт не обновлён: {e:#}"));
                }
                let (message, game, previous) = p.launch(&home, progress, &control)?;
                let _ = tx.send(crate::Message::Started(
                    game,
                    crate::LaunchContext {
                        password: p.password,
                        previous,
                    },
                ));
                Ok((message, None))
            });
        }
    }

    fn modal(&mut self, parent: &Ui, t: f32) {
        if self.closing && t <= 0. {
            self.dialog = None;
            self.closing = false;
            return;
        }
        let ctx = parent.ctx();
        let ready = !self.profile.folder.as_os_str().is_empty();
        let a = &self.art;
        enum Action {
            Bonus(crate::settings::Switch),
            Update,
            Save,
            Pick,
            Download,
            Install(crate::install::Job),
            Cancel(bool),
            Open,
            Verify,
            Stop,
        }
        let mut action = None;
        let mut close = false;
        let Some(dialog) = self.dialog.as_mut() else {
            return;
        };
        let (name, title, h) = match dialog {
            Dialog::Server { .. } => ("server-dialog", server_name(&self.profile.server), 372.),
            Dialog::Bonus(req) => (
                "bonus-dialog",
                req.title(),
                164. + req.body(parent).size().y,
            ),
            Dialog::Changes(Changes::History) => ("history", "История изменений", 520.),
            Dialog::Changes(Changes::Release {
                update,
                notes: list,
            }) => (
                "changes",
                if update.is_some() {
                    "Доступно обновление"
                } else {
                    "Лаунчер обновлён"
                },
                190. + notes(parent, Pos2::ZERO, 592., list, false).min(330.),
            ),
            Dialog::Crash { .. } => (
                "crash",
                "Отчёт о сбое",
                (parent.ctx().screen_rect().height() - 80.).min(620.),
            ),
            Dialog::Stop => ("stop-dialog", "Остановить игру?", 180.),
            Dialog::Transfer(t) => (
                "transfer",
                if t.cancel {
                    "Отменить установку?"
                } else if self.busy {
                    "Установка сборки"
                } else if self.failed {
                    "Загрузка прервана"
                } else {
                    "Загрузка на паузе"
                },
                286.,
            ),
            Dialog::Destination(_) => ("install-path", "Установка сборки", 286.),
            Dialog::Setup => ("setup-dialog", "Выберите сборку", 235.),
            Dialog::Help => (
                "help-dialog",
                "Не запускается игра?",
                if ready { 373. } else { 304. },
            ),
        };
        let title = title.to_owned();
        let id = Id::new(name);
        let modal = Modal::new(id)
            .area(Modal::default_area(id).fade_in(false))
            .frame(Frame::NONE)
            .backdrop_color(Color32::TRANSPARENT)
            .show(ctx, |ui| {
                ui.set_opacity(t);
                if self.closing {
                    ui.disable();
                }
                let width = if matches!(
                    dialog,
                    Dialog::Destination(_)
                        | Dialog::Transfer(_)
                        | Dialog::Changes(_)
                        | Dialog::Crash { .. }
                ) {
                    644.
                } else {
                    458.
                };
                let r = ui.allocate_space(vec2(width, h)).1;
                fill(ui, r, 16, PANEL, GLASS_LINE);
                single(
                    ui,
                    r.min + vec2(26., 42.),
                    r.width() - 100.,
                    &title,
                    font(BOLD, 20.),
                    WHITE,
                );
                let x = Rect::from_center_size(r.right_top() + vec2(-38., 42.), Vec2::splat(36.));
                fill(ui, x, 6, PANEL, LINE);
                icon(ui, &a.ic_close, x.center(), 16., WHITE);
                close = hit(ui, x, "cancel", 6)
                    .on_hover_text("Закрыть  ·  Esc")
                    .clicked();
                if let Dialog::Transfer(t) = dialog {
                    let display = t.job.dest.to_string_lossy();
                    single(
                        ui,
                        r.min + vec2(26., 82.),
                        592.,
                        &display,
                        font(MEDIUM, 14.),
                        MUTED,
                    );
                    ui.interact(
                        Rect::from_min_size(r.min + vec2(26., 68.), vec2(592., 28.)),
                        "full-path".into(),
                        Sense::hover(),
                    )
                    .on_hover_text(display.as_ref());
                    let extracting = self.busy
                        && t.control
                            .extracting
                            .load(std::sync::atomic::Ordering::Acquire);
                    let progress = self.progress.clamp(0., 1.);
                    let track = Rect::from_min_size(r.min + vec2(26., 116.), vec2(592., 8.));
                    ui.painter().rect_filled(track, 4, LINE);
                    let mut bar = track;
                    bar.set_width(track.width() * progress);
                    ui.painter().rect_filled(bar, 4, TINT);
                    let status = if t.cancel {
                        "Сохранить загруженные файлы для продолжения?".to_owned()
                    } else if self.busy || self.failed {
                        self.status.clone()
                    } else {
                        format!(
                            "Сохранено {} из {} МБ",
                            t.job.saved() / 1048576,
                            crate::install::asset().size / 1048576
                        )
                    };
                    single(
                        ui,
                        r.min + vec2(26., 151.),
                        515.,
                        &status,
                        font(SEMI, 14.),
                        WHITE,
                    );
                    text(
                        ui,
                        r.min + vec2(618., 151.),
                        Align2::RIGHT_CENTER,
                        &format!("{:.0}%", progress * 100.),
                        font(BOLD, 14.),
                        TINT,
                    );
                    if t.cancel {
                        if self.busy {
                            single(
                                ui,
                                r.min + vec2(26., 192.),
                                592.,
                                "Завершаем операцию…",
                                font(MEDIUM, 14.),
                                MUTED,
                            );
                        } else {
                            if button(ui, r, 26., 218., 172., "Назад", false) {
                                t.cancel = false;
                            }
                            if button(ui, r, 210., 218., 190., "Удалить", false) {
                                action = Some(Action::Cancel(true));
                            }
                            if button(ui, r, 412., 218., 206., "Сохранить", true) {
                                action = Some(Action::Cancel(false));
                            }
                        }
                    } else {
                        if !self.busy {
                            single(
                                ui,
                                r.min + vec2(26., 183.),
                                592.,
                                "Можно закрыть лаунчер и продолжить позже",
                                font(MEDIUM, 14.),
                                MUTED,
                            );
                        }
                        if button(ui, r, 26., 218., 220., "Отменить", false) {
                            t.control.pause();
                            t.cancel = true;
                        }
                        if self.busy {
                            if !extracting && button(ui, r, 258., 218., 360., "Пауза", true) {
                                t.control.pause();
                            }
                        } else if button(ui, r, 258., 218., 360., "Продолжить", true) {
                            match t.job.resume() {
                                Ok(()) => action = Some(Action::Install(t.job.clone())),
                                Err(e) => {
                                    self.failed = true;
                                    self.status = e.to_string();
                                }
                            }
                        }
                    }
                } else if let Dialog::Destination(dest) = dialog {
                    let pos = r.min + vec2(26., 77.);
                    text(
                        ui,
                        pos,
                        Align2::LEFT_TOP,
                        "Путь к новой папке игры",
                        font(SEMI, 14.),
                        MUTED,
                    );
                    let field = Rect::from_min_size(pos + vec2(0., 26.), vec2(474., 48.));
                    let mut changed = input(
                        ui,
                        field,
                        "install-dir",
                        &mut dest.path,
                        "Полный путь",
                        &a.launcher_cache,
                        false,
                    )
                    .on_hover_text(&dest.path)
                    .changed();
                    if button(ui, r, 512., 103., 106., "Обзор", false) {
                        if let Some(dir) = rfd::FileDialog::new()
                            .set_title("Родительская папка для GTA_CORP")
                            .pick_folder()
                        {
                            dest.path = dir.join("GTA_CORP").to_string_lossy().into_owned();
                            changed = true;
                        }
                    }
                    let path = std::path::PathBuf::from(&dest.path);
                    if changed {
                        dest.space = crate::install::space(&path);
                        dest.error.clear();
                    }
                    let info = match &dest.space {
                        Ok(bytes) => format!(
                            "Свободно {:.1} ГБ   ·   Требуется 2,9 ГБ   ·   Загрузка 0,63 ГБ",
                            *bytes as f64 / 1073741824.
                        ),
                        Err(e) => e.to_string(),
                    };
                    single(
                        ui,
                        r.min + vec2(26., 174.),
                        592.,
                        &info,
                        font(MEDIUM, 14.),
                        TINT,
                    );
                    single(
                        ui,
                        r.min + vec2(26., 198.),
                        592.,
                        &dest.error,
                        font(SEMI, 13.),
                        rgb(0xe5b93a),
                    );
                    if button(ui, r, 26., 218., 178., "Отмена", false) {
                        close = true;
                    }
                    if button(ui, r, 216., 218., 402., "Подтвердить и скачать", true)
                    {
                        match crate::install::Job::begin(&self.home, path) {
                            Ok(job) => action = Some(Action::Install(job)),
                            Err(e) => dest.error = e.to_string(),
                        }
                    }
                } else if let Dialog::Changes(view) = dialog {
                    let top = if let Changes::Release { update, .. } = view {
                        let version = update.as_deref().unwrap_or(env!("CARGO_PKG_VERSION"));
                        text(
                            ui,
                            r.min + vec2(26., 78.),
                            Align2::LEFT_CENTER,
                            &format!("Что нового в версии {version}"),
                            font(SEMI, 14.),
                            TINT,
                        );
                        102.
                    } else {
                        68.
                    };
                    let area = Rect::from_min_max(r.min + vec2(26., top), r.max - vec2(26., 82.));
                    let mut child = ui.new_child(UiBuilder::new().max_rect(area));
                    let mut list = scroll(name);
                    if matches!(view, Changes::History) {
                        scrollbar(&mut child, 8.);
                        list = list.scroll_bar_visibility(
                            scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                        );
                    }
                    list.max_height(area.height()).show(&mut child, |ui| {
                        let show_notes = |ui: &mut Ui, list: &[String]| {
                            let width = ui.available_width();
                            let height = notes(ui, Pos2::ZERO, width, list, false);
                            let origin = space(ui, height).min;
                            notes(ui, origin, width, list, true);
                        };
                        match view {
                            Changes::Release { notes, .. } => show_notes(ui, notes),
                            Changes::History => {
                                for entry in crate::changes::entries() {
                                    let version = entry.version.to_string();
                                    let marker = if version == env!("CARGO_PKG_VERSION") {
                                        "  ·  Установлена"
                                    } else {
                                        ""
                                    };
                                    let heading = space(ui, 36.);
                                    text(
                                        ui,
                                        heading.left_center(),
                                        Align2::LEFT_CENTER,
                                        &format!("Версия {version}{marker}"),
                                        font(SEMI, 16.),
                                        TINT,
                                    );
                                    show_notes(ui, &entry.notes);
                                }
                            }
                        }
                    });
                    if matches!(
                        view,
                        Changes::Release {
                            update: Some(_),
                            ..
                        }
                    ) {
                        if button(ui, r, 26., h - 68., 190., "Позже", false) {
                            close = true;
                        }
                        if button(ui, r, 232., h - 68., 386., "Обновить", true) {
                            action = Some(Action::Update);
                        }
                    } else if button(ui, r, 26., h - 68., 592., "Понятно", true) {
                        close = true;
                    }
                } else if let Dialog::Crash { path, text: report } = dialog {
                    let area = Rect::from_min_max(r.min + vec2(26., 76.), r.max - vec2(26., 82.));
                    fill(ui, area, 9, FIELD, LINE);
                    let mut child = ui.new_child(UiBuilder::new().max_rect(area.shrink(12.)));
                    scrollbar(&mut child, 8.);
                    child.visuals_mut().override_text_color = Some(TEXT2);
                    ScrollArea::vertical()
                        .id_salt("crash-text")
                        .auto_shrink([false, false])
                        .show(&mut child, |ui| {
                            // Read-only, but the text can be selected.
                            ui.add(
                                TextEdit::multiline(&mut report.as_str())
                                    .frame(false)
                                    .margin(Margin::ZERO)
                                    .font(font(REGULAR, 13.))
                                    .desired_width(f32::INFINITY),
                            );
                        });
                    if button(ui, r, 26., h - 68., 290., "Открыть папку", false) {
                        if let Some(dir) = path.parent() {
                            open_folder(dir);
                        }
                    }
                    if button(ui, r, 328., h - 68., 290., "Скопировать", true) {
                        ui.ctx().copy_text(report.clone());
                        self.failed = false;
                        self.status = "Отчёт о сбое скопирован".into();
                        close = true;
                    }
                } else if let Dialog::Bonus(req) = dialog {
                    let g = req.body(ui);
                    ui.painter().galley(r.min + vec2(26., 75.), g, WHITE);
                    if button(ui, r, 26., h - 68., 190., "Отмена", false) {
                        close = true;
                    }
                    if button(
                        ui,
                        r,
                        232.,
                        h - 68.,
                        200.,
                        if req.conflicts.is_empty() {
                            "Включить"
                        } else {
                            "Переключить"
                        },
                        true,
                    ) {
                        action = Some(Action::Bonus(req.clone()));
                    }
                } else if matches!(dialog, Dialog::Stop) {
                    text(
                        ui,
                        r.min + vec2(26., 82.),
                        Align2::LEFT_CENTER,
                        "Завершить GTA San Andreas?",
                        font(MEDIUM, 14.),
                        MUTED,
                    );
                    for (i, label) in ["Отмена", "Остановить"].into_iter().enumerate()
                    {
                        let button = Rect::from_min_size(
                            r.min + vec2(26. + 209. * i as f32, 110.),
                            vec2(197., 46.),
                        );
                        if i == 0 {
                            fill(ui, button, 6, FIELD, GLASS_LINE);
                        } else {
                            ui.painter().rect_filled(button, 9, DANGER);
                        }
                        text(
                            ui,
                            button.center(),
                            Align2::CENTER_CENTER,
                            label,
                            font(BOLD, 14.),
                            WHITE,
                        );
                        if hit(ui, button, label, 6).clicked() {
                            if i == 0 {
                                close = true;
                            } else {
                                action = Some(Action::Stop);
                            }
                        }
                    }
                } else if let Dialog::Server {
                    address,
                    password,
                    error,
                } = dialog
                {
                    let mut save = false;
                    for (y, label, value, hint, img, masked) in [
                        (
                            82.,
                            "IP:порт",
                            address as &mut String,
                            game::SERVER,
                            &a.ic_server,
                            false,
                        ),
                        (
                            174.,
                            "Пароль сервера",
                            password as &mut String,
                            "Необязательно",
                            &a.ic_password_on,
                            true,
                        ),
                    ] {
                        let pos = r.min + vec2(26., y);
                        text(ui, pos, Align2::LEFT_TOP, label, font(SEMI, 13.), MUTED);
                        let field =
                            Rect::from_min_size(pos + vec2(0., 24.), vec2(r.width() - 52., 52.));
                        let response = input(ui, field, label, value, hint, img, masked);
                        if response.changed() {
                            error.clear();
                        }
                        save |= response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    }
                    text(
                        ui,
                        r.min + vec2(26., 274.),
                        Align2::LEFT_CENTER,
                        error,
                        font(SEMI, 13.),
                        TINT,
                    );
                    if button(ui, r, 26., 296., 197., "Сбросить IP и пароль", false)
                    {
                        *address = game::SERVER.into();
                        password.clear();
                        error.clear();
                    }
                    if button(ui, r, 235., 296., 197., "Сохранить", true) {
                        save = true;
                    }
                    if save && !self.closing {
                        match game::server_parts(address) {
                            Ok(_) => {
                                self.profile.server = address.trim().into();
                                self.profile.password = std::mem::take(password);
                                action = Some(Action::Save);
                            }
                            Err(e) => *error = e.to_string(),
                        }
                    }
                } else {
                    let area = Rect::from_min_max(r.min + vec2(20., 78.), r.max - vec2(20., 20.));
                    let mut list = ui.new_child(UiBuilder::new().max_rect(area));
                    let ui = &mut list;
                    let help = matches!(dialog, Dialog::Help);
                    fill(ui, area, 12, BG, LINE);
                    if row(
                        ui,
                        a,
                        &a.launcher_cache,
                        if help {
                            "Выбрать папку игры"
                        } else {
                            "Своя сборка"
                        },
                        "Укажите папку с gta_sa.exe и samp.dll",
                    )
                    .clicked()
                    {
                        action = Some(Action::Pick);
                    }
                    divider(ui);
                    if help {
                        ui.scope(|ui| {
                            if !ready {
                                ui.disable();
                            }
                            if row(
                                ui,
                                a,
                                &a.launcher_info,
                                "Проверить файлы",
                                if !ready {
                                    "Сначала выберите папку игры"
                                } else if self.profile.standard {
                                    "Файлы игры и мастер-скрипт Brentwood Project"
                                } else {
                                    "Проверка gta_sa.exe и samp.dll"
                                },
                            )
                            .on_disabled_hover_text("Укажите папку игры для проверки")
                            .clicked()
                            {
                                action = Some(Action::Verify);
                            }
                        });
                        divider(ui);
                        if ready {
                            if row(
                                ui,
                                a,
                                &a.launcher_cache,
                                "Открыть папку игры",
                                "Показать файлы в проводнике",
                            )
                            .clicked()
                            {
                                action = Some(Action::Open);
                            }
                            divider(ui);
                        }
                    }
                    let (title, hint) = if help && ready {
                        ("Переустановить игру", "Стандартная сборка в новой папке")
                    } else {
                        ("Стандартная сборка", "Скачать 0,63 ГБ  ·  На диске 2,9 ГБ")
                    };
                    if row(ui, a, &a.download, title, hint).clicked() {
                        action = Some(Action::Download);
                    }
                }
            });
        let center = ctx.screen_rect().center().to_vec2();
        let scale = 0.95 + 0.05 * t;
        ctx.transform_layer_shapes(
            modal.response.layer_id,
            emath::TSTransform::new(center * (1. - scale), scale),
        );
        if self.closing {
            return;
        }
        if let Dialog::Transfer(t) = dialog {
            if let Some(Action::Cancel(delete)) = action {
                match t.job.finish(&self.home, delete) {
                    Ok(()) => {
                        self.dialog = None;
                        self.failed = false;
                        self.status = if delete {
                            "Загрузка отменена"
                        } else {
                            "Для продолжения выберите тот же путь"
                        }
                        .into();
                    }
                    Err(e) => {
                        self.failed = true;
                        self.status = e.to_string();
                        t.cancel = false;
                    }
                }
                return;
            }
            if close {
                t.cancel = !t.cancel;
                if t.cancel {
                    t.control.pause();
                }
            }
            if action.is_none() {
                return;
            }
        }
        if close || modal.should_close() || action.is_some() {
            self.closing = true;
            ctx.request_repaint();
            match action {
                Some(Action::Bonus(req)) => self.switch_bonus(parent, req),
                Some(Action::Update) => self.install_update(parent),
                Some(Action::Pick) => self.pick_folder(),
                Some(Action::Download) => self.download_game(),
                Some(Action::Install(job)) => self.start_install(parent, job),
                Some(Action::Open) => self.open_folder(),
                Some(Action::Save) => self.store(),
                Some(Action::Stop) => {
                    if let Some(game) = &self.running {
                        match game.stop(&self.stopped) {
                            Ok(()) => {
                                self.running = None;
                                self.launch_context = None;
                                self.memory = None;
                                self.game_visible = false;
                                self.failed = false;
                                self.status.clear();
                            }
                            Err(e) => {
                                self.failed = true;
                                self.status = format!("Не удалось остановить игру · {e}");
                            }
                        }
                    }
                }
                Some(Action::Verify) => {
                    let p = self.profile.clone();
                    self.start(parent, move |progress| {
                        p.verify(progress)?;
                        Ok(("Основные файлы игры проверены".into(), None))
                    });
                }
                _ => {}
            }
        }
    }
}
