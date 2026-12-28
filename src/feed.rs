mod sources;
use crate::ui::*;
use chrono::{DateTime, Datelike, FixedOffset, Local, Utc};
use eframe::egui::*;
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::Path,
    sync::{Arc, OnceLock},
    time::Duration,
};

#[derive(Default)]
pub struct Feed {
    posts: Vec<Post>,
    events: Option<Vec<Event>>,
    stale: bool,
    // Cached posts are on screen while the first refresh is running.
    pending: bool,
}
#[derive(Deserialize)]
struct Response {
    data: Events,
}
#[derive(Deserialize)]
struct Events {
    events: Vec<Event>,
}
#[derive(Deserialize, Serialize)]
struct Post {
    #[serde(default)]
    brentwood: bool,
    id: u64,
    text: String,
    published_at: i64,
    cover: Option<String>,
    #[serde(skip)]
    texture: Lazy<TextureHandle>,
}

type Lazy<T> = OnceLock<Arc<OnceLock<Option<T>>>>;

fn request<'a, T: Send + Sync + 'static>(
    slot: &'a Lazy<T>,
    ctx: &Context,
    load: impl FnOnce(&Context) -> anyhow::Result<T> + Send + 'static,
) -> &'a OnceLock<Option<T>> {
    slot.get_or_init(|| {
        let result = Arc::new(OnceLock::new());
        let output = result.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = output.set(load(&ctx).ok());
            ctx.request_repaint();
        });
        result
    })
}

fn fetch(url: &str) -> anyhow::Result<Vec<u8>> {
    let load = |url: &str, timeout| -> anyhow::Result<Vec<u8>> {
        let response = hosts::direct()?.get(url).timeout(timeout).send()?;
        hosts::binary(&response)?;
        let mut data = Vec::new();
        response.take(5_000_001).read_to_end(&mut data)?;
        anyhow::ensure!(data.len() <= 5_000_000 && image::guess_format(&data).is_ok());
        Ok(data)
    };
    if let Some(url) = hosts::site_image(url) {
        hosts::fallback(&url, load)
    } else {
        anyhow::ensure!(hosts::telegram_image(url));
        load(url, Duration::from_secs(12))
    }
}

fn cover_texture(ctx: &Context, url: &str) -> anyhow::Result<TextureHandle> {
    let mut reader =
        image::ImageReader::new(std::io::Cursor::new(fetch(url)?)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 << 20);
    reader.limits(limits);
    let mut image = reader.decode()?.thumbnail(1200, 800).to_rgba8();
    warm(&mut image, 4);
    let size = [image.width() as usize, image.height() as usize];
    Ok(ctx.load_texture(
        "news",
        ColorImage::from_rgba_unmultiplied(size, &image),
        TextureOptions::LINEAR,
    ))
}
#[derive(Deserialize)]
struct Event {
    title: String,
    starts_at: i64,
    #[serde(default)]
    ends_at: Option<i64>,
}
use crate::hosts::{self, CHANNEL};

// Leave room for the local UTC offset even for malformed cached or API timestamps.
fn timestamp(seconds: i64) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(seconds, 0).filter(|date| (1970..=9999).contains(&date.year()))
}
fn fetch_events() -> anyhow::Result<Vec<Event>> {
    hosts::fallback(hosts::EVENTS, |url, timeout| {
        let response = hosts::direct()?
            .get(url)
            .timeout(timeout.min(Duration::from_secs(4)))
            .send()?;
        hosts::binary(&response)?;
        Ok(
            serde_json::from_reader::<_, Response>(response.take(2_000_000))?
                .data
                .events,
        )
    })
}
impl Feed {
    fn pictured(&self) -> (Vec<&Post>, bool) {
        let mut loading = false;
        let posts = self
            .posts
            .iter()
            .filter(|p| match p.texture.get().and_then(|t| t.get()) {
                Some(result) => result.is_some(),
                None => {
                    loading = true;
                    false
                }
            })
            .collect();
        (posts, loading)
    }

    fn reuse_covers(&mut self, previous: &Self) {
        for post in &mut self.posts {
            if let Some(old) = previous
                .posts
                .iter()
                .find(|p| p.id == post.id && p.cover == post.cover)
            {
                if old
                    .texture
                    .get()
                    .is_some_and(|t| matches!(t.get(), Some(Some(_))))
                {
                    post.texture = old.texture.clone();
                }
            }
        }
    }
    pub fn load(home: &Path) -> Self {
        std::thread::scope(|scope| {
            let events = scope.spawn(|| {
                fetch_events()
                    .inspect_err(|e| sources::log(home, format_args!("Events: {e:#}")))
                    .ok()
            });
            let posts = Self::news(home).unwrap_or_else(|e| {
                sources::log(home, format_args!("News: {e:#}. Keeping saved posts"));
                Vec::new()
            });
            Self {
                posts,
                events: events.join().unwrap_or_default(),
                stale: false,
                pending: false,
            }
        })
    }
    pub fn keep_saved(&mut self, previous: &mut Self) {
        if self.posts.is_empty() && !previous.posts.is_empty() {
            self.posts = std::mem::take(&mut previous.posts);
            self.stale = true;
        } else {
            self.reuse_covers(previous);
        }
    }
    pub fn prepare_text(&mut self, ctx: &Context) {
        // Some Telegram attachments have only a bare version as a caption.
        self.posts
            .retain(|p| semver::Version::parse(p.text.trim()).is_err());
        // egui draws individual outlines, without variation selectors or joined emoji.
        let face = font(MEDIUM, 14.);
        ctx.fonts(|fonts| {
            for s in self
                .posts
                .iter_mut()
                .map(|p| &mut p.text)
                .chain(self.events.iter_mut().flatten().map(|e| &mut e.title))
            {
                s.retain(|c| {
                    !matches!(c, '\u{fe0e}' | '\u{fe0f}' | '\u{200d}')
                        && (c < '\u{2000}' || fonts.has_glyph(&face, c))
                });
            }
        });
        for post in &mut self.posts {
            if let Some(url) = post.cover.clone() {
                request(&post.texture, ctx, move |ctx| cover_texture(ctx, &url));
            }
            let title = post.parts().0;
            if !title.chars().any(char::is_lowercase) {
                // Keep Latin names and short abbreviations such as ПК intact.
                let mut heading = String::new();
                for word in title.split_whitespace() {
                    if !heading.is_empty() {
                        heading.push(' ');
                    }
                    let short = matches!(
                        word,
                        "А" | "В"
                            | "И"
                            | "К"
                            | "О"
                            | "С"
                            | "У"
                            | "Я"
                            | "ДО"
                            | "ЗА"
                            | "ИЗ"
                            | "НА"
                            | "НЕ"
                            | "НО"
                            | "ОБ"
                            | "ОТ"
                            | "ПО"
                    ) && !heading.is_empty();
                    if short
                        || word
                            .chars()
                            .filter(|c| matches!(c, 'А'..='Я' | 'Ё'))
                            .count()
                            >= 3
                    {
                        let lower = word.to_lowercase();
                        if heading.is_empty() {
                            let mut chars = lower.chars();
                            heading.extend(chars.next().unwrap().to_uppercase());
                            heading.push_str(chars.as_str());
                        } else {
                            heading.push_str(&lower);
                        }
                    } else {
                        heading.push_str(word);
                    }
                }
                let end = post.text.find('\n').unwrap_or(post.text.len());
                post.text.replace_range(..end, &heading);
            }
        }
    }
}
impl Event {
    fn visible(&self, now: i64) -> bool {
        self.starts_at > 0
            && self.starts_at >= now - 10800
            && timestamp(self.starts_at).is_some()
            && self.ends_at.is_none_or(|end| end == 0 || end > now)
    }
    fn time_label(&self, today: chrono::NaiveDate) -> String {
        let Some(start) = timestamp(self.starts_at) else {
            return String::new();
        };
        let local = start.with_timezone(&Local);
        let mut label = local
            .format(if local.date_naive() == today {
                "%H:%M"
            } else {
                "%d.%m %H:%M"
            })
            .to_string();
        if let Some(end) = self
            .ends_at
            .filter(|&v| v > self.starts_at)
            .and_then(timestamp)
        {
            let end = end.with_timezone(&Local);
            label.push_str(
                &end.format(
                    if local.date_naive() == today || local.date_naive() == end.date_naive() {
                        "–%H:%M"
                    } else {
                        "–%d.%m %H:%M"
                    },
                )
                .to_string(),
            );
        }
        if local.offset().local_minus_utc() != 10800 {
            let msk = start.with_timezone(&FixedOffset::east_opt(10800).unwrap());
            label.push_str(&format!(" ({} по МСК)", msk.format("%H:%M")));
        }
        label
    }
}
#[test]
fn event_time_today_and_tomorrow() {
    let start = DateTime::from_timestamp(1717200000, 0)
        .unwrap()
        .with_timezone(&Local);
    let event = Event {
        title: String::new(),
        starts_at: start.timestamp(),
        ends_at: Some(start.timestamp() + 60),
    };
    let today = event.time_label(start.date_naive());
    assert!(today.starts_with(&start.format("%H:%M–").to_string()));
    let tomorrow = event.time_label(start.date_naive().pred_opt().unwrap());
    assert_eq!(tomorrow, format!("{} {today}", start.format("%d.%m")));
    if start.offset().local_minus_utc() != 10800 {
        assert!(today.ends_with("(03:00 по МСК)"));
    }
    let overnight = Event {
        ends_at: Some(event.starts_at + 86400),
        ..event
    };
    assert!(!overnight.time_label(start.date_naive()).contains('.'));
    assert!(timestamp(DateTime::<Utc>::MAX_UTC.timestamp()).is_none());
}
#[test]
fn visibility() {
    let e = Event {
        starts_at: 100,
        ends_at: None,
        title: String::new(),
    };
    assert!(e.visible(10900));
    assert!(!e.visible(10901));
    assert!(!Event {
        ends_at: Some(200),
        ..e
    }
    .visible(200));
}

impl Post {
    fn parts(&self) -> (&str, &str) {
        let s = self.text.trim();
        let (title, body) = s.split_once('\n').unwrap_or((s, ""));
        (
            if title.is_empty() {
                "Публикация в Telegram"
            } else {
                title.trim()
            },
            body.trim(),
        )
    }
    fn date(&self) -> String {
        let Some(date) = timestamp(self.published_at).filter(|_| self.published_at != 0) else {
            return "Новости проекта".into();
        };
        let date = date.with_timezone(&Local);
        let months = [
            "января",
            "февраля",
            "марта",
            "апреля",
            "мая",
            "июня",
            "июля",
            "августа",
            "сентября",
            "октября",
            "ноября",
            "декабря",
        ];
        format!(
            "{} {}, {}",
            date.day(),
            months[date.month0() as usize],
            date.format("%H:%M")
        )
    }
    fn has_cover(&self) -> bool {
        self.cover
            .as_deref()
            .is_some_and(|url| hosts::telegram_image(url) || hosts::site_image(url).is_some())
    }
    fn paint_cover(&self, ui: &Ui, rect: Rect) {
        if let Some(Some(image)) = self.texture.get().and_then(|slot| slot.get()) {
            let size = image.size_vec2();
            let uv = rect.size() / size;
            let crop = Rect::from_center_size(pos2(0.5, 0.5), uv / uv.max_elem());
            Image::new(image)
                .uv(crop)
                .corner_radius(CornerRadius {
                    nw: 12,
                    ne: 12,
                    sw: 0,
                    se: 0,
                })
                .paint_at(ui, rect);
        }
    }

    fn preview(&self, ui: &Ui, art: &Art, card: Rect, clickable: bool, slot: i32) {
        let active = clickable && ui.rect_contains_pointer(card);
        let over = ui
            .ctx()
            .animate_bool_responsive(ui.id().with(("over", self.id, slot)), active);
        let color = WHITE;
        let border = LINE.lerp_to_gamma(LINE_STRONG, over);
        let cover = Rect::from_min_size(
            card.min,
            vec2(card.width(), (card.width() * 9. / 16.).min(188.)),
        );
        ui.painter()
            .rect_filled(card, 12, PANEL.lerp_to_gamma(RAISED, over));
        self.paint_cover(ui, cover);
        ui.painter()
            .rect_stroke(card, 12, (1., border), StrokeKind::Inside);

        let (title, body) = self.parts();
        let origin = cover.left_bottom() + vec2(20., 18.);
        let width = card.width() - 40.;
        let heading = block(ui, title, font(BOLD, 16.), color, width, 2, 3.);
        let summary = block(ui, body, font(MEDIUM, 13.), MUTED, width, 3, 1.);
        ui.painter()
            .galley(origin + vec2(0., heading.size().y + 8.), summary, MUTED);
        ui.painter().galley(origin, heading, color);
        let footer = card.left_bottom() + vec2(20., -28.);
        text(
            ui,
            footer,
            Align2::LEFT_CENTER,
            &self.date(),
            font(MEDIUM, 12.),
            rgb(0x737373),
        );
        icon(
            ui,
            &art.launcher_telegram,
            footer + vec2(width - 9., 0.),
            18.,
            MUTED.lerp_to_gamma(TINT, over),
        );
        if clickable
            && hit(ui, card, ("post", self.id, slot), 12)
                .on_hover_text("Открыть публикацию в Telegram")
                .clicked()
        {
            self.open(ui);
        }
    }

    fn open(&self, ui: &Ui) {
        ui.ctx()
            .open_url(OpenUrl::new_tab(hosts::post(self.brentwood, self.id)));
    }

    fn show(&self, ui: &mut Ui, art: &Art, order: usize) {
        let (title, body) = self.parts();
        let id = ui.id().with(self.id);
        let open = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
        let w = ui.available_width() - 36.;
        let title = block(ui, title, font(BOLD, 16.), WHITE, w, usize::MAX, 3.);
        let body = (!body.is_empty()).then(|| {
            block(
                ui,
                body,
                font(REGULAR, 14.),
                MUTED,
                w,
                if open { usize::MAX } else { 3 },
                1.,
            )
        });
        let extra = ui.available_width() * 10. / 16.;
        // Expanding a post grows the card instead of jumping.
        let text_height = slide(
            ui.ctx(),
            id.with("height"),
            body.as_ref().map_or(0., |b| 10. + b.size().y),
        );
        let angle = slide(
            ui.ctx(),
            id.with("arrow"),
            if open { std::f32::consts::PI } else { 0. },
        );
        let height = extra + 18. + 15. + 6. + title.size().y + text_height + 6. + 48. + 8.;
        let r = space(ui, height);
        if !ui.is_rect_visible(r) {
            return;
        }
        let shown = reveal(ui.ctx(), order);
        ui.multiply_opacity(shown);
        let r = r.translate(vec2(0., 12. * (1. - shown)));
        fill(ui, r, 12, PANEL, LINE);
        let mut origin = r.min + vec2(18., 18.);
        let rect = Rect::from_min_size(r.min, vec2(r.width(), extra));
        self.paint_cover(ui, rect);
        origin.y += extra;
        text(
            ui,
            origin,
            Align2::LEFT_TOP,
            &self.date(),
            font(MEDIUM, 14.),
            TINT,
        );
        let body_pos = origin + vec2(0., 31. + title.size().y);
        ui.painter().galley(origin + vec2(0., 21.), title, WHITE);
        let footer = r.left_bottom() + vec2(18., -32.);
        if let Some(body) = body {
            if open || body.elided {
                let name = if open {
                    "Свернуть"
                } else {
                    "Развернуть"
                };
                let arrow = ui
                    .painter()
                    .text(footer, Align2::LEFT_CENTER, name, font(SEMI, 13.), TINT)
                    .right_center()
                    + vec2(13., 0.);
                Image::new(&art.launcher_down)
                    .tint(TINT)
                    .rotate(angle, Vec2::splat(0.5))
                    .paint_at(ui, Rect::from_center_size(arrow, Vec2::splat(14.)));
                if hit(
                    ui,
                    Rect::from_center_size(footer + vec2(53., 0.), vec2(126., 42.)),
                    id,
                    12,
                )
                .clicked()
                {
                    ui.data_mut(|d| d.insert_temp(id, !open));
                }
            }
            let clip = Rect::from_min_max(body_pos, pos2(r.right(), footer.y - 20.));
            ui.painter()
                .with_clip_rect(clip.intersect(ui.clip_rect()))
                .galley(body_pos, body, WHITE);
        }
        let link = Rect::from_center_size(r.right_bottom() - vec2(111., 32.), vec2(196., 42.));
        centered(
            ui,
            link,
            &art.launcher_telegram,
            16.,
            7.,
            "Перейти в Telegram",
            font(SEMI, 13.),
            MUTED,
            MUTED,
        );
        if hit(ui, link, id.with("link"), 12).clicked() {
            self.open(ui);
        }
    }
}

// Two or three 426-point cards, 24-point gaps and a 20-point scrollbar gutter.
pub fn news_width(window: f32) -> f32 {
    if window >= 1346. + 64. {
        1346.
    } else {
        896.
    }
}

pub fn news(ui: &mut Ui, art: &Art, feed: Option<&Feed>) {
    let action = Rect::from_min_size(
        ui.next_widget_position() + vec2(ui.available_width() - 200., -38.),
        vec2(200., 38.),
    );
    centered(
        ui,
        raised(ui, action, "submit", [WHITE, rgb(0xfff4e5), WHITE]),
        &art.launcher_suggest,
        16.,
        8.,
        "Предложить новость",
        font(SEMI, 14.),
        BG,
        BG,
    );
    if press(ui, action, "submit-news", 12)
        .on_hover_text("Предложить новость или рекламу в Telegram")
        .clicked()
    {
        ui.ctx().open_url(OpenUrl::new_tab(hosts::SUBMIT));
    }
    ui.add_space(10.);
    let (posts, loading) = feed.map(Feed::pictured).unwrap_or_default();
    if posts.is_empty() {
        ui.add_space(14.);
        let r = space(ui, 288.);
        empty_news(ui, art, r, loading || feed.is_none());
    } else if let Some(feed) = feed {
        if feed.stale && !feed.pending {
            ui.add_space(14.);
            let r = space(ui, 16.);
            text(
                ui,
                r.left_center(),
                Align2::LEFT_CENTER,
                "Сохранённые публикации",
                font(MEDIUM, 13.),
                MUTED,
            );
        }
        let cols = if ui.available_width() >= 1326. { 3 } else { 2 };
        for (line, row) in posts.chunks(cols).enumerate() {
            ui.add_space(20.);
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.x = 24.;
                ui.columns(cols, |columns| {
                    for (i, (col, post)) in columns.iter_mut().zip(row).enumerate() {
                        post.show(col, art, line * cols + i);
                    }
                });
            });
        }
        ui.add_space(24.);
        let row = space(ui, 56.);
        let button = Rect::from_center_size(row.center(), vec2(260., 56.));
        channel_card(ui, art, button, true, 0);
    }
}

fn channel_card(ui: &Ui, art: &Art, r: Rect, active: bool, slot: i32) {
    let center = r.center();
    let title = "Перейти в Telegram";
    if r.height() > 150. {
        fill(ui, r, 12, rgb(0x2a7bae), LINE);
        let badge = center - vec2(0., 42.);
        ui.painter().circle_filled(badge, 48., WHITE);
        icon(ui, &art.launcher_telegram, badge, 54., rgb(0x2a7bae));
        text(
            ui,
            center + vec2(0., 44.),
            Align2::CENTER_CENTER,
            title,
            font(BOLD, 24.),
            WHITE,
        );
        text(
            ui,
            center + vec2(0., 80.),
            Align2::CENTER_CENTER,
            hosts::HANDLE,
            font(MEDIUM, 16.),
            WHITE,
        );
    } else {
        centered(
            ui,
            primary(ui, r, "channel"),
            &art.launcher_telegram,
            22.,
            10.,
            title,
            font(BOLD, 16.),
            ON_ACCENT,
            ON_ACCENT,
        );
    }
    if active
        && hit(ui, r, ("channel", slot), 12)
            .on_hover_text(CHANNEL)
            .clicked()
    {
        ui.ctx().open_url(OpenUrl::new_tab(CHANNEL));
    }
}

fn empty_news(ui: &Ui, art: &Art, r: Rect, loading: bool) {
    fill(ui, r, 12, PANEL, LINE);
    let center = r.center();
    let badge = center - vec2(0., 78.);
    ui.painter()
        .circle_filled(badge, 30., ACCENT.gamma_multiply(0.35));
    icon(ui, &art.launcher_telegram, badge, 28., TINT);
    text(
        ui,
        center - vec2(0., 16.),
        Align2::CENTER_CENTER,
        if loading {
            "Загружаем новости…"
        } else {
            "Новости пока недоступны"
        },
        font(SEMI, 20.),
        WHITE,
    );
    if loading {
        return;
    }
    text(
        ui,
        center + vec2(0., 16.),
        Align2::CENTER_CENTER,
        "Читайте свежие публикации в Telegram",
        font(MEDIUM, 14.),
        MUTED,
    );
    let button = Rect::from_center_size(center + vec2(0., 80.), vec2(180., 44.));
    let face = primary(ui, button, "open-channel");
    text(
        ui,
        face.center(),
        Align2::CENTER_CENTER,
        "Открыть канал",
        font(BOLD, 14.),
        ON_ACCENT,
    );
    if press(ui, button, "channel", 12).clicked() {
        ui.ctx().open_url(OpenUrl::new_tab(CHANNEL));
    }
}

#[derive(Clone, Copy, Default)]
struct Carousel {
    index: i32,
    step: i32,
    started: f64,
    next: f64,
}

// Split triangles at the alpha stops. A cover or panel can span the whole
// fade, while individual glyphs usually need only a vertex color change.
fn fade_mesh(mesh: &mut Mesh, area: Rect, width: f32) {
    use epaint::Vertex;
    let stops = [
        area.left(),
        area.left() + width,
        area.right() - width,
        area.right(),
    ];
    for x in stops {
        let indices = std::mem::take(&mut mesh.indices);
        mesh.indices.reserve(indices.len());
        for tri in indices.as_chunks::<3>().0 {
            let v = |i: usize| mesh.vertices[tri[i] as usize];
            let left = [v(0).pos.x < x, v(1).pos.x < x, v(2).pos.x < x];
            let Some(i) =
                (0..3).find(|&i| left[i] != left[(i + 1) % 3] && left[i] != left[(i + 2) % 3])
            else {
                mesh.indices.extend_from_slice(tri);
                continue;
            };
            let (a, b, c) = (tri[i], tri[(i + 1) % 3], tri[(i + 2) % 3]);
            let start = mesh.vertices[a as usize];
            let mut split = |index: u32| {
                let end = mesh.vertices[index as usize];
                let t = (x - start.pos.x) / (end.pos.x - start.pos.x);
                let id = mesh.vertices.len() as u32;
                mesh.vertices.push(Vertex {
                    pos: start.pos.lerp(end.pos, t),
                    uv: start.uv.lerp(end.uv, t),
                    color: Color32::from(emath::lerp(
                        Rgba::from(start.color)..=Rgba::from(end.color),
                        t,
                    )),
                });
                id
            };
            let (d, e) = (split(b), split(c));
            mesh.add_triangle(a, d, e);
            mesh.add_triangle(d, b, c);
            mesh.add_triangle(d, c, e);
        }
    }
    for v in &mut mesh.vertices {
        let dist = (v.pos.x - area.left()).min(area.right() - v.pos.x);
        v.color = v.color.gamma_multiply((dist / width).clamp(0., 1.));
    }
}

fn faded_card(ui: &Ui, area: Rect, width: f32, paint: impl FnOnce()) {
    let ctx = ui.ctx();
    let layer = ui.layer_id();
    let first = ctx.graphics(|g| g.get(layer).map_or(0, |list| list.next_idx().0));
    paint();
    let shapes = ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        let mut shapes = Vec::new();
        for i in first..list.next_idx().0 {
            list.mutate_shape(layers::ShapeIdx(i), |s| {
                shapes.push(epaint::ClippedShape {
                    clip_rect: s.clip_rect,
                    shape: std::mem::replace(&mut s.shape, Shape::Noop),
                });
            });
        }
        shapes
    });
    for primitive in ctx.tessellate(shapes, ctx.pixels_per_point()) {
        if let epaint::Primitive::Mesh(mut mesh) = primitive.primitive {
            fade_mesh(&mut mesh, area, width);
            ctx.graphics_mut(|g| g.entry(layer).add(primitive.clip_rect, Shape::mesh(mesh)));
        }
    }
}

fn carousel(ui: &mut Ui, art: &Art, posts: &[&Post], area: Rect) {
    let id = ui.id().with("carousel");
    let mut state = ui.data(|d| d.get_temp::<Carousel>(id)).unwrap_or_default();
    let now = ui.input(|i| i.time);
    let count = posts.len() as i32 + 1;
    let width = (area.width() - 112.).min(360.);
    let mut viewport = ui.new_child(UiBuilder::new().max_rect(area));
    viewport.shrink_clip_rect(area);
    let ui = &viewport;
    let paused = ui.rect_contains_pointer(area);
    let mut t = ((now - state.started) / 0.38).min(1.) as f32;
    if state.step != 0 && t >= 1. {
        state.index = (state.index + state.step).rem_euclid(count);
        state.step = 0;
    }
    if paused || state.next == 0. {
        state.next = now + 6.;
    }
    if state.step == 0 && now >= state.next {
        state.step = 1;
        state.started = now;
        state.next = now + 6.;
        t = 0.;
    }
    if state.step != 0 {
        ui.ctx().request_repaint();
    } else if !paused {
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64(state.next - now));
    }
    let offset = emath::easing::cubic_in_out(t) * state.step as f32;
    for i in -2i32..=2 {
        let center = area.center() + vec2((i as f32 - offset) * (width + 16.), 0.);
        let card = Rect::from_center_size(center, vec2(width, area.height()));
        if card.intersects(area) {
            let index = (state.index + i).rem_euclid(count) as usize;
            let current = i == 0 && state.step == 0;
            let paint = || match posts.get(index) {
                Some(post) => post.preview(ui, art, card, state.step == 0, i),
                None => channel_card(ui, art, card, state.step == 0, i),
            };
            if current {
                paint();
            } else {
                faded_card(ui, area, (area.width() - width) * 0.5, paint);
            }
        }
    }
    for direction in [-1, 1] {
        let dir = direction as f32;
        let edge = area.center() + vec2(dir * area.width() * 0.5, 0.);
        let center = edge - vec2(dir * 26., 0.);
        let arrow = Rect::from_center_size(center, Vec2::splat(40.));
        fill(ui, arrow, 20, PANEL, GLASS_LINE);
        ui.painter().add(Shape::line(
            vec![
                center + vec2(-dir * 3., -6.),
                center + vec2(dir * 3., 0.),
                center + vec2(-dir * 3., 6.),
            ],
            (2., WHITE),
        ));
        if hit(ui, arrow, ("slide", direction), 19).clicked() && state.step == 0 {
            state.step = direction;
            state.started = now;
            state.next = now + 6.;
            ui.ctx().request_repaint();
        }
    }
    ui.data_mut(|d| d.insert_temp(id, state));
}

pub fn preview(ui: &mut Ui, art: &Art, feed: Option<&Feed>, area: Rect) -> bool {
    let (posts, loading) = feed.map(Feed::pictured).unwrap_or_default();
    let section = area;
    let heading = section.min + vec2(0., 17.);
    text(
        ui,
        heading,
        Align2::LEFT_CENTER,
        "Новости",
        font(EXTRA, 30.),
        WHITE,
    );
    let link = Rect::from_center_size(section.right_top() + vec2(-56., 17.), vec2(112., 36.));
    text(
        ui,
        link.left_center() + vec2(8., 0.),
        Align2::LEFT_CENTER,
        "Все новости",
        font(SEMI, 14.),
        TINT,
    );
    icon(
        ui,
        &art.launcher_next,
        link.right_center() - vec2(12., 0.),
        16.,
        TINT,
    );
    let clicked = hit(ui, link, "all-news", 6).clicked();
    let cards = Rect::from_min_max(section.min + vec2(0., 56.), section.max);
    if !posts.is_empty() {
        carousel(ui, art, &posts[..posts.len().min(3)], cards);
    } else {
        empty_news(ui, art, cards, loading || feed.is_none());
    }
    clicked
}

/// Room for every upcoming event, at least one row for a message.
pub fn events_height(feed: Option<&Feed>) -> f32 {
    let now = Utc::now().timestamp();
    let events = feed.and_then(|f| f.events.as_deref()).unwrap_or_default();
    let rows = events.iter().filter(|e| e.visible(now)).count().max(1);
    8. + 66. * rows as f32
}

pub fn events(ui: &mut Ui, feed: Option<&Feed>, strip: Rect) {
    fill(ui, strip, 12, GLASS, LINE);
    let now = Utc::now().timestamp();
    let events = strip.shrink2(vec2(16., 4.));
    let upcoming = feed.and_then(|f| f.events.as_deref()).unwrap_or_default();
    if !upcoming.iter().any(|e| e.visible(now)) {
        let origin = events.left_center();
        text(
            ui,
            origin - vec2(0., 13.),
            Align2::LEFT_CENTER,
            "События",
            font(SEMI, 14.),
            TINT,
        );
        text(
            ui,
            origin + vec2(0., 12.),
            Align2::LEFT_CENTER,
            match feed {
                None => "Загружаем события…",
                Some(f) if f.pending => "Загружаем события…",
                Some(f) if f.events.is_none() => "Расписание недоступно",
                Some(_) => "Нет ближайших событий",
            },
            font(SEMI, 16.),
            WHITE,
        );
    } else {
        let mut list = ui.new_child(UiBuilder::new().max_rect(events));
        scrollbar(&mut list, 6.);
        scroll("events")
            .scroll_bar_visibility(scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .show(&mut list, |ui| {
                // Center a short list, equal space above and below.
                let count = upcoming.iter().filter(|e| e.visible(now)).count();
                ui.add_space(((events.height() - 66. * count as f32) / 2.).max(0.));
                for event in upcoming.iter().filter(|e| e.visible(now)) {
                    let r = space(ui, 66.);
                    let live = event.starts_at <= now;
                    ui.painter().circle_filled(
                        r.left_center() + vec2(18., 0.),
                        4.,
                        if live { LIVE } else { TINT },
                    );
                    single(
                        ui,
                        r.min + vec2(34., 21.),
                        r.width() - 48.,
                        &event.title,
                        font(SEMI, 16.),
                        WHITE,
                    );
                    let range = event.time_label(Local::now().date_naive());
                    let label = if live {
                        format!("Идёт сейчас · {range}")
                    } else {
                        range
                    };
                    single(
                        ui,
                        r.min + vec2(34., 45.),
                        r.width() - 48.,
                        &label,
                        font(MEDIUM, 14.),
                        if live { LIVE } else { MUTED },
                    );
                }
            });
    }
}

#[test]
fn news_layout_and_alpha_stops() {
    assert_eq!(news_width(1280.), 896.);
    assert_eq!(news_width(1440.), 1346.);
    assert_eq!(news_width(2560.), 1346.);
    let mut mesh = Mesh::default();
    let rect = Rect::from_min_max(pos2(0., 0.), pos2(300., 100.));
    mesh.add_colored_rect(rect.expand(10.), WHITE);
    fade_mesh(&mut mesh, rect, 60.);
    assert!(mesh.is_valid());
    for (x, alpha) in [(0., 0), (60., 255), (240., 255), (300., 0)] {
        assert!(mesh
            .vertices
            .iter()
            .any(|v| (v.pos.x - x).abs() < 0.01 && v.color.a() == alpha));
    }
}
