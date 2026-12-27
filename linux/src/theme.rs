//! Argus's look: the colors and sizes come from `resources/theme.json`, which
//! the Windows application reads too.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
    Ui, vec2,
};
use serde_json::Value;
use std::sync::{Arc, LazyLock};

static DESIGN: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../resources/theme.json")).expect("resources/theme.json")
});

macro_rules! palette {
    ($($field:ident $key:literal),* $(,)?) => {
        pub struct Palette {
            $(pub $field: Color32,)*
            /// The color of a busy cell, before its strength.
            pub heat: Color32,
        }

        impl Palette {
            fn read(theme: &str) -> Self {
                let color = |key: &str| {
                    DESIGN[theme][key]
                        .as_str()
                        .and_then(parse_color)
                        .unwrap_or_else(|| panic!("theme.json: {theme}.{key}"))
                };
                Self { $($field: color($key),)* heat: color("heat-rgb") }
            }
        }
    };
}

palette! {
    accent "accent",
    on_accent "on-accent",
    ink "ink",
    ink_2 "ink-2",
    ink_3 "ink-3",
    window "window-bg",
    layer "layer",
    layer_strong "layer-strong",
    hover "hover",
    hover_strong "hover-strong",
    press "press",
    stroke "stroke",
    stroke_strong "stroke-strong",
    control "control",
    control_hover "control-hover",
    checked "control-checked",
    flyout "flyout",
    cpu "cpu",
    memory "mem",
    disk "io",
    network "net",
    gpu "gpu",
    battery "bat",
    temperature "temp",
    apps "group-apps",
    background "group-background",
    system "group-windows",
    danger "danger",
    thumb "scroll-thumb",
    thumb_hover "scroll-thumb-hover",
}

static DARK: LazyLock<Palette> = LazyLock::new(|| Palette::read("dark"));
static LIGHT: LazyLock<Palette> = LazyLock::new(|| Palette::read("light"));

pub fn palette(ui: &Ui) -> &'static Palette {
    if ui.visuals().dark_mode {
        &DARK
    } else {
        &LIGHT
    }
}

/// `#rrggbb`, `rgb(r g b / a)` or `r g b`: the forms theme.json uses.
fn parse_color(text: &str) -> Option<Color32> {
    if text.starts_with('#') {
        return Color32::from_hex(text).ok();
    }
    let inner = text.trim_start_matches("rgb(").trim_end_matches(')');
    let (rgb, alpha) = inner.split_once('/').unwrap_or((inner, "1"));
    let rgb: Vec<u8> = rgb
        .split_whitespace()
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    let [r, g, b] = rgb[..] else { return None };
    let alpha: f32 = alpha.trim().parse().ok()?;
    Some(Color32::from_rgba_unmultiplied(
        r,
        g,
        b,
        (alpha * 255.).round() as u8,
    ))
}

#[derive(Clone, Copy)]
pub enum Heat {
    Percent,
    Memory,
    Rate,
}

/// How strongly a cell is colored for its value: Argus's own rule.
pub fn heat(kind: Heat, value: f64) -> f32 {
    let heat = &DESIGN["heat"];
    let rule = &heat[match kind {
        Heat::Percent => "percent",
        Heat::Memory => "memory",
        Heat::Rate => "rate",
    }];
    let number = |value: &Value| value.as_f64().unwrap_or(1.);
    let minimum = number(&rule["minimum"]);
    if value < minimum || !value.is_finite() {
        return 0.;
    }
    let level = match kind {
        Heat::Rate => (value / minimum + 1.).log10() / number(&rule["logScale"]),
        _ => value / number(&rule["full"]),
    };
    (level.min(1.) * number(&heat["opacity"])) as f32
}

fn semibold_family() -> FontFamily {
    FontFamily::Name("semibold".into())
}

fn light_family() -> FontFamily {
    FontFamily::Name("light".into())
}

pub fn body() -> FontId {
    FontId::proportional(13.)
}

pub fn small() -> FontId {
    FontId::proportional(12.)
}

pub fn mono() -> FontId {
    FontId::monospace(12.)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, semibold_family())
}

pub fn light(size: f32) -> FontId {
    FontId::new(size, light_family())
}

/// Selawik has the shapes and widths of Segoe UI, the font of Argus, and a
/// license that lets it be shipped. egui's own fonts stand in for what it lacks.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let spare = fonts.families[&FontFamily::Proportional].clone();
    let mut add = |family: FontFamily, name: &str, file: &'static [u8]| {
        let data = Arc::new(FontData::from_static(file));
        fonts.font_data.insert(name.to_owned(), data);
        let mut list = vec![name.to_owned()];
        list.extend(spare.iter().cloned());
        fonts.families.insert(family, list);
    };
    add(
        FontFamily::Proportional,
        "selawik",
        include_bytes!("../assets/fonts/Selawik-Regular.ttf"),
    );
    add(
        semibold_family(),
        "selawik-semibold",
        include_bytes!("../assets/fonts/Selawik-Semibold.ttf"),
    );
    add(
        light_family(),
        "selawik-light",
        include_bytes!("../assets/fonts/Selawik-Light.ttf"),
    );
    add(
        FontFamily::Monospace,
        "cascadia",
        include_bytes!("../assets/fonts/CascadiaMono.ttf"),
    );
    fonts
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    for (theme, p) in [(egui::Theme::Dark, &*DARK), (egui::Theme::Light, &*LIGHT)] {
        ctx.style_mut_of(theme, |style| apply(style, p));
    }
}

fn apply(style: &mut egui::Style, p: &Palette) {
    style.text_styles = [
        (TextStyle::Small, small()),
        (TextStyle::Body, body()),
        (TextStyle::Button, body()),
        (TextStyle::Heading, semibold(16.)),
        (TextStyle::Monospace, mono()),
    ]
    .into();
    style.interaction.selectable_labels = false;
    let spacing = &mut style.spacing;
    spacing.item_spacing = vec2(8., 6.);
    spacing.button_padding = vec2(12., 6.);
    spacing.interact_size.y = 30.;
    spacing.combo_width = 80.;
    spacing.scroll = egui::style::ScrollStyle::solid();
    spacing.scroll.bar_width = 5.;
    spacing.scroll.bar_inner_margin = 4.;
    spacing.scroll.bar_outer_margin = 3.;

    // A flyout lies over text: nothing of it may show through.
    let flyout = p.window.blend(p.flyout.to_opaque());
    let visuals = &mut style.visuals;
    visuals.panel_fill = p.window;
    visuals.window_fill = flyout;
    visuals.window_stroke = Stroke::new(1., p.stroke_strong);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.extreme_bg_color = p.window.blend(p.control);
    visuals.faint_bg_color = p.hover;
    visuals.weak_text_color = Some(p.ink_2);
    visuals.handle_shape = egui::style::HandleShape::Circle;
    visuals.hyperlink_color = p.accent;
    visuals.error_fg_color = p.danger;
    visuals.selection.bg_fill = p.accent.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1., p.ink);
    let widgets = &mut visuals.widgets;
    for (state, fill, edge) in [
        (&mut widgets.noninteractive, p.layer, p.stroke),
        (&mut widgets.inactive, p.control, p.stroke),
        (&mut widgets.hovered, p.control_hover, p.stroke_strong),
        (&mut widgets.active, p.press, p.accent),
        (&mut widgets.open, p.control_hover, p.stroke_strong),
    ] {
        state.weak_bg_fill = fill;
        state.bg_fill = fill;
        state.bg_stroke = Stroke::new(1., edge);
        state.fg_stroke = Stroke::new(1., p.ink);
        state.corner_radius = CornerRadius::same(4);
        state.expansion = 0.;
    }
    // The keyboard's place is seen on every control.
    widgets.active.bg_stroke.width = 2.;
    // egui colors the scroll bar's handle with these.
    widgets.inactive.bg_fill = p.thumb;
    widgets.hovered.bg_fill = p.thumb_hover;
    widgets.active.bg_fill = p.thumb_hover;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_palettes_are_read_and_heat_follows_argus() {
        assert_eq!(DARK.accent, Color32::from_rgb(0x4c, 0xc2, 0xff));
        assert_eq!(LIGHT.stroke.a(), 19);
        assert_eq!(parse_color("rgb(1 2 / 1)"), None);
        assert_eq!(heat(Heat::Percent, 0.5), 0.);
        assert_eq!(heat(Heat::Percent, 90.), 0.34);
        assert_eq!(heat(Heat::Rate, 1024.), 0.);
        assert!(heat(Heat::Memory, 1e9) > 0.1);
    }
}
