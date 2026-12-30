use egui::{
    style::{Selection, WidgetVisuals, Widgets},
    Color32, Context, CornerRadius, FontFamily, FontId, Shadow, Stroke, Style, TextStyle, Visuals,
};

// Palette tokens — Matte dark developer utility aesthetic
pub const BG_CANVAS: Color32 = Color32::from_rgb(0x0E, 0x11, 0x16);
pub const BG_SURFACE: Color32 = Color32::from_rgb(0x16, 0x1B, 0x22);
pub const BG_ELEVATED: Color32 = Color32::from_rgb(0x1C, 0x22, 0x2B);
pub const BORDER_HAIRLINE: Color32 = Color32::from_rgb(0x26, 0x2C, 0x36);
pub const ACCENT: Color32 = Color32::from_rgb(0x4A, 0x8F, 0xE7);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xF2, 0xF4, 0xF8);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x9B, 0xA3, 0xB0);
pub const TEXT_DISABLED: Color32 = Color32::from_rgb(0x5E, 0x67, 0x75);

// Geometry tokens
pub const RADIUS_CONTROL: u8 = 4;
pub const RADIUS_BAR: u8 = 2;
pub const SIDEBAR_WIDTH: f32 = 248.0;

pub const CONTROL_CORNER_RADIUS: CornerRadius = CornerRadius::same(RADIUS_CONTROL);
pub const BAR_CORNER_RADIUS: CornerRadius = CornerRadius::same(RADIUS_BAR);

pub fn hairline_stroke() -> Stroke {
    Stroke::new(1.0, BORDER_HAIRLINE)
}

pub fn apply_theme(ctx: &Context) {
    // Flat matte dark visuals — no drop shadows, no neon glow
    let mut visuals = Visuals::dark();
    visuals.dark_mode = true;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.panel_fill = BG_CANVAS;
    visuals.window_fill = BG_SURFACE;
    visuals.extreme_bg_color = BG_CANVAS;
    visuals.faint_bg_color = BG_SURFACE;
    visuals.window_stroke = hairline_stroke();
    visuals.window_corner_radius = CONTROL_CORNER_RADIUS;
    visuals.menu_corner_radius = CONTROL_CORNER_RADIUS;
    visuals.window_shadow = Shadow::NONE;
    visuals.popup_shadow = Shadow::NONE;

    visuals.selection = Selection {
        bg_fill: Color32::from_rgba_unmultiplied(0x4A, 0x8F, 0xE7, 0x2E),
        stroke: Stroke::new(1.0, ACCENT),
    };

    visuals.widgets = Widgets {
        noninteractive: WidgetVisuals {
            weak_bg_fill: BG_SURFACE,
            bg_fill: BG_SURFACE,
            bg_stroke: hairline_stroke(),
            fg_stroke: Stroke::new(1.0, TEXT_PRIMARY),
            corner_radius: CONTROL_CORNER_RADIUS,
            expansion: 0.0,
        },
        inactive: WidgetVisuals {
            weak_bg_fill: BG_ELEVATED,
            bg_fill: BG_ELEVATED,
            bg_stroke: hairline_stroke(),
            fg_stroke: Stroke::new(1.0, TEXT_PRIMARY),
            corner_radius: CONTROL_CORNER_RADIUS,
            expansion: 0.0,
        },
        hovered: WidgetVisuals {
            weak_bg_fill: Color32::from_rgb(0x22, 0x29, 0x33),
            bg_fill: Color32::from_rgb(0x22, 0x29, 0x33),
            bg_stroke: Stroke::new(1.0, Color32::from_rgb(0x36, 0x3E, 0x4C)),
            fg_stroke: Stroke::new(1.0, TEXT_PRIMARY),
            corner_radius: CONTROL_CORNER_RADIUS,
            expansion: 0.0,
        },
        active: WidgetVisuals {
            weak_bg_fill: Color32::from_rgb(0x26, 0x30, 0x3D),
            bg_fill: Color32::from_rgb(0x26, 0x30, 0x3D),
            bg_stroke: Stroke::new(1.0, ACCENT),
            fg_stroke: Stroke::new(1.0, TEXT_PRIMARY),
            corner_radius: CONTROL_CORNER_RADIUS,
            expansion: 0.0,
        },
        open: WidgetVisuals {
            weak_bg_fill: BG_ELEVATED,
            bg_fill: BG_ELEVATED,
            bg_stroke: Stroke::new(1.0, ACCENT),
            fg_stroke: Stroke::new(1.0, TEXT_PRIMARY),
            corner_radius: CONTROL_CORNER_RADIUS,
            expansion: 0.0,
        },
    };

    let mut style = Style {
        // Crisp typography hierarchy
        text_styles: [
            (
                TextStyle::Heading,
                FontId::new(22.0, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(12.5, FontFamily::Proportional),
            ),
            (
                TextStyle::Small,
                FontId::new(11.5, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(12.5, FontFamily::Monospace),
            ),
        ]
        .into(),
        visuals,
        ..Style::default()
    };

    // Generous, calm spacing
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.window_margin = egui::Margin::same(12);
    style.spacing.interact_size = egui::vec2(40.0, 26.0);

    ctx.set_theme(egui::Theme::Dark);
    ctx.set_style_of(egui::Theme::Dark, style);
}
