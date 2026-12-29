use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Vec2};

// Pure AMOLED Black & White palette matching xconversion-ui/src/theme.rs
pub const BG_PURE_BLACK: Color32 = Color32::from_rgb(0, 0, 0);
pub const BG_SURFACE: Color32 = Color32::from_rgb(10, 10, 10); // #0A0A0A
pub const BG_ELEVATED: Color32 = Color32::from_rgb(20, 20, 20); // #141414
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(36, 36, 36); // #242424
pub const BORDER_STRONG: Color32 = Color32::from_rgb(71, 71, 71); // #474747
pub const TEXT_PRIMARY: Color32 = Color32::WHITE;
pub const TEXT_MUTED: Color32 = Color32::from_rgb(143, 143, 143); // #8F8F8F
pub const ACCENT_OK: Color32 = Color32::from_rgb(41, 204, 112); // #29CC70
pub const ACCENT_WARN: Color32 = Color32::from_rgb(242, 173, 46);
pub const ACCENT_ERR: Color32 = Color32::from_rgb(239, 68, 68); // #EF4444

pub fn apply_amoled_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_PURE_BLACK;
    visuals.window_fill = BG_SURFACE;
    visuals.extreme_bg_color = BG_SURFACE;
    visuals.faint_bg_color = BG_ELEVATED;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.selection.bg_fill = Color32::from_rgb(60, 60, 60);
    visuals.selection.stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_MUTED);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = BG_SURFACE;
    visuals.widgets.inactive.weak_bg_fill = BG_SURFACE;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = BG_ELEVATED;
    visuals.widgets.hovered.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = BG_ELEVATED;
    visuals.widgets.active.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.widgets.open.bg_fill = BG_ELEVATED;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.open.corner_radius = CornerRadius::same(8);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.wrap_mode = Some(egui::TextWrapMode::Wrap);
    style.spacing.interact_size.y = 44.0;
    style.spacing.button_padding = Vec2::new(12.0, 10.0);
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.scroll.bar_width = 4.0;
    style.spacing.scroll.floating = true;
    style.spacing.scroll.foreground_color = true;
    ctx.set_style(style);
}

pub fn surface_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
}

pub fn banner_frame(border: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 10))
}

pub fn divider(ui: &mut egui::Ui) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, BORDER_SUBTLE);
}

pub fn pill(ui: &mut egui::Ui, label: &str, border: Color32, text_color: Color32) {
    egui::Frame::new()
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(20))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(10.5).color(text_color));
        });
}

pub fn primary_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    let fill = if enabled {
        TEXT_PRIMARY
    } else {
        Color32::from_rgb(38, 38, 38)
    };
    let txt = if enabled { BG_PURE_BLACK } else { TEXT_MUTED };
    let btn = egui::Button::new(RichText::new(label).size(14.5).strong().color(txt))
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, fill))
        .corner_radius(CornerRadius::same(10))
        .min_size(Vec2::new(ui.available_width(), 48.0));
    ui.add_enabled(enabled, btn)
}

pub fn ghost_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).size(13.0).color(TEXT_PRIMARY))
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(0.0, 40.0));
    ui.add(btn)
}

pub fn danger_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).size(14.5).strong().color(ACCENT_ERR))
        .fill(Color32::from_rgb(31, 8, 8))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(115, 31, 31)))
        .corner_radius(CornerRadius::same(10))
        .min_size(Vec2::new(ui.available_width(), 48.0));
    ui.add(btn)
}

pub fn segment_button(
    ui: &mut egui::Ui,
    label: &str,
    sublabel: Option<&str>,
    active: bool,
    width: f32,
    height: f32,
) -> egui::Response {
    let (fill, border, fg, sub_fg) = if active {
        (
            TEXT_PRIMARY,
            TEXT_PRIMARY,
            BG_PURE_BLACK,
            Color32::from_rgb(65, 65, 65),
        )
    } else {
        (BG_SURFACE, BORDER_SUBTLE, TEXT_PRIMARY, TEXT_MUTED)
    };
    let safe_w = width.max(44.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(safe_w, height), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let draw_fill = if !active && resp.hovered() {
            BG_ELEVATED
        } else {
            fill
        };
        p.rect_filled(rect, CornerRadius::same(8), draw_fill);
        p.rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, border),
            egui::StrokeKind::Inside,
        );
        let clipped = p.with_clip_rect(rect.shrink(4.0));
        let font_main = egui::FontId::proportional(12.5);
        if let Some(sub) = sublabel {
            let g1 = clipped.layout_no_wrap(label.to_owned(), font_main, fg);
            let g2 = clipped.layout_no_wrap(sub.to_owned(), egui::FontId::proportional(10.0), sub_fg);
            let gap = 1.0;
            let total_h = g1.size().y + g2.size().y + gap;
            let y0 = rect.center().y - total_h / 2.0;
            clipped.galley(
                egui::pos2(rect.center().x - g1.size().x / 2.0, y0),
                g1,
                fg,
            );
            clipped.galley(
                egui::pos2(rect.center().x - g2.size().x / 2.0, y0 + 16.0),
                g2,
                sub_fg,
            );
        } else {
            let g = clipped.layout_no_wrap(label.to_owned(), font_main, fg);
            clipped.galley(
                egui::pos2(
                    rect.center().x - g.size().x / 2.0,
                    rect.center().y - g.size().y / 2.0,
                ),
                g,
                fg,
            );
        }
    }
    resp
}
