use crate::{api::Task, app::*};
use egui::{
    vec2, Align, Button, Color32 as C, Context, Frame, Layout, RichText as R, Stroke, TextEdit, Ui,
};
use egui_pixel_kit::{ease_out_cubic, mix_color, pixel_panel, PixelTheme};
use serde_json::{json, Value};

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

fn paint_logo(painter: &egui::Painter, rect: egui::Rect, cell: f32) {
    let fish = [
        "......####...",
        "#...########.",
        "##.#####++###",
        "###.#######@#",
        "##.####++++##",
        "#...###+++##.",
        ".....######..",
    ];
    let gold = C::from_rgb(255, 140, 0);
    let light = C::from_rgb(255, 184, 77);
    let origin = rect.center() - vec2(13.0 * cell / 2.0, 7.0 * cell / 2.0);
    for (y, row) in fish.iter().enumerate() {
        for (x, ch) in row.chars().enumerate() {
            let color = match ch {
                '#' => gold,
                '+' => light,
                '@' => BG,
                _ => continue,
            };
            let min = origin + vec2(x as f32 * cell, y as f32 * cell);
            painter.rect_filled(egui::Rect::from_min_size(min, vec2(cell, cell)), 0.0, color);
        }
    }
}
fn brand(ui: &mut Ui) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(34., 34.), egui::Sense::hover());
        paint_logo(ui.painter(), rect, 2.5);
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
        Page::Admin => &[
            "########",
            "#......#",
            "#.#..#.#",
            "#..##..#",
            "#......#",
            ".#....#.",
            "..####..",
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
fn paint_oauth_icon(painter: &egui::Painter, rect: egui::Rect, provider: &str) {
    let (pattern, color): (&[&str], C) = if provider == "Google" {
        (
            &[
                "..#####..",
                ".#.....#.",
                "#........",
                "#...####.",
                "#...#....",
                "#...#....",
                ".#...#.#.",
                "..###.#..",
            ],
            C::from_rgb(66, 133, 244),
        )
    } else {
        (
            &[
                "...####...",
                "..######..",
                ".########.",
                "##.####.##",
                "##.####.##",
                "##########",
                ".########.",
                "..##..##..",
                ".#.#..#.#.",
            ],
            INK,
        )
    };
    let cell = (rect.width() / 10.0).floor().max(1.0);
    let origin = rect.center()
        - vec2(
            pattern[0].chars().count() as f32 * cell / 2.0,
            pattern.len() as f32 * cell / 2.0,
        );
    for (y, row) in pattern.iter().enumerate() {
        for (x, ch) in row.chars().enumerate() {
            if ch == '#' {
                let min = origin + vec2(x as f32 * cell, y as f32 * cell);
                painter.rect_filled(
                    egui::Rect::from_min_size(min, vec2(cell, cell)),
                    0.0,
                    color,
                );
            }
        }
    }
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
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 24., rect.center().y),
            vec2(16., 16.),
        );
        paint_oauth_icon(painter, icon_rect, provider);
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::monospace(14.),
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
            .hint_text(hint)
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
        let content_height = if self.login_started { 510. } else { 460. };
        let top = ((ui.available_height() - content_height) * 0.5).max(12.);
        ui.add_space(top);
        let width = ui.available_width().min(348.);
        ui.vertical_centered(|ui| {
            ui.allocate_ui_with_layout(vec2(width, 0.), Layout::top_down(Align::Center), |ui| {
                ui.set_width(width);
                let (logo, _) = ui.allocate_exact_size(vec2(56., 56.), egui::Sense::hover());
                ui.painter().rect_filled(logo, 0.0, PAPER);
                ui.painter().rect_stroke(
                    logo,
                    0.0,
                    Stroke::new(1., INK),
                    egui::StrokeKind::Inside,
                );
                paint_logo(ui.painter(), logo, 3.0);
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
                        if ui.link(R::new(link_label).strong().color(INK)).clicked() {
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
                let height = 170. * expand;
                ui.allocate_ui_with_layout(vec2(width, height), Layout::top_down(Align::Center), |ui| {
                    ui.set_clip_rect(ui.max_rect());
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
                    let link_label = if self.login == Login::Register {
                        "Already have an account? Sign in"
                    } else {
                        "Don't have an account yet? Create account"
                    };
                    let link_w = ui
                        .painter()
                        .layout_no_wrap(link_label.into(), egui::FontId::monospace(14.), INK)
                        .size()
                        .x;
                    ui.horizontal(|ui| {
                        ui.add_space(((width - link_w) * 0.5).max(0.));
                        if ui.link(R::new(link_label).strong().color(INK)).clicked() {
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
            Page::Admin => "Admin",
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
            Page::Admin,
        ] {
            if page == Page::Admin && self.profile["role"] != "admin" {
                continue;
            }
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
            Page::Admin => self.admin(ctx, ui),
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
                        let (avatar, _) = ui.allocate_exact_size(vec2(28., 28.), egui::Sense::hover());
                        ui.painter().rect_filled(avatar, 0.0, PAPER);
                        ui.painter().rect_stroke(
                            avatar,
                            0.0,
                            Stroke::new(1., LINE),
                            egui::StrokeKind::Inside,
                        );
                        paint_logo(ui.painter(), avatar, 2.0);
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
                        if self.profile.is_null() {
                            self.login_ui(ctx, ui)
                        } else {
                            self.content(ctx, ui)
                        }
                    });
            });
    }
}
