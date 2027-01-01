use crate::{api::Task, app::*};
use egui::{
    vec2, Align, Button, Color32 as C, Context, Frame, Layout, RichText as R, Stroke, TextEdit, Ui,
};
use egui_pixel_kit::{ease_out_cubic, goldfish_animation, mix_color, pixel_animated_sprite, pixel_panel, PixelTheme};
use serde_json::{json, Value};
use web_time::Duration;

mod meetings;
mod workspace;
const BG: C = C::from_rgb(3, 3, 3);
const INK: C = C::from_rgb(245, 245, 245);
const MUTED: C = C::from_rgb(161, 161, 161);
const RED: C = C::from_rgb(255, 94, 31);
const PAPER: C = C::from_rgb(23, 23, 23);
const LINE: C = C::from_rgb(51, 51, 51);
const PALE: C = C::from_rgb(17, 34, 64);
const TEAL: C = C::from_rgb(0, 77, 204);
const ON_ACCENT: C = C::from_rgb(255, 255, 255);
const GOLD: C = C::from_rgb(255, 140, 0);

pub fn style(ctx: &Context) {
    let theme = PixelTheme::mono_dark();
    egui_pixel_kit::apply(ctx, &theme);
    ctx.all_styles_mut(|s| {
        s.visuals.text_edit_bg_color = Some(BG);
        s.visuals.extreme_bg_color = BG;
        s.visuals.widgets.inactive.weak_bg_fill = PAPER;
        s.visuals.widgets.inactive.bg_stroke = Stroke::new(1., LINE);
        s.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1., LINE);
        s.visuals.widgets.hovered.weak_bg_fill = PALE;
        s.visuals.selection.bg_fill = PALE;
        s.spacing.item_spacing = vec2(10., 10.);
        s.spacing.button_padding = vec2(12., 9.);
        s.spacing.interact_size.y = 34.;
        for (kind, size) in [
            (egui::TextStyle::Body, 14.),
            (egui::TextStyle::Button, 13.),
            (egui::TextStyle::Heading, 24.),
        ] {
            s.text_styles
                .insert(kind, egui::FontId::monospace(size));
        }
    });
}

fn brand(ui: &mut Ui) {
    ui.horizontal(|ui| {
        pixel_animated_sprite(ui, &goldfish_animation(), 2.5, false);
        ui.label(R::new("Kioku").size(26.).strong().color(INK));
    });
}
fn nav_icon(ui: &Ui, rect: egui::Rect, page: Page, color: C) {
    let pattern: &[&str] = match page {
        Page::Meetings | Page::Detail => &[
            "########",
            "#......#",
            "#.##.#.#",
            "#......#",
            "#.#.##.#",
            "#......#",
            "########",
        ],
        Page::Join => &[
            "...#....",
            "...#....",
            "...#....",
            "########",
            "...#....",
            "...#....",
            "...#....",
        ],
        Page::Knowledge => &[
            ".######.",
            ".#....#.",
            ".#.##.#.",
            ".#....#.",
            ".#.##.#.",
            ".#....#.",
            ".######.",
        ],
        Page::Workspace => &[
            "..#..#..",
            ".###.###",
            "..#..#..",
            "........",
            "..#..#..",
            ".###.###",
            "..#..#..",
        ],
        Page::Settings => &[
            "........",
            ".##..##.",
            ".##..##.",
            "........",
            ".##..##.",
            ".##..##.",
            "........",
        ],
        _ => &[
            "########",
            "#......#",
            "#.####.#",
            "#......#",
            "#.####.#",
            "#......#",
            "########",
        ],
    };
    let cell = 2.0;
    let origin = rect.center() - vec2(8.0 * cell / 2.0, 7.0 * cell / 2.0);
    for (y, row) in pattern.iter().enumerate() {
        for (x, ch) in row.chars().enumerate() {
            if ch == '#' {
                let min = origin + vec2(x as f32 * cell, y as f32 * cell);
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(min, vec2(cell, cell)),
                    0.0,
                    color,
                );
            }
        }
    }
}
fn oauth_texture(ctx: &egui::Context, provider: &str) -> egui::TextureHandle {
    let key = egui::Id::new(("oauth-icon", provider));
    if let Some(texture) = ctx.data_mut(|data| data.get_temp::<egui::TextureHandle>(key)) {
        return texture;
    }
    let bytes: &[u8] = if provider == "Google" {
        include_bytes!("../assets/google.png")
    } else {
        include_bytes!("../assets/github.png")
    };
    let image = image::load_from_memory(bytes)
        .expect("embedded provider logo")
        .to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
    let texture = ctx.load_texture(
        format!("oauth-icon-{provider}"),
        color,
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|data| data.insert_temp(key, texture.clone()));
    texture
}
fn oauth_button(ui: &mut Ui, width: f32, label: &str, provider: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 44.), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        response.hovered(),
        0.14,
    ));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(
            rect,
            0.0,
            mix_color(PAPER, C::from_rgb(38, 38, 38), hover_t),
        );
        painter.rect_stroke(
            rect,
            0.0,
            Stroke::new(1., LINE),
            egui::StrokeKind::Inside,
        );
        let font = egui::FontId::monospace(14.);
        let galley = painter.layout_no_wrap(label.to_owned(), font.clone(), INK);
        let icon_size = 18.0;
        let gap = 10.0;
        let total = icon_size + gap + galley.size().x;
        let start_x = rect.center().x - total / 2.0;
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(start_x + icon_size / 2.0, rect.center().y),
            vec2(icon_size, icon_size),
        );
        let texture = oauth_texture(ui.ctx(), provider);
        painter.image(
            texture.id(),
            icon_rect,
            egui::Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(1., 1.)),
            C::WHITE,
        );
        painter.galley(
            egui::pos2(start_x + icon_size + gap, rect.center().y - galley.size().y / 2.0),
            galley,
            INK,
        );
    }
    response
}
fn card(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    let theme = PixelTheme::mono_dark();
    pixel_panel(ui, &theme, |ui| {
        ui.set_width(ui.available_width());
        contents(ui)
    });
}
fn sub(ui: &mut Ui, value: impl Into<String>) {
    ui.label(R::new(value).color(MUTED).size(14.));
}
fn title(ui: &mut Ui, value: &str) {
    ui.label(R::new(value).color(INK).size(19.).strong());
}
fn primary(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        Button::new(R::new(label).strong().color(ON_ACCENT))
            .fill(TEAL)
            .corner_radius(0),
    )
    .clicked()
}
fn field(ui: &mut Ui, value: &mut String, hint: &str, secret: bool) -> bool {
    let response = ui.add(
        TextEdit::singleline(value)
            .hint_text(R::new(hint).color(C::from_rgb(78, 78, 78)))
            .password(secret)
            .desired_width(f32::INFINITY)
            .margin(10),
    );
    response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}
fn confirm(ui: &mut Ui, confirm: &mut String, key: String, caption: &str, id: bool) -> bool {
    if *confirm == key {
        let yes = primary(ui, if id { "Konfirmasi" } else { "Confirm" }, true);
        if ui.button(if id { "Batal" } else { "Cancel" }).clicked() {
            confirm.clear()
        }
        yes
    } else {
        if ui.button(R::new(caption).color(RED)).clicked() {
            *confirm = key
        }
        false
    }
}

// A minimal moon over layered ridges, drawn directly in egui.
fn landscape(ui: &mut Ui) {
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 100.), egui::Sense::hover());
    let p = ui.painter_at(area);
    let w = area.width();
    let at = |x: f32, y: f32| area.min + vec2(x * w, y);
    p.rect_filled(area, 0.0, PAPER);
    p.circle_filled(at(0.69, 47.), 32., TEAL);
    for (n, c) in [
        C::from_rgb(51, 51, 51),
        C::from_rgb(38, 38, 38),
        C::from_rgb(23, 23, 23),
    ]
    .into_iter()
    .enumerate()
    {
        let n = n as f32;
        let mut mesh = egui::Mesh::default();
        for i in 0..=120 {
            let x = i as f32 / 120.;
            let y = 55. + n * 14. + (x * 6. + n * 2.7).cos() * 10. + (x * 17. + n * 1.8).sin() * 4.;
            mesh.colored_vertex(at(x, y), c);
            mesh.colored_vertex(at(x, 100.), c);
            let j = i * 2;
            if i > 0 {
                mesh.add_triangle(j - 2, j - 1, j);
                mesh.add_triangle(j, j - 1, j + 1);
            }
        }
        p.add(mesh);
    }
}
#[derive(Clone, Copy)]
struct SpiralGrowth {
    value: f32,
    last_time: f64,
}

fn distance_to_segment(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 <= 0.0001 {
        return p.distance(a);
    }
    let t = (((p - a).dot(ab)) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Draw a low-poly fractal-mutated line segment.
fn mutated_line(
    painter: &egui::Painter,
    a: egui::Pos2,
    b: egui::Pos2,
    depth: u32,
    energy: f32,
    wildness: f32,
    seed: u32,
    color: C,
) {
    if depth == 0 || a.distance(b) < 2.0 {
        painter.line_segment([a, b], egui::Stroke::new(2.0_f32, color));
        return;
    }
    let dir = b - a;
    let len = dir.length();
    let normal = if len > 0.0 {
        vec2(-dir.y / len, dir.x / len)
    } else {
        vec2(0.0, 0.0)
    };
    let p1 = a.lerp(b, 1.0 / 3.0);
    let p2 = a.lerp(b, 2.0 / 3.0);
    let sign = if seed % 2 == 0 { 1.0 } else { -1.0 };
    let flourish = 0.28 + 0.12 * ((seed % 7) as f32 / 6.0);
    let peak = a.lerp(b, 0.5) + normal * (len * flourish * energy * wildness * sign);
    mutated_line(painter, a, p1, depth - 1, energy, wildness, seed * 3 + 1, color);
    mutated_line(painter, p1, peak, depth - 1, energy * 0.92, wildness, seed * 3 + 2, color);
    mutated_line(painter, peak, p2, depth - 1, energy * 0.92, wildness, seed * 3 + 3, color);
    mutated_line(painter, p2, b, depth - 1, energy, wildness, seed * 3 + 4, color);
    if depth >= 2 && len > 3.0 {
        let angle = dir.y.atan2(dir.x);
        let branch = len * 0.58 * energy * (0.8 + 0.18 * wildness);
        tendril(painter, peak, angle + sign * 1.15, branch, depth - 1, energy, wildness, seed * 5 + 1, color);
        tendril(painter, peak, angle - sign * 0.85, branch * 0.78, depth - 1, energy, wildness, seed * 5 + 2, color);
        if depth >= 3 {
            tendril(painter, peak, angle + sign * 2.15, branch * 0.56, depth - 2, energy * 0.9, wildness, seed * 5 + 3, color);
        }
    }
}

/// Curling recursive branches attached to a mutated segment.
fn tendril(
    painter: &egui::Painter,
    start: egui::Pos2,
    angle: f32,
    length: f32,
    depth: u32,
    energy: f32,
    wildness: f32,
    seed: u32,
    color: C,
) {
    if depth == 0 || length < 1.5 || energy <= 0.02 {
        return;
    }
    let tip = start + vec2(angle.cos(), angle.sin()) * length;
    let width = 1.0 + 1.4 * energy * (depth as f32 / 4.0).min(1.0);
    painter.line_segment([start, tip], egui::Stroke::new(width, color));
    let spin = 0.55 + 0.14 * ((seed % 5) as f32) + 0.13 * (wildness - 1.0);
    tendril(
        painter,
        tip,
        angle + spin,
        length * 0.64 * energy * (0.85 + 0.10 * wildness),
        depth - 1,
        energy * 0.92,
        wildness,
        seed * 3 + 1,
        color,
    );
    tendril(
        painter,
        tip,
        angle - spin * 1.25,
        length * 0.52 * energy * (0.85 + 0.10 * wildness),
        depth - 1,
        energy * 0.88,
        wildness,
        seed * 3 + 2,
        color,
    );
}

/// Low-poly golden-ratio spiral and nested golden rectangles, anchored at bottom-left.
/// Hovering a spiral line grows a temporary fractal mutation that eases away on leave.
fn pixel_fractal(ctx: &Context, ui: &Ui) {
    let screen = ctx.screen_rect();
    if screen.width() < 16.0 || screen.height() < 16.0 {
        return;
    }
    let time = ui.input(|i| i.time) as f32;
    let pointer = ctx.pointer_hover_pos();
    let phi = 1.618_034_f32;
    let (w, h) = if screen.width() / screen.height() > phi {
        (screen.width(), screen.width() / phi)
    } else {
        (screen.height() * phi, screen.height())
    };
    let outer = egui::Rect::from_min_size(
        egui::pos2(screen.left(), screen.bottom() - h),
        vec2(w, h),
    );
    let cell = 8.0;
    let quantize = |p: egui::Pos2| {
        egui::pos2(
            screen.left() + ((p.x - screen.left()) / cell).round() * cell,
            screen.top() + ((p.y - screen.top()) / cell).round() * cell,
        )
    };

    let mut arcs: Vec<Vec<egui::Pos2>> = Vec::new();
    let mut hovered = false;
    let mut rect = outer;
    for step in 0..12 {
        let side = step % 4;
        let min_side = rect.width().min(rect.height());
        if min_side < cell * 2.0 {
            break;
        }
        let (square, next, center, start_angle, end_angle) = match side {
            0 => {
                let s = rect.height();
                let sq = egui::Rect::from_min_size(rect.min, vec2(s, s));
                let next = egui::Rect::from_min_max(
                    egui::pos2(rect.left() + s, rect.top()),
                    rect.max,
                );
                (sq, next, egui::pos2(sq.right(), sq.top()), std::f32::consts::PI * 0.5, std::f32::consts::PI)
            }
            1 => {
                let s = rect.width();
                let sq = egui::Rect::from_min_size(
                    egui::pos2(rect.left(), rect.bottom() - s),
                    vec2(s, s),
                );
                let next = egui::Rect::from_min_max(
                    rect.min,
                    egui::pos2(rect.right(), rect.bottom() - s),
                );
                (sq, next, egui::pos2(sq.left(), sq.top()), 0.0, std::f32::consts::PI * 0.5)
            }
            2 => {
                let s = rect.height();
                let sq = egui::Rect::from_min_size(
                    egui::pos2(rect.right() - s, rect.top()),
                    vec2(s, s),
                );
                let next = egui::Rect::from_min_max(
                    rect.min,
                    egui::pos2(rect.right() - s, rect.bottom()),
                );
                (sq, next, egui::pos2(sq.left(), sq.bottom()), -std::f32::consts::PI * 0.5, 0.0)
            }
            _ => {
                let s = rect.width();
                let sq = egui::Rect::from_min_size(rect.min, vec2(s, s));
                let next = egui::Rect::from_min_max(
                    egui::pos2(rect.left(), rect.top() + s),
                    rect.max,
                );
                (sq, next, egui::pos2(sq.right(), sq.bottom()), -std::f32::consts::PI, -std::f32::consts::PI * 0.5)
            }
        };

        let radius = min_side;
        let samples = 10usize;
        let mut points = Vec::with_capacity(samples + 1);
        for i in 0..=samples {
            let t = i as f32 / samples as f32;
            let angle = start_angle + (end_angle - start_angle) * t;
            let q = quantize(center + vec2(angle.cos(), angle.sin()) * radius);
            if let (Some(prev), Some(ptr)) = (points.last().copied(), pointer) {
                if distance_to_segment(ptr, prev, q) < 48.0 {
                    hovered = true;
                }
            }
            points.push(q);
        }
        arcs.push(points);
        // Store the square rect encoded as a small detour through a parallel array.
        arcs.push(vec![
            square.min,
            egui::pos2(square.max.x, square.min.y),
            square.max,
            egui::pos2(square.min.x, square.max.y),
            square.min,
        ]);
        rect = next;
    }

    let now = time as f64;
    let growth_key = egui::Id::new("golden-spiral-growth");
    let mut state = ui
        .data_mut(|data| data.get_temp::<SpiralGrowth>(growth_key))
        .unwrap_or(SpiralGrowth {
            value: 0.0,
            last_time: now,
        });
    let dt = ((now - state.last_time) as f32).clamp(0.0, 0.1);
    state.last_time = now;
    if hovered && pointer.is_some() {
        state.value = (state.value + dt * 0.24).min(8.0);
    } else {
        state.value = (state.value - dt * 0.85).max(0.0);
    }
    let growth = ease_out_cubic(1.0 - (-state.value).exp());
    let wildness = 1.0 + state.value.min(4.0) * 0.55;
    ui.data_mut(|data| data.insert_temp(growth_key, state));
    let influence_radius = 140.0 + 430.0 * growth;
    let painter = ui.painter().with_clip_rect(screen);
    let mut arc_index = 0usize;
    let mut step = 0usize;
    while arc_index < arcs.len() {
        let points = &arcs[arc_index];
        let is_square = arc_index % 2 == 1;
        if is_square {
            let line_color = mix_color(BG, C::from_rgb(255, 170, 60), 0.12);
            for i in 0..points.len() - 1 {
                painter.line_segment(
                    [points[i], points[i + 1]],
                    egui::Stroke::new(1.0_f32, line_color),
                );
            }
        } else {
            for pair in points.windows(2) {
                let last = pair[0];
                let q = pair[1];
                let mid = last.lerp(q, 0.5);
                let mut brightness = 0.34 + 0.06 * ((step as f32 + time * 0.8).sin() * 0.5 + 0.5);
                let mut local_energy = 0.0_f32;
                if let Some(ptr) = pointer {
                    let dist = distance_to_segment(ptr, last, q);
                    if dist < influence_radius && growth > 0.001 {
                        let falloff = (1.0 - dist / influence_radius).powf(1.8);
                        brightness += falloff * 0.24 * growth;
                        local_energy = growth * falloff;
                    }
                }
                let brightness = brightness.clamp(0.0, 0.72);
                let base_color = mix_color(
                    BG,
                    if step % 2 == 0 {
                        C::from_rgb(255, 140, 0)
                    } else {
                        C::from_rgb(255, 196, 92)
                    },
                    brightness,
                );
                if local_energy > 0.015 {
                    let color = mix_color(BG, C::from_rgb(255, 186, 76), brightness + local_energy * 0.28);
                    let depth = (2.0 + local_energy * 3.0 + (wildness - 1.0) * 1.2).floor().min(8.0) as u32;
                    mutated_line(
                        &painter,
                        last,
                        q,
                        depth,
                        local_energy,
                        wildness,
                        (step as u32).wrapping_mul(31) + arc_index as u32,
                        color,
                    );
                } else {
                    let _ = mid;
                    painter.line_segment([last, q], egui::Stroke::new(2.0_f32, base_color));
                }
            }
            step += 1;
        }
        arc_index += 1;
    }
    ctx.request_repaint_after(Duration::from_millis(33));
}

impl Dashboard {
    fn feedback(&self, ui: &mut Ui) {
        if self.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                sub(ui, self.t("Working…", "Memproses…"));
            });
        }
        if !self.error.is_empty() {
            ui.colored_label(RED, &self.error);
        }
        if !self.notice.is_empty() {
            ui.colored_label(TEAL, &self.notice);
        }
    }
    fn login_ui(&mut self, ctx: &Context, ui: &mut Ui) {
        pixel_fractal(ctx, ui);
        let content_height = if self.login_started { 510. } else { 460. };
        let top = ((ui.available_height() - content_height) * 0.5).max(12.);
        ui.add_space(top);
        let width = ui.available_width().min(348.);
        ui.vertical_centered(|ui| {
            ui.allocate_ui_with_layout(vec2(width, 0.), Layout::top_down(Align::Center), |ui| {
                ui.set_width(width);
                pixel_animated_sprite(ui, &goldfish_animation(), 3.5, false);
                ui.add_space(18.);
                let heading = if self.login_started && self.login == Login::Register {
                    "Create your account"
                } else {
                    "Sign in to Kioku"
                };
                ui.label(R::new(heading).size(21.).strong().color(INK));
                ui.add_space(18.);
                for (label, provider) in [
                    ("Continue with Google", "Google"),
                    ("Continue with GitHub", "GitHub"),
                ] {
                    if oauth_button(ui, width, label, provider)
                        .on_hover_text("OAuth provider is not configured yet")
                        .clicked()
                    {
                        self.error = format!("{provider} sign-in is not configured yet.");
                    }
                    ui.add_space(8.);
                }
                ui.add_space(4.);
                let (rect, _) = ui.allocate_exact_size(vec2(width, 20.), egui::Sense::hover());
                let painter = ui.painter();
                let galley = painter.layout_no_wrap(
                    "Or continue with".into(),
                    egui::FontId::monospace(12.),
                    MUTED,
                );
                let gap = 10.;
                let line_y = rect.center().y;
                let left_end = rect.center().x - galley.size().x / 2. - gap;
                let right_start = rect.center().x + galley.size().x / 2. + gap;
                let stroke = Stroke::new(1., LINE);
                painter.line_segment(
                    [egui::pos2(rect.left(), line_y), egui::pos2(left_end, line_y)],
                    stroke,
                );
                painter.line_segment(
                    [egui::pos2(right_start, line_y), egui::pos2(rect.right(), line_y)],
                    stroke,
                );
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Or continue with",
                    egui::FontId::monospace(12.),
                    MUTED,
                );
                ui.add_space(8.);
                if self.login_started && self.login == Login::Register {
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.label(R::new("Full name").size(13.).color(INK));
                    });
                    field(ui, &mut self.name, "Full name", false);
                    ui.add_space(6.);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.label(R::new("Email address").size(13.).color(INK));
                });
                let enter_email = field(ui, &mut self.email, "hello@domain.com", false);
                if !self.login_started {
                    ui.add_space(4.);
                    let ready = self.email.contains('@') && !self.busy();
                    let button = Button::new(R::new("Continue").size(14.).strong().color(INK))
                        .fill(PAPER)
                        .stroke(Stroke::new(1., LINE))
                        .corner_radius(0)
                        .min_size(vec2(width, 38.));
                    if (ui.add_enabled(ready, button).clicked() || enter_email) && ready {
                        self.login = Login::Email;
                        self.login_started = true;
                        self.error.clear();
                    }
                    self.feedback(ui);
                    ui.add_space(18.);
                    let prefix = "Don't have an account yet?";
                    let link_label = "Create account";
                    let font = egui::FontId::monospace(14.);
                    let prefix_w = ui
                        .painter()
                        .layout_no_wrap(prefix.into(), font.clone(), MUTED)
                        .size()
                        .x;
                    let link_w = ui
                        .painter()
                        .layout_no_wrap(link_label.into(), font, INK)
                        .size()
                        .x;
                    let total = prefix_w + ui.spacing().item_spacing.x + link_w;
                    ui.horizontal(|ui| {
                        ui.add_space(((width - total) * 0.5).max(0.));
                        sub(ui, prefix);
                        if ui.link(R::new(link_label).strong().color(GOLD)).clicked() {
                            self.login = Login::Register;
                            self.login_started = true;
                            self.error.clear();
                        }
                    });
                    return;
                }
                let expand = ease_out_cubic(ctx.animate_value_with_time(
                    ui.id().with("email-expand"),
                    if self.login_started { 1.0 } else { 0.0 },
                    0.22,
                ));
                ui.scope(|ui| {
                    ui.multiply_opacity(expand.max(0.05));
                    ui.set_width(width);
                    ui.add_space(6.);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.label(R::new("Password").size(13.).color(INK));
                    });
                    let enter_password = field(ui, &mut self.password, "Password", true);
                    ui.add_space(6.);
                    let ready = self.email.contains('@')
                        && !self.password.is_empty()
                        && (self.login != Login::Register || !self.name.trim().is_empty())
                        && !self.busy();
                    let label = if self.busy() {
                        "Working…"
                    } else if self.login == Login::Register {
                        "Create account"
                    } else {
                        "Continue"
                    };
                    let button = Button::new(R::new(label).size(14.).strong().color(BG))
                        .fill(GOLD)
                        .stroke(Stroke::new(1., GOLD))
                        .corner_radius(0)
                        .min_size(vec2(width, 38.));
                    if (ui.add_enabled(ready, button).clicked() || enter_email || enter_password)
                        && ready
                    {
                        self.submit_login(ctx)
                    }
                    self.feedback(ui);
                    ui.add_space(14.);
                    let (prefix, link_label) = if self.login == Login::Register {
                        ("Already have an account?", "Sign in")
                    } else {
                        ("Don't have an account yet?", "Create account")
                    };
                    let font = egui::FontId::monospace(14.);
                    let prefix_w = ui
                        .painter()
                        .layout_no_wrap(prefix.into(), font.clone(), MUTED)
                        .size()
                        .x;
                    let link_w = ui
                        .painter()
                        .layout_no_wrap(link_label.into(), font, GOLD)
                        .size()
                        .x;
                    let total = prefix_w + ui.spacing().item_spacing.x + link_w;
                    ui.horizontal(|ui| {
                        ui.add_space(((width - total) * 0.5).max(0.));
                        sub(ui, prefix);
                        if ui.link(R::new(link_label).strong().color(GOLD)).clicked() {
                            self.login = if self.login == Login::Register {
                                Login::Email
                            } else {
                                Login::Register
                            };
                            self.password.clear();
                            self.error.clear();
                        }
                    });
                });
            });
        });
    }
    fn caption(&self, p: Page) -> &'static str {
        match p {
            Page::Meetings => self.t("Meetings", "Rapat"),
            Page::Detail => self.t("Meeting details", "Detail rapat"),
            Page::Join => self.t("Join meeting", "Gabung rapat"),
            Page::Knowledge => self.t("Knowledge", "Pengetahuan"),
            Page::Workspace => self.t("Workspace", "Ruang kerja"),
            Page::Settings => self.t("Account", "Akun"),
            Page::Webhook => "Webhook",
            Page::Tools => "API & MCP",
        }
    }
    fn nav(&mut self, ctx: &Context, ui: &mut Ui, compact: bool) {
        for page in [
            Page::Meetings,
            Page::Join,
            Page::Knowledge,
            Page::Workspace,
            Page::Settings,
        ] {
            if self.api.session.is_empty() && matches!(page, Page::Knowledge | Page::Workspace) {
                continue;
            }
            if self.api.meeting.is_empty() && matches!(page, Page::Join) {
                continue;
            }
            let selected =
                page == self.page || (page == Page::Meetings && self.page == Page::Detail);
            let width = if compact { 200. } else { ui.available_width() };
            let (rect, response) = ui.allocate_exact_size(vec2(width, 36.), egui::Sense::click());
            let response = if self.busy() {
                response
            } else {
                response.on_hover_cursor(egui::CursorIcon::PointingHand)
            };
            let hover_t = ease_out_cubic(ctx.animate_bool_with_time(
                response.id.with("hover"),
                response.hovered() && !self.busy(),
                0.14,
            ));
            let selected_t = ease_out_cubic(ctx.animate_bool_with_time(
                response.id.with("selected"),
                selected,
                0.18,
            ));
            if ui.is_rect_visible(rect) {
                let hover_bg = C::from_rgb(23, 23, 23);
                let active_bg = C::from_rgb(23, 23, 23);
                let bg = mix_color(
                    mix_color(C::TRANSPARENT, hover_bg, hover_t),
                    active_bg,
                    selected_t,
                );
                let painter = ui.painter();
                painter.rect_filled(rect, 0.0, bg);
                if selected_t > 0.001 {
                    let stroke_color = C::from_rgba_unmultiplied(
                        TEAL.r(),
                        TEAL.g(),
                        TEAL.b(),
                        (selected_t * 255.0) as u8,
                    );
                    painter.rect_stroke(
                        rect,
                        0.0,
                        Stroke::new(1.0, stroke_color),
                        egui::StrokeKind::Inside,
                    );
                }
                let icon_rect = egui::Rect::from_center_size(
                    egui::pos2(rect.left() + 18., rect.center().y),
                    vec2(16., 16.),
                );
                let fg = mix_color(
                    MUTED,
                    C::WHITE,
                    hover_t.max(selected_t),
                );
                nav_icon(ui, icon_rect, page, fg);
                painter.text(
                    egui::pos2(rect.left() + 36., rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    self.caption(page),
                    egui::FontId::monospace(13.),
                    fg,
                );
            }
            if response.clicked() && !self.busy() {
                self.open(ctx, page);
                if compact {
                    ui.close();
                }
            }
            ui.add_space(2.);
        }
    }
    fn content(&mut self, ctx: &Context, ui: &mut Ui) {
        ui.set_width(ui.available_width().min(1050.));
        ui.horizontal_wrapped(|ui| {
            ui.label(
                R::new(self.caption(self.page))
                    .size(27.)
                    .strong()
                    .color(INK),
            );
            if self.page == Page::Meetings && !self.api.meeting.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if primary(ui, self.t("+ Join meeting", "+ Gabung rapat"), !self.busy()) {
                        self.open(ctx, Page::Join)
                    }
                });
            }
        });
        self.feedback(ui);
        ui.add_space(6.);
        match self.page {
            Page::Meetings => self.meeting_list(ctx, ui),
            Page::Detail => self.meeting_detail(ctx, ui),
            Page::Join => self.join(ctx, ui),
            Page::Knowledge => self.knowledge(ctx, ui),
            Page::Workspace => self.workspace(ctx, ui),
            Page::Settings => self.settings(ctx, ui),
            Page::Webhook => self.webhook(ctx, ui),
            Page::Tools => self.tools(ui),
        }
    }
}
impl eframe::App for Dashboard {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.render(ctx);
    }
}
impl Dashboard {
    pub(crate) fn render(&mut self, ctx: &Context) {
        self.poll(ctx);
        let signed = !self.profile.is_null();
        let compact = ctx.content_rect().width() < 760.;
        if signed && !compact {
            egui::SidePanel::left("sidebar")
                .exact_width(230.)
                .resizable(false)
                .frame(Frame::new().fill(BG).stroke(Stroke::new(1., LINE)).inner_margin(14))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        pixel_animated_sprite(ui, &goldfish_animation(), 2.0, false);
                        ui.add_space(4.);
                        ui.vertical(|ui| {
                            ui.label(R::new(text(&self.profile, "workspace_name")).size(13.).strong().color(INK));
                            ui.label(R::new(text(&self.profile, "email")).size(10.).color(MUTED));
                        });
                    });
                    ui.add_space(12.);
                    ui.separator();
                    ui.add_space(8.);
                    self.nav(ctx, ui, false);
                    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                        if ui.button(self.t("Sign out", "Keluar")).clicked() {
                            self.sign_out(ctx)
                        }
                        sub(ui, text(&self.profile, "role"));
                    });
                });
        } else if signed {
            egui::TopBottomPanel::top("mobile").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    brand(ui);
                    ui.menu_button("Menu", |ui| self.nav(ctx, ui, true));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(self.t("Sign out", "Keluar")).clicked() {
                            self.sign_out(ctx)
                        }
                    });
                });
            });
        }
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(if compact { 14 } else { 32 }),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(self.page)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.restoring {
                            ui.add_space(((ui.available_height() - 160.) * 0.34).max(20.));
                            ui.vertical_centered(|ui| {
                                ui.allocate_ui_with_layout(vec2(348., 0.), Layout::top_down(Align::Center), |ui| {
                                    pixel_animated_sprite(ui, &goldfish_animation(), 3.0, false);
                                    ui.add_space(12.);
                                    ui.label(R::new("Opening Kioku…").size(14.).color(MUTED));
                                });
                            });
                        } else if self.profile.is_null() {
                            self.login_ui(ctx, ui)
                        } else {
                            self.content(ctx, ui)
                        }
                    });
            });
    }
}
