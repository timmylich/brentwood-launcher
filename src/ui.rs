//! Shared drawing primitives and Brentwood Project theme.
use eframe::egui::{self, *};
use std::sync::Arc;

pub const fn rgb(value: u32) -> Color32 {
    Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}
pub const BG: Color32 = rgb(0x161616);
pub const PANEL: Color32 = rgb(0x1e1e1e);
pub const FIELD: Color32 = rgb(0x212121);
pub const LINE: Color32 = rgb(0x2c2c2c);
pub const GLASS: Color32 = Color32::from_rgba_premultiplied(15, 15, 15, 179);
pub const GLASS_LINE: Color32 = LINE;
pub const RAISED: Color32 = rgb(0x262626);
pub const LINE_STRONG: Color32 = rgb(0x3a3a3a);
pub const ACCENT: Color32 = rgb(0xf8a42a);
pub const ACCENT_HOVER: Color32 = rgb(0xffb94f);
pub const ACCENT_PRESS: Color32 = rgb(0xe08f17);
pub const ON_ACCENT: Color32 = BG;
pub const DANGER: Color32 = rgb(0xd32f36);
pub const DANGER_HOVER: Color32 = rgb(0xb91c1c);
pub const TINT: Color32 = rgb(0xf8a42a);
pub const MUTED: Color32 = rgb(0xa3a3a3);
pub const TEXT2: Color32 = rgb(0xe8e8e8);
pub const WARNING: Color32 = rgb(0xe5b93a);
pub const WHITE: Color32 = Color32::WHITE;
pub const LIVE: Color32 = rgb(0x5fd08a);

pub const MEDIUM: &str = "manrope_medium";
pub const SEMI: &str = "manrope_semibold";
pub const EXTRA: &str = "manrope_extrabold";
pub const BOLD: &str = "manrope_bold";
pub const REGULAR: &str = "manrope_regular";

pub fn font(weight: &str, sp: f32) -> FontId {
    FontId::new(sp, FontFamily::Name(weight.into()))
}

fn typography(ctx: &Context) {
    let mut defs = FontDefinitions::empty();
    macro_rules! face {
        ($name:ident, $weight:literal) => {{
            let data = FontData::from_static(include_bytes!(concat!(
                "../assets/Manrope-",
                $weight,
                ".ttf"
            )));
            defs.font_data.insert($name.into(), data.into());
            defs.families
                .insert(FontFamily::Name($name.into()), vec![$name.into()]);
        }};
    }
    face!(REGULAR, "Regular");
    face!(MEDIUM, "Medium");
    face!(SEMI, "SemiBold");
    face!(BOLD, "Bold");
    face!(EXTRA, "ExtraBold");
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        let regular = defs.families[&FontFamily::Name(REGULAR.into())].clone();
        defs.families.insert(family, regular);
    }
    ctx.set_fonts(defs);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.style_mut(|s| {
        s.animation_time = if crate::window::still() { 0. } else { 0.2 };
        s.visuals.widgets.inactive.bg_fill = FIELD;
        s.visuals.widgets.hovered.bg_fill = ACCENT;
        s.visuals.widgets.active.bg_fill = ACCENT;
        s.visuals.hyperlink_color = TINT;
        s.spacing.item_spacing = Vec2::ZERO;
        s.visuals.clip_rect_margin = 0.;
        s.visuals.selection.bg_fill = TINT.gamma_multiply(0.35);
        s.visuals.selection.stroke = Stroke::new(1_f32, WHITE);
        s.visuals.text_cursor.stroke = Stroke::new(1.5_f32, TINT);
        s.visuals.override_text_color = Some(WHITE);
        s.visuals.window_fill = PANEL;
        s.visuals.window_stroke = Stroke::new(1_f32, LINE);
        s.visuals.window_corner_radius = 12.into();
        s.interaction.selectable_labels = false;
        s.text_styles.insert(TextStyle::Body, font(REGULAR, 16.));
        s.text_styles.insert(TextStyle::Button, font(SEMI, 14.));
        s.text_styles.insert(TextStyle::Heading, font(BOLD, 20.));
    });
}

// CSS sepia(.22) followed by saturate(1.08), in sRGB.
pub fn warm(bytes: &mut [u8], channels: usize) {
    for px in bytes.chunks_exact_mut(channels) {
        let (r, g, b) = (px[0] as f32, px[1] as f32, px[2] as f32);
        let a = 0.78 * r + 0.22 * (0.393 * r + 0.769 * g + 0.189 * b);
        let c = 0.78 * g + 0.22 * (0.349 * r + 0.686 * g + 0.168 * b);
        let d = 0.78 * b + 0.22 * (0.272 * r + 0.534 * g + 0.131 * b);
        let grey = 0.213 * a + 0.715 * c + 0.072 * d;
        for (out, v) in px.iter_mut().zip([a, c, d]) {
            *out = (1.08 * v - 0.08 * grey).round() as u8;
        }
    }
}

fn texture(ctx: &Context, name: &str, bytes: &[u8]) -> TextureHandle {
    let png = eframe::icon_data::from_png_bytes(bytes).expect("Embedded launcher artwork");
    let size = [png.width as usize, png.height as usize];
    let image = ColorImage::from_rgba_unmultiplied(size, &png.rgba);
    ctx.load_texture(name, image, TextureOptions::LINEAR)
}

macro_rules! artwork {
    ($($asset:ident),+) => {
        pub struct Art {
            $(pub $asset: TextureHandle,)+
            pub launcher_logo: TextureHandle,
            pub backdrops: Vec<TextureHandle>,
        }
        impl Art {
            pub fn new(ctx: &Context) -> Self {
                typography(ctx);
                let backdrops = [
                    include_bytes!("../assets/ui/hero-1.jpg").as_slice(),
                    include_bytes!("../assets/ui/hero-2.jpg"),
                    include_bytes!("../assets/ui/hero-3.jpg"),
                    include_bytes!("../assets/ui/hero-4.jpg"),
                ].map(|bytes| {
                    // Processed in advance exactly like in hero.rs.
                    let scene = ::image::load_from_memory(bytes)
                        .expect("Embedded backdrop")
                        .into_rgb8();
                    let size = [scene.width() as usize, scene.height() as usize];
                    ctx.load_texture("backdrop", ColorImage::from_rgb(size, &scene), TextureOptions::LINEAR)
                });
                Self {
                    $($asset: texture(ctx, stringify!($asset),
                        include_bytes!(concat!("../assets/ui/", stringify!($asset), ".png"))),)+
                    launcher_logo: texture(ctx, "brand", include_bytes!("../assets/bw-mark-small-white.png")),
                    backdrops: backdrops.into(),
                }
            }
        }
    };
}
artwork!(
    launcher_user,
    launcher_play,
    launcher_settings,
    launcher_next,
    launcher_down,
    launcher_telegram,
    launcher_suggest,
    launcher_info,
    launcher_cache,
    ic_server,
    ic_password_on,
    ic_close,
    download,
    code
);

pub fn fill(ui: &Ui, r: Rect, radius: u8, color: Color32, border: Color32) {
    ui.painter().rect(
        r,
        radius,
        color,
        Stroke::new(1_f32, border),
        StrokeKind::Inside,
    );
}
/// The user turned interface animations off in the system settings.
pub fn still(ctx: &Context) -> bool {
    ctx.style().animation_time == 0.
}

/// Move towards `target` from wherever the value is now, with a soft finish.
pub fn slide(ctx: &Context, id: Id, target: f32) -> f32 {
    let now = ctx.input(|i| i.time);
    let (mut from, mut to, mut start) = ctx
        .data(|d| d.get_temp::<(f32, f32, f64)>(id))
        .unwrap_or((target, target, now));
    let progress = |start: f64| {
        if still(ctx) {
            1.
        } else {
            ((now - start) / 0.3).clamp(0., 1.) as f32
        }
    };
    if to != target {
        from = emath::lerp(from..=to, emath::easing::cubic_out(progress(start)));
        to = target;
        start = now;
    }
    ctx.data_mut(|d| d.insert_temp(id, (from, to, start)));
    let t = progress(start);
    if t < 1. && from != to {
        ctx.request_repaint();
    }
    emath::lerp(from..=to, emath::easing::cubic_out(t))
}

fn reveal_id() -> Id {
    Id::new("reveal")
}
/// Restart the staggered entrance of cards.
pub fn restart_reveal(ctx: &Context) {
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(reveal_id(), now));
    ctx.request_repaint();
}
/// Entrance of the card number `order`, 0 to 1.
pub fn reveal(ctx: &Context, order: usize) -> f32 {
    let start = ctx.data(|d| d.get_temp::<f64>(reveal_id()));
    let Some(start) = start.filter(|_| !still(ctx)) else {
        return 1.;
    };
    let elapsed = ctx.input(|i| i.time) - start - 0.06 * order.min(5) as f64;
    if elapsed < 0.3 {
        ctx.request_repaint();
    }
    emath::easing::cubic_out((elapsed / 0.3).clamp(0., 1.) as f32)
}

/// Filled button that lifts under the pointer. Draw the label inside the returned rectangle.
pub fn raised(ui: &Ui, r: Rect, key: &str, [base, hover, press]: [Color32; 3]) -> Rect {
    let ctx = ui.ctx();
    let id = ui.id().with(("raised", key));
    let over = ui.is_enabled() && ui.rect_contains_pointer(r);
    let down = over && ui.input(|i| i.pointer.primary_down());
    let h = ctx.animate_bool_responsive(id.with("hover"), over);
    let p = ctx.animate_bool_responsive(id.with("press"), down);
    let r = Rect::from_center_size(
        r.center() - vec2(0., 2. * h * (1. - p)),
        r.size() * (1. - 0.05 * p),
    );
    let color = base.lerp_to_gamma(hover, h).lerp_to_gamma(press, p);
    ui.painter().rect_filled(r, 12, color);
    r
}
pub fn primary(ui: &Ui, r: Rect, key: &str) -> Rect {
    raised(ui, r, key, [ACCENT, ACCENT_HOVER, ACCENT_PRESS])
}

/// The same scenes and shade as on the site hero. Other pages keep only a glimpse at the top.
/// `home` is 1 on the first page and 0 elsewhere.
pub fn backdrop(ui: &Ui, art: &Art, window: Rect, home: f32, dim: u8) {
    let ctx = ui.ctx();
    let now = ui.input(|i| i.time);
    let scenes = &art.backdrops;
    let index = (now / 7.) as usize % scenes.len();
    let mut fade = (now % 7. - 6.).max(0.) as f32;
    if still(ctx) {
        fade = 0.;
    }
    // Fill the window without stretching the scene.
    let size = window.size() / scenes[index].size_vec2();
    let uv = Rect::from_center_size(pos2(0.5, 0.5), size / size.max_elem());
    ui.painter().image(scenes[index].id(), window, uv, WHITE);
    if fade > 0. {
        ui.painter().image(
            scenes[(index + 1) % scenes.len()].id(),
            window,
            uv,
            WHITE.gamma_multiply(fade),
        );
        ctx.request_repaint();
    } else {
        let wait = if still(ctx) { 7. } else { 6. } - now % 7.;
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait.max(0.01)));
    }
    // 50% is the shade of the site, 0 removes it from the first page.
    let dim = dim.min(100) as f32 / 50.;
    let level = |base: f32| {
        if dim <= 1. {
            base * dim
        } else {
            emath::lerp(base..=1. - 0.1 * (1. - base), dim - 1.)
        }
    };
    let mut mesh = Mesh::default();
    for (v, page, front) in [(0., 0.80, 0.38), (0.45, 0.97, 0.60), (1., 1., 0.92)] {
        for u in [0., 1.] {
            mesh.colored_vertex(
                window.lerp_inside(vec2(u, v)),
                BG.gamma_multiply(emath::lerp(level(page).max(page)..=level(front), home)),
            );
        }
    }
    for i in [0, 2] {
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i + 1, i + 2, i + 3);
    }
    ui.painter().add(mesh);
}

// Escape clears focus at the start of the pass, before Launcher handles navigation.
pub fn cancelling_percent(ctx: &Context) -> bool {
    let id = ctx.data(|d| d.get_temp::<Id>("percent-edit".into()));
    id.is_some_and(|id| ctx.memory(|m| m.had_focus_last_frame(id) || m.has_focus(id)))
}

/// Track response for the live preview, and whether to persist the value.
pub fn slider(ui: &mut Ui, label: &str, value: &mut u8) -> (Response, bool) {
    let r = space(ui, 54.);
    single(
        ui,
        r.left_center() + vec2(16., 0.),
        r.width() - 340.,
        label,
        font(MEDIUM, 14.),
        WHITE,
    );
    let track = Rect::from_min_max(
        r.right_center() - vec2(296., 3.),
        r.right_center() + vec2(-76., 3.),
    );
    let mut field = ui.new_child(
        UiBuilder::new()
            .id_salt(label)
            .max_rect(Rect::from_center_size(
                r.right_center() - vec2(37., 0.),
                vec2(54., 32.),
            ))
            .layout(Layout::centered_and_justified(Direction::LeftToRight)),
    );
    crate::settings::number_field(&mut field);
    field.style_mut().drag_value_text_style = TextStyle::Button;
    let before = *value;
    let edit = field.add(
        DragValue::new(value)
            .range(0..=100)
            .suffix("%")
            .update_while_editing(false),
    );
    if edit.has_focus() {
        ui.data_mut(|d| d.insert_temp("percent-edit".into(), edit.id));
    }
    let commit = edit.drag_stopped() || (before != *value && !edit.dragged());
    let response = ui
        .interact(
            track.expand2(vec2(10., 16.)),
            ui.make_persistent_id(label),
            Sense::click_and_drag(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    if let Some(p) = response.interact_pointer_pos() {
        let t = (p.x - track.left()) / track.width();
        *value = (t.clamp(0., 1.) * 100.).round() as u8;
    }
    let over = ui.ctx().animate_bool_responsive(
        response.id.with("over"),
        response.hovered() || response.dragged(),
    );
    let mut filled = track;
    filled.set_width(track.width() * *value as f32 / 100.);
    ui.painter().rect_filled(track, 3, rgb(0x424242));
    ui.painter().rect_filled(filled, 3, ACCENT);
    ui.painter()
        .circle_filled(filled.right_center(), 8. + over, WHITE);
    let commit = commit || response.drag_stopped() || response.clicked();
    (response, commit)
}

/// Sample of the loading screen with the chosen shade.
pub fn loading_preview(ui: &mut Ui, art: &Art, dim: u8) {
    let r = Rect::from_min_size(space(ui, 180.).min + vec2(16., 0.), vec2(320., 180.));
    ui.painter().image(
        art.backdrops[art.backdrops.len() / 2].id(),
        r,
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        WHITE,
    );
    const N: u32 = 16;
    let mut mesh = Mesh::default();
    for y in 0..=N {
        for x in 0..=N {
            let p = vec2(x as f32, y as f32) / N as f32;
            let edge = (2. * p - Vec2::splat(1.)).length_sq() / 2.;
            let light = crate::hero::light(edge, dim);
            mesh.colored_vertex(
                r.lerp_inside(p),
                Color32::from_black_alpha((255. * (1. - light)) as u8),
            );
            if x < N && y < N {
                let i = y * (N + 1) + x;
                mesh.add_triangle(i, i + 1, i + N + 1);
                mesh.add_triangle(i + 1, i + N + 2, i + N + 1);
            }
        }
    }
    ui.painter().add(mesh);
}

/// Bulleted list for the changelog. Draws into `ui` and returns the height.
pub fn notes(ui: &Ui, origin: Pos2, width: f32, notes: &[String], draw: bool) -> f32 {
    let mut y = 0.;
    for note in notes {
        let g = block(ui, note, font(MEDIUM, 14.), TEXT2, width - 18., 8, 4.);
        if draw {
            ui.painter()
                .circle_filled(origin + vec2(4., y + 11.), 3., TINT);
            ui.painter().galley(origin + vec2(18., y), g.clone(), TEXT2);
        }
        y += g.size().y + 10.;
    }
    y
}

/// Row of mutually exclusive options with a marker that slides between them.
pub fn segments(ui: &mut Ui, key: &str, labels: &[(&str, bool)], selected: usize) -> Option<usize> {
    let r = space(ui, 44.);
    fill(ui, r, 10, FIELD, LINE);
    let width = (r.width() - 8.) / labels.len() as f32;
    let marker = slide(ui.ctx(), ui.id().with((key, "marker")), selected as f32);
    let cell = |i: f32| {
        Rect::from_min_size(
            r.min + vec2(4. + i * width, 4.),
            vec2(width, r.height() - 8.),
        )
    };
    ui.painter().rect_filled(cell(marker), 7, ACCENT);
    let mut clicked = None;
    for (i, (label, enabled)) in labels.iter().enumerate() {
        let covered = (1. - (marker - i as f32).abs()).max(0.);
        let color = if *enabled { TEXT2 } else { rgb(0x737373) };
        text(
            ui,
            cell(i as f32).center(),
            Align2::CENTER_CENTER,
            label,
            font(SEMI, 14.),
            color.lerp_to_gamma(ON_ACCENT, covered),
        );
        if *enabled && i != selected && hit(ui, cell(i as f32), (key, i), 7).clicked() {
            clicked = Some(i);
        }
    }
    clicked
}
pub fn icon(ui: &Ui, texture: &TextureHandle, center: Pos2, size: f32, tint: Color32) {
    ui.painter().image(
        texture.id(),
        Rect::from_center_size(center, Vec2::splat(size)),
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        tint,
    );
}

pub fn text(ui: &Ui, pos: Pos2, anchor: Align2, label: &str, font: FontId, color: Color32) {
    let g = block(ui, label, font, color, f32::INFINITY, 1, 0.);
    ui.painter()
        .galley(anchor.anchor_size(pos, g.size()).min, g, color);
}

pub fn block(
    ui: &Ui,
    label: &str,
    font: FontId,
    color: Color32,
    width: f32,
    lines: usize,
    leading: f32,
) -> Arc<Galley> {
    let line_height = ui.fonts(|f| f.row_height(&font)) + leading;
    let spacing = if font.size >= 36. {
        -0.035
    } else if font.size >= 30. {
        -0.03
    } else if font.size >= 24. {
        -0.025
    } else if font.size >= 20. {
        -0.02
    } else {
        0.
    };
    let mut job = egui::text::LayoutJob::simple(label.into(), font, color, width);
    job.sections[0].format.extra_letter_spacing = spacing * job.sections[0].format.font_id.size;
    job.sections[0].format.line_height = Some(line_height);
    job.wrap.max_rows = lines;
    ui.fonts(|f| f.layout_job(job))
}
pub fn single(ui: &Ui, pos: Pos2, width: f32, label: &str, font: FontId, color: Color32) {
    let g = block(ui, label, font, color, width, 1, 0.);
    ui.painter()
        .galley(pos - vec2(0., g.size().y / 2.), g, color);
}
#[allow(clippy::too_many_arguments)] // One drawing primitive, a struct would only rename them.
pub fn centered(
    ui: &Ui,
    r: Rect,
    img: &TextureHandle,
    size: f32,
    gap: f32,
    label: &str,
    font: FontId,
    color: Color32,
    tint: Color32,
) {
    let g = block(ui, label, font, color, r.width() - size - gap - 8., 1, 0.);
    let left = r.center() - vec2((size + gap + g.size().x) / 2., 0.);
    icon(ui, img, left + vec2(size / 2., 0.), size, tint);
    ui.painter()
        .galley(left + vec2(size + gap, -g.size().y / 2.), g, color);
}

/// Click area without a hover overlay, for buttons that animate their own fill.
pub fn press(ui: &Ui, r: Rect, id: impl std::hash::Hash, radius: u8) -> Response {
    let response = ui
        .interact(r, ui.make_persistent_id(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if response.has_focus() {
        ui.painter()
            .rect_stroke(r, radius, (1.5, TINT), StrokeKind::Inside);
    }
    response
}

pub fn hit(ui: &Ui, r: Rect, id: impl std::hash::Hash, radius: u8) -> Response {
    let response = press(ui, r, id, radius);
    let hover = ui.ctx().animate_bool_responsive(
        response.id.with("hover"),
        response.hovered() || response.has_focus(),
    );
    let press = ui.ctx().animate_bool_responsive(
        response.id.with("press"),
        response.is_pointer_button_down_on(),
    );
    if hover + press > 0. {
        ui.painter()
            .rect_filled(r, radius, WHITE.gamma_multiply(0.09 * hover + 0.09 * press));
    }
    response
}

pub fn input(
    ui: &mut Ui,
    r: Rect,
    id: &str,
    value: &mut String,
    hint: &str,
    img: &TextureHandle,
    password: bool,
) -> Response {
    let nick = id == "nickname";
    let id = ui.make_persistent_id(id);
    let focus = ui.memory(|m| m.has_focus(id));
    fill(
        ui,
        r,
        10,
        if nick { GLASS } else { FIELD },
        if focus { TINT } else { GLASS_LINE },
    );
    icon(ui, img, r.left_center() + vec2(28., 0.), 20., MUTED);
    let mut field = r;
    if nick {
        field.max.x -= 40.;
    }
    let mut child = ui.new_child(UiBuilder::new().max_rect(field));
    child.add(
        TextEdit::singleline(value)
            .id(id)
            .frame(false)
            .password(password)
            .font(if nick {
                font(MEDIUM, 16.)
            } else {
                font(REGULAR, 16.)
            })
            .hint_text(RichText::new(hint).color(MUTED))
            .text_color(WHITE)
            .margin(Margin {
                left: 50,
                right: 16,
                top: 0,
                bottom: 0,
            })
            .min_size(field.size())
            .desired_width(f32::INFINITY)
            .vertical_align(Align::Center),
    )
}

pub fn space(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_space(vec2(ui.available_width(), height)).1
}
pub fn scroll(id: impl std::hash::Hash) -> ScrollArea {
    ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, true])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
}
/// Scrollbar that stays visible, `gap` is the distance to the content.
pub fn scrollbar(ui: &mut Ui, gap: f32) {
    let style = ui.style_mut();
    style.spacing.scroll = style::ScrollStyle {
        bar_width: 6.,
        bar_inner_margin: gap,
        handle_min_length: 36.,
        ..style::ScrollStyle::solid()
    };
    style.visuals.extreme_bg_color = Color32::TRANSPARENT;
    let widgets = &mut style.visuals.widgets;
    for (widget, color) in [
        (&mut widgets.inactive, rgb(0x424242)),
        (&mut widgets.hovered, TINT),
        (&mut widgets.active, WHITE),
    ] {
        widget.bg_fill = color;
        widget.corner_radius = 5.into();
    }
}
pub fn row(ui: &mut Ui, art: &Art, image: &TextureHandle, title: &str, hint: &str) -> Response {
    let r = space(ui, 68.);
    let center = r.left_center() + vec2(37., 0.);
    ui.painter().rect_filled(
        Rect::from_center_size(center, Vec2::splat(38.)),
        9,
        TINT.gamma_multiply(0.08),
    );
    icon(ui, image, center, 19., TINT);
    single(
        ui,
        r.left_center() + vec2(72., -9.),
        r.width() - 116.,
        title,
        font(SEMI, 14.),
        WHITE,
    );
    single(
        ui,
        r.left_center() + vec2(72., 10.),
        r.width() - 116.,
        hint,
        font(MEDIUM, 14.),
        MUTED,
    );
    icon(
        ui,
        &art.launcher_next,
        r.right_center() - vec2(25., 0.),
        18.,
        MUTED,
    );
    hit(ui, r, title, 12)
}

pub fn card(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    Frame::NONE
        .fill(PANEL)
        .corner_radius(12)
        .stroke((1., LINE))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            content(ui);
        });
}
pub fn divider(ui: &mut Ui) {
    let r = space(ui, 1.).shrink2(vec2(16., 0.));
    ui.painter().rect_filled(r, 0, LINE);
}
pub fn toggle(ui: &mut Ui, name: &str, active: bool) -> bool {
    let r = space(ui, 54.);
    single(
        ui,
        r.left_center() + vec2(16., 0.),
        r.width() - 96.,
        name,
        font(MEDIUM, 14.),
        WHITE,
    );
    switch_control(ui, r, active)
}
pub fn switch_control(ui: &mut Ui, r: Rect, active: bool) -> bool {
    let name = ui.next_auto_id();
    let c = r.right_center() - vec2(38., 0.);
    let t = ui
        .ctx()
        .animate_bool_responsive(ui.make_persistent_id(("toggle", name)), active);
    ui.painter().rect_filled(
        Rect::from_center_size(c, vec2(36., 20.)),
        10,
        rgb(0x424242).lerp_to_gamma(ACCENT, t),
    );
    ui.painter()
        .circle_filled(c + vec2(t * 16. - 8., 0.), 7., ON_ACCENT);
    hit(ui, r, name, 18).clicked()
}
