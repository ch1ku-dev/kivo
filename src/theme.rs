use std::fs;

use egui::{
    style::{Selection, WidgetVisuals, Widgets},
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Shadow, Stroke,
    Style, TextStyle, Visuals,
};

// Solid dark fallback colors (Windows 10 / non-backdrop renderers)
pub const BG_WINDOW_SOLID: Color32 = Color32::from_rgb(0x0E, 0x11, 0x16);
pub const BG_SIDEBAR_SOLID: Color32 = Color32::from_rgb(0x13, 0x17, 0x1E);
pub const BG_BAR_SOLID: Color32 = Color32::from_rgb(0x10, 0x14, 0x1A);

// Arke-inspired translucent dark layered surfaces (premultiplied RGBA)
// Deep enough to preserve crisp dark-glass contrast over bright wallpapers & Acrylic.
pub const BG_WINDOW_TRANSLUCENT: Color32 = Color32::from_rgba_premultiplied(13, 16, 20, 236);
pub const BG_SIDEBAR_TRANSLUCENT: Color32 = Color32::from_rgba_premultiplied(15, 18, 24, 220);
pub const BG_BAR_TRANSLUCENT: Color32 = Color32::from_rgba_premultiplied(14, 17, 23, 230);

// Recessed controls, hairlines, and states (premultiplied RGBA)
pub const BG_SURFACE: Color32 = Color32::from_rgba_premultiplied(20, 24, 32, 238);
pub const BG_SURFACE_SOLID: Color32 = Color32::from_rgb(0x15, 0x1A, 0x22);
pub const BG_TOOLTIP: Color32 = Color32::from_rgb(0x15, 0x1A, 0x22);
pub const BORDER_POPUP: Color32 = Color32::from_rgb(0x2B, 0x32, 0x3D);
pub const MENU_CORNER_RADIUS: CornerRadius = CornerRadius::same(6);
pub const BG_RECESSED: Color32 = Color32::from_rgba_premultiplied(14, 14, 14, 14);
pub const BG_HOVER: Color32 = Color32::from_rgba_premultiplied(16, 16, 16, 16);
pub const BG_PRESSED: Color32 = Color32::from_rgba_premultiplied(26, 26, 26, 26);
pub const BG_SELECTED: Color32 = Color32::from_rgba_premultiplied(14, 28, 46, 46);

pub const BORDER_HAIRLINE: Color32 = Color32::from_rgb(0x22, 0x28, 0x32);
pub const BORDER_RECESSED: Color32 = Color32::from_rgba_premultiplied(24, 24, 24, 24);
pub const BORDER_STRONG: Color32 = Color32::from_rgba_premultiplied(38, 38, 38, 38);
pub const BAR_TRACK: Color32 = Color32::from_rgba_premultiplied(32, 32, 32, 32);

// Restrained cool blue accent & AAA-contrast neutrals
pub const ACCENT: Color32 = Color32::from_rgb(0x4C, 0x9A, 0xFF);
pub const ACCENT_TEXT: Color32 = Color32::from_rgb(0x79, 0xB8, 0xFF);
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(0x79, 0xB8, 0xFF);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xF0, 0xF3, 0xF8);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0xA4, 0xAE, 0xBC);
pub const TEXT_DISABLED: Color32 = Color32::from_rgb(0x78, 0x83, 0x94);
pub const WIN_CLOSE_HOVER: Color32 = Color32::from_rgb(0xC4, 0x2B, 0x1C);

// Compact file-manager geometry tokens
pub const TOP_BAR_HEIGHT: f32 = 38.0;
pub const STATUS_BAR_HEIGHT: f32 = 24.0;
pub const SIDEBAR_EXPANDED_WIDTH: f32 = 208.0;
pub const SIDEBAR_COLLAPSED_WIDTH: f32 = 48.0;
pub const RADIUS_CONTROL: u8 = 4;
pub const RADIUS_BAR: u8 = 2;

pub const CONTROL_CORNER_RADIUS: CornerRadius = CornerRadius::same(RADIUS_CONTROL);
pub const BAR_CORNER_RADIUS: CornerRadius = CornerRadius::same(RADIUS_BAR);

pub fn hairline_stroke() -> Stroke {
    Stroke::new(1.0, BORDER_HAIRLINE)
}

pub fn recessed_stroke() -> Stroke {
    Stroke::new(1.0, BORDER_RECESSED)
}

pub fn strong_hairline_stroke() -> Stroke {
    Stroke::new(1.0, BORDER_STRONG)
}

pub fn window_fill(translucent: bool) -> Color32 {
    if translucent {
        BG_WINDOW_TRANSLUCENT
    } else {
        BG_WINDOW_SOLID
    }
}

pub fn sidebar_fill(translucent: bool) -> Color32 {
    if translucent {
        BG_SIDEBAR_TRANSLUCENT
    } else {
        BG_SIDEBAR_SOLID
    }
}

pub fn bar_fill(translucent: bool) -> Color32 {
    if translucent {
        BG_BAR_TRANSLUCENT
    } else {
        BG_BAR_SOLID
    }
}

#[derive(Debug, Clone)]
pub struct FontReport {
    pub proportional: &'static str,
    pub monospace: &'static str,
}

/// Loads native Windows system fonts with graceful fallback to built-in `egui` defaults.
pub fn load_system_fonts(ctx: &Context) -> FontReport {
    let mut fonts = FontDefinitions::default();
    let mut prop_used = "egui default";
    let mut mono_used = "egui default";

    for (key, path, label) in [
        (
            "segoe_ui_var",
            r"C:\Windows\Fonts\SegUIVar.ttf",
            "SegUIVar.ttf",
        ),
        ("segoe_ui", r"C:\Windows\Fonts\segoeui.ttf", "segoeui.ttf"),
    ] {
        if let Ok(bytes) = fs::read(path) {
            fonts
                .font_data
                .insert(key.to_owned(), FontData::from_owned(bytes).into());
            if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
                list.insert(0, key.to_owned());
            }
            prop_used = label;
            break;
        }
    }

    for (key, path, label) in [
        (
            "cascadia_mono",
            r"C:\Windows\Fonts\CascadiaMono.ttf",
            "CascadiaMono.ttf",
        ),
        ("consolas", r"C:\Windows\Fonts\consola.ttf", "consola.ttf"),
    ] {
        if let Ok(bytes) = fs::read(path) {
            fonts
                .font_data
                .insert(key.to_owned(), FontData::from_owned(bytes).into());
            if let Some(list) = fonts.families.get_mut(&FontFamily::Monospace) {
                list.insert(0, key.to_owned());
            }
            mono_used = label;
            break;
        }
    }

    ctx.set_fonts(fonts);
    FontReport {
        proportional: prop_used,
        monospace: mono_used,
    }
}

pub fn apply_theme(ctx: &Context) -> FontReport {
    let font_report = load_system_fonts(ctx);

    let mut visuals = Visuals::dark();
    visuals.dark_mode = true;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.panel_fill = Color32::TRANSPARENT;
    visuals.window_fill = BG_TOOLTIP;
    visuals.extreme_bg_color = Color32::from_rgba_premultiplied(8, 10, 14, 215);
    visuals.faint_bg_color = BG_SURFACE;
    visuals.window_stroke = Stroke::new(1.0, BORDER_POPUP);
    visuals.window_corner_radius = MENU_CORNER_RADIUS;
    visuals.menu_corner_radius = MENU_CORNER_RADIUS;
    visuals.window_shadow = Shadow::NONE;
    visuals.popup_shadow = Shadow::NONE;

    visuals.selection = Selection {
        bg_fill: BG_SELECTED,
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
            weak_bg_fill: BG_RECESSED,
            bg_fill: BG_RECESSED,
            bg_stroke: recessed_stroke(),
            fg_stroke: Stroke::new(1.0, TEXT_PRIMARY),
            corner_radius: CONTROL_CORNER_RADIUS,
            expansion: 0.0,
        },
        hovered: WidgetVisuals {
            weak_bg_fill: BG_HOVER,
            bg_fill: BG_HOVER,
            bg_stroke: strong_hairline_stroke(),
            fg_stroke: Stroke::new(1.0, TEXT_PRIMARY),
            corner_radius: CONTROL_CORNER_RADIUS,
            expansion: 0.0,
        },
        active: WidgetVisuals {
            weak_bg_fill: BG_PRESSED,
            bg_fill: BG_PRESSED,
            bg_stroke: Stroke::new(1.0, ACCENT),
            fg_stroke: Stroke::new(1.0, TEXT_PRIMARY),
            corner_radius: CONTROL_CORNER_RADIUS,
            expansion: 0.0,
        },
        open: WidgetVisuals {
            weak_bg_fill: BG_SURFACE_SOLID,
            bg_fill: BG_SURFACE_SOLID,
            bg_stroke: Stroke::new(1.0, ACCENT),
            fg_stroke: Stroke::new(1.0, TEXT_PRIMARY),
            corner_radius: CONTROL_CORNER_RADIUS,
            expansion: 0.0,
        },
    };

    let mut style = Style {
        text_styles: [
            (
                TextStyle::Heading,
                FontId::new(14.0, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(12.5, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(12.5, FontFamily::Proportional),
            ),
            (
                TextStyle::Small,
                FontId::new(11.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(12.0, FontFamily::Monospace),
            ),
        ]
        .into(),
        visuals,
        ..Style::default()
    };

    style.spacing.item_spacing = egui::vec2(6.0, 4.0);
    style.spacing.button_padding = egui::vec2(8.0, 3.0);
    style.spacing.window_margin = egui::Margin::same(8);
    style.spacing.interact_size = egui::vec2(28.0, 24.0);
    style.spacing.tooltip_width = 340.0;

    ctx.set_theme(egui::Theme::Dark);
    ctx.set_style_of(egui::Theme::Dark, style);

    font_report
}
