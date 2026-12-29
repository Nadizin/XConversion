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
    visuals.extreme_bg_color = BG_ELEVATED;
    visuals.faint_bg_color = BG_ELEVATED;
    visuals.slider_trailing_fill = true;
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
    let w = ui.available_width();
    let btn = egui::Button::new(RichText::new(label).size(14.5).strong().color(txt))
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, fill))
        .corner_radius(CornerRadius::same(10));
    ui.add_enabled_ui(enabled, |ui| ui.add_sized(Vec2::new(w, 48.0), btn))
        .inner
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
    let w = ui.available_width();
    let btn = egui::Button::new(RichText::new(label).size(14.5).strong().color(ACCENT_ERR))
        .fill(Color32::from_rgb(31, 8, 8))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(115, 31, 31)))
        .corner_radius(CornerRadius::same(10));
    ui.add_sized(Vec2::new(w, 48.0), btn)
}

pub fn slider_u8(
    ui: &mut egui::Ui,
    value: &mut u8,
    range: std::ops::RangeInclusive<u8>,
) -> egui::Response {
    let mut v = *value as u32;
    let resp = slider_u32(ui, &mut v, *range.start() as u32, *range.end() as u32);
    *value = v.clamp(*range.start() as u32, *range.end() as u32) as u8;
    resp
}

pub fn slider_u16(
    ui: &mut egui::Ui,
    value: &mut u16,
    range: std::ops::RangeInclusive<u16>,
) -> egui::Response {
    let mut v = *value as u32;
    let resp = slider_u32(ui, &mut v, *range.start() as u32, *range.end() as u32);
    *value = v.clamp(*range.start() as u32, *range.end() as u32) as u16;
    resp
}

fn slider_u32(ui: &mut egui::Ui, value: &mut u32, min: u32, max: u32) -> egui::Response {
    let w = ui.available_width().max(120.0);
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, 36.0), egui::Sense::click_and_drag());

    let pad = 12.0;
    let track_left = rect.left() + pad;
    let track_right = (rect.right() - pad).max(track_left + 1.0);
    let track_w = track_right - track_left;

    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - track_left) / track_w).clamp(0.0, 1.0);
            let next = (min as f32 + t * (max - min) as f32).round() as u32;
            let next = next.clamp(min, max);
            if next != *value {
                *value = next;
                resp.mark_changed();
            }
        }
    }

    if ui.is_rect_visible(rect) {
        let frac = if max > min {
            ((*value).clamp(min, max) - min) as f32 / (max - min) as f32
        } else {
            0.0
        };
        let thumb_x = track_left + frac * track_w;
        let cy = rect.center().y;
        let painter = ui.painter();

        // Unfilled track
        let rail_bg = egui::Rect::from_min_max(
            egui::pos2(track_left, cy - 3.0),
            egui::pos2(track_right, cy + 3.0),
        );
        painter.rect_filled(rail_bg, CornerRadius::same(3), Color32::from_rgb(56, 56, 56));

        // Active filled track
        let fill_right = thumb_x.max(track_left + 3.0).min(track_right);
        let rail_fg = egui::Rect::from_min_max(
            egui::pos2(track_left, cy - 3.0),
            egui::pos2(fill_right, cy + 3.0),
        );
        painter.rect_filled(rail_fg, CornerRadius::same(3), TEXT_PRIMARY);

        // Solid thumb handle
        let radius = if resp.dragged() || resp.hovered() {
            12.0
        } else {
            10.5
        };
        painter.circle(
            egui::pos2(thumb_x, cy),
            radius,
            TEXT_PRIMARY,
            Stroke::new(2.0_f32, BG_PURE_BLACK),
        );
    }

    resp
}

pub fn accordion_button(ui: &mut egui::Ui, label: &str, open: bool) -> egui::Response {
    let w = ui.available_width().max(120.0);
    let height = 44.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, height), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if resp.hovered() || resp.is_pointer_button_down_on() {
            BG_ELEVATED
        } else {
            BG_SURFACE
        };
        let border = if open || resp.hovered() {
            BORDER_STRONG
        } else {
            BORDER_SUBTLE
        };
        painter.rect_filled(rect, CornerRadius::same(8), fill);
        painter.rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, border),
            egui::StrokeKind::Inside,
        );

        let galley = painter.layout_no_wrap(
            label.to_owned(),
            egui::FontId::proportional(13.0),
            TEXT_PRIMARY,
        );
        let text_pos = egui::pos2(rect.left() + 12.0, rect.center().y - galley.size().y / 2.0);
        painter
            .with_clip_rect(rect.shrink2(Vec2::new(10.0, 2.0)))
            .galley(text_pos, galley, TEXT_PRIMARY);

        // Vector triangle chevron (avoids missing Unicode glyphs in bundled fonts)
        let cx = rect.right() - 18.0;
        let cy = rect.center().y;
        let half_w = 5.0;
        let half_h = 3.2;
        let points = if open {
            vec![
                egui::pos2(cx, cy - half_h),
                egui::pos2(cx - half_w, cy + half_h),
                egui::pos2(cx + half_w, cy + half_h),
            ]
        } else {
            vec![
                egui::pos2(cx - half_w, cy - half_h),
                egui::pos2(cx + half_w, cy - half_h),
                egui::pos2(cx, cy + half_h),
            ]
        };
        painter.add(egui::Shape::convex_polygon(
            points,
            TEXT_MUTED,
            Stroke::NONE,
        ));
    }
    resp
}

pub fn section_header(ui: &mut egui::Ui, title: &str, subtitle: Option<&str>) {
    ui.label(RichText::new(title).size(13.5).strong().color(TEXT_PRIMARY));
    if let Some(sub) = subtitle {
        ui.label(RichText::new(sub).size(11.5).color(TEXT_MUTED));
    }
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
