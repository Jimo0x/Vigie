//! The parts Argus's pages are made of, drawn with egui.

use crate::theme::{self, Palette, palette};
use eframe::egui::{
    self, Align2, Color32, ComboBox, CornerRadius, FontId, Frame, Id, Image, ImageSource, Mesh,
    Pos2, Rect, Response, Role, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    epaint::PathStroke,
    pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use std::collections::VecDeque;

/// Samples a graph shows.
pub const HISTORY: usize = 60;

macro_rules! icons {
    ($($name:ident $file:literal),* $(,)?) => {
        /// The Lucide icons Argus uses too, drawn in white and colored when shown.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon { $($name),* }

        impl Icon {
            fn source(self) -> ImageSource<'static> {
                match self {
                    $(Self::$name => egui::include_image!(concat!("../assets/icons/", $file, ".svg")),)*
                }
            }
        }
    };
}

icons! {
    AppWindow "app-window",
    Battery "battery",
    Bell "bell",
    ChevronDown "chevron-down",
    ChevronRight "chevron-right",
    ChevronUp "chevron-up",
    Contrast "contrast",
    Copy "copy",
    Cpu "cpu",
    Download "download",
    Globe "globe",
    Gpu "gpu",
    HardDrive "hard-drive",
    History "history",
    Info "info",
    Languages "languages",
    LayoutGrid "layout-grid",
    Lightbulb "lightbulb",
    List "list",
    ListTree "list-tree",
    MemoryStick "memory-stick",
    Minus "minus",
    Monitor "monitor",
    Network "network",
    PanelRight "panel-right",
    Pause "pause",
    Play "play",
    RotateCw "rotate-cw",
    Search "search",
    Shield "shield",
    Square "square",
    Thermometer "thermometer",
    Timer "timer",
    Trash "trash-2",
    X "x",
}

impl Icon {
    pub fn paint(self, ui: &Ui, center: Pos2, size: f32, color: Color32) {
        Image::new(self.source())
            .tint(color)
            .paint_at(ui, Rect::from_center_size(center, Vec2::splat(size)));
    }
}

pub fn logo(ui: &Ui, center: Pos2, size: f32) {
    Image::new(egui::include_image!("../packaging/vigie.svg"))
        .paint_at(ui, Rect::from_center_size(center, Vec2::splat(size)));
}

/// One line of text in `rect`, cut with an ellipsis where it does not fit.
pub fn text(ui: &Ui, rect: Rect, align: Align2, text: &str, font: FontId, color: Color32) -> Rect {
    if rect.width() <= 0. {
        return Rect::from_min_size(rect.min, Vec2::ZERO);
    }
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(rect.width());
    let galley = ui.painter().layout_job(job);
    let place = align.align_size_within_rect(galley.size(), rect);
    ui.painter().galley(place.min, galley, color);
    place
}

/// Texts one after the other on a line that starts at `at`; returns its end.
pub fn run(ui: &Ui, at: Pos2, parts: &[(&str, FontId, Color32)], right: f32) -> f32 {
    let mut x = at.x;
    for (part, font, color) in parts {
        let rect = Rect::from_min_max(pos2(x, at.y - 60.), pos2(right.max(x), at.y));
        x = text(ui, rect, Align2::LEFT_BOTTOM, part, font.clone(), *color).right();
    }
    x
}

pub fn focus_ring(ui: &Ui, rect: Rect) {
    let stroke = Stroke::new(2., palette(ui).accent);
    ui.painter()
        .rect_stroke(rect, 4., stroke, StrokeKind::Inside);
}

/// The surface pages lie on.
pub fn card(p: &Palette) -> Frame {
    Frame::new()
        .fill(p.layer)
        .stroke(Stroke::new(1., p.stroke))
        .corner_radius(8)
}

/// A small label in a rounded outline; returns its end.
pub fn badge(ui: &Ui, left: Pos2, label: &str, color: Color32, filled: bool) -> f32 {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::small(), color);
    let size = galley.size() + vec2(14., 2.);
    let rect = Rect::from_min_size(left - vec2(0., size.y / 2.), size);
    if filled {
        ui.painter()
            .rect_filled(rect, size.y / 2., color.gamma_multiply(0.22));
    } else {
        let stroke = Stroke::new(1., color.gamma_multiply(0.8));
        ui.painter()
            .rect_stroke(rect, size.y / 2., stroke, StrokeKind::Inside);
    }
    let at = rect.center() - galley.size() / 2.;
    ui.painter().galley(at, galley, color);
    rect.right()
}

/// A square button that shows an icon and says its name when pointed at.
pub fn icon_button(ui: &mut Ui, icon: Icon, name: &str, on: bool) -> Response {
    let p = palette(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(32.), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    let fill = if response.is_pointer_button_down_on() {
        p.press
    } else if response.hovered() {
        p.hover_strong
    } else {
        p.control
    };
    ui.painter().rect(
        rect,
        4.,
        fill,
        Stroke::new(1., p.stroke),
        StrokeKind::Inside,
    );
    let color = match (enabled, on) {
        (false, _) => p.ink_3,
        (true, true) => p.accent,
        (true, false) => p.ink,
    };
    icon.paint(ui, rect.center(), 16., color);
    if response.has_focus() {
        focus_ring(ui, rect);
    }
    response.on_hover_text(name)
}

/// One of the window's own buttons, at the top right.
pub fn caption_button(ui: &mut Ui, icon: Icon, name: &str, close: bool) -> Response {
    let p = palette(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(44., 32.), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let mut color = p.ink;
    if response.hovered() {
        let fill = if close {
            color = Color32::WHITE;
            Color32::from_rgb(0xc4, 0x2b, 0x1c)
        } else {
            p.hover_strong
        };
        ui.painter().rect_filled(rect, 0., fill);
    }
    icon.paint(ui, rect.center(), 14., color);
    if response.has_focus() {
        focus_ring(ui, rect);
    }
    response
}

/// A drop-down list with Argus's chevron.
pub fn combo(id: &str) -> ComboBox<'_> {
    ComboBox::from_id_salt(id).icon(|ui, rect, _, _| {
        Icon::ChevronDown.paint(ui, rect.center(), 13., palette(ui).ink_2);
    })
}

/// Choices side by side, one of them taken.
pub fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    value: &mut T,
    choices: &[(T, Option<Icon>, &str)],
) -> bool {
    let p = palette(ui);
    let mut changed = false;
    Frame::new()
        .fill(p.control)
        .stroke(Stroke::new(1., p.stroke))
        .corner_radius(5)
        .inner_margin(1)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            ui.horizontal(|ui| {
                // Laid from the right, the last choice comes first.
                let backwards = ui.layout().prefer_right_to_left();
                for index in 0..choices.len() {
                    let index = if backwards {
                        choices.len() - 1 - index
                    } else {
                        index
                    };
                    let (choice, icon, name) = &choices[index];
                    let on = *value == *choice;
                    let color = if on { p.ink } else { p.ink_2 };
                    let galley = icon.is_none().then(|| {
                        ui.painter()
                            .layout_no_wrap((*name).to_owned(), theme::body(), color)
                    });
                    let width = galley.as_ref().map_or(32., |galley| galley.size().x + 20.);
                    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.), Sense::click());
                    response
                        .widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, *name));
                    if on {
                        ui.painter().rect(
                            rect,
                            4.,
                            p.checked,
                            Stroke::new(1., p.stroke),
                            StrokeKind::Inside,
                        );
                    } else if response.hovered() {
                        ui.painter().rect_filled(rect, 4., p.hover);
                    }
                    if let Some(galley) = galley {
                        let at = rect.center() - galley.size() / 2.;
                        ui.painter().galley(at, galley, color);
                    }
                    if let Some(icon) = icon {
                        icon.paint(ui, rect.center(), 16., color);
                    }
                    if response.has_focus() {
                        focus_ring(ui, rect);
                    }
                    if response.clicked() && !on {
                        *value = *choice;
                        changed = true;
                    }
                    if icon.is_some() {
                        response.on_hover_text(*name);
                    }
                }
            });
        });
    changed
}

/// A switch centered on `center`; true when it was pressed.
pub fn toggle_at(ui: &Ui, center: Pos2, id: Id, on: bool, name: &str) -> bool {
    let p = palette(ui);
    let rect = Rect::from_center_size(center, vec2(28., 16.));
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), on, name));
    let (fill, knob, x) = if on {
        (p.accent, p.on_accent, rect.right() - 8.)
    } else {
        (p.ink_3, p.window, rect.left() + 8.)
    };
    let strength = if ui.is_enabled() { 1. } else { 0.5 };
    ui.painter()
        .rect_filled(rect, 8., fill.gamma_multiply(strength));
    ui.painter()
        .circle_filled(pos2(x, rect.center().y), 5.5, knob);
    if response.has_focus() {
        focus_ring(ui, rect.expand(2.));
    }
    response.clicked()
}

pub fn toggle(ui: &mut Ui, on: &mut bool, name: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(30., 20.), Sense::hover());
    let id = ui.scope_id().with(("toggle", name));
    if toggle_at(ui, rect.center(), id, *on, name) {
        *on = !*on;
    }
}

/// An entry of a rail at the left of a page, its place marked by a bar.
pub fn rail_item(ui: &mut Ui, height: f32, on: bool, name: &str) -> (Rect, Response) {
    let p = palette(ui);
    let size = vec2(ui.available_width(), height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, name));
    if on {
        ui.painter().rect(
            rect,
            6.,
            p.layer_strong,
            Stroke::new(1., p.stroke),
            StrokeKind::Inside,
        );
        let bar = Rect::from_center_size(rect.left_center() + vec2(1.5, 0.), vec2(3., 16.));
        ui.painter().rect_filled(bar, 1.5, p.accent);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 6., p.hover);
    }
    if response.has_focus() {
        focus_ring(ui, rect);
    }
    (rect, response)
}

// ---- Graphs -----------------------------------------------------------------

/// A line of a graph: its samples, the newest last.
pub struct Line<'a> {
    pub values: &'a VecDeque<f32>,
    pub dashed: bool,
}

/// The samples as a smooth curve that never leaves the range of its samples.
fn curve(values: &VecDeque<f32>, top: f32, rect: Rect) -> Vec<Pos2> {
    const STEPS: usize = 6;
    let count = values.len();
    if count < 2 {
        return Vec::new();
    }
    let step = rect.width() / (HISTORY - 1) as f32;
    let x = |i: usize| rect.right() - (count - 1 - i) as f32 * step;
    let y =
        |value: f32| rect.bottom() - (value / top.max(f32::EPSILON)).clamp(0., 1.) * rect.height();
    let mut points = Vec::with_capacity((count - 1) * STEPS + 1);
    for i in 0..count - 1 {
        let (a, b) = (y(values[i]), y(values[i + 1]));
        let before = if i > 0 { y(values[i - 1]) } else { a };
        let after = if i + 2 < count { y(values[i + 2]) } else { b };
        let (from, to) = ((b - before) / 2., (after - a) / 2.);
        for s in 0..STEPS {
            let t = s as f32 / STEPS as f32;
            let (t2, t3) = (t * t, t * t * t);
            let at = (2. * t3 - 3. * t2 + 1.) * a
                + (t3 - 2. * t2 + t) * from
                + (3. * t2 - 2. * t3) * b
                + (t3 - t2) * to;
            points.push(pos2(x(i) + t * step, at.clamp(a.min(b), a.max(b))));
        }
    }
    points.push(pos2(x(count - 1), y(values[count - 1])));
    points
}

/// Curves with a soft fill under the first; `fade` lets the oldest part go.
pub fn plot(ui: &Ui, rect: Rect, lines: &[Line], top: f32, color: Color32, fade: bool) {
    let painter = ui
        .painter()
        .with_clip_rect(rect.expand(1.).intersect(ui.clip_rect()));
    // How much of the color is left at `x`.
    let strength = move |x: f32| {
        if fade {
            ((x - rect.left()) / (rect.width() * 0.45)).clamp(0., 1.)
        } else {
            1.
        }
    };
    for (index, line) in lines.iter().enumerate() {
        let points = curve(line.values, top, rect);
        if points.is_empty() {
            continue;
        }
        if index == 0 {
            let mut mesh = Mesh::default();
            for point in &points {
                let level = (rect.bottom() - point.y) / rect.height().max(1.);
                let alpha = (0.06 + 0.2 * level) * strength(point.x);
                mesh.colored_vertex(*point, color.gamma_multiply(alpha));
                mesh.colored_vertex(pos2(point.x, rect.bottom()), Color32::TRANSPARENT);
            }
            for i in 0..points.len() as u32 - 1 {
                mesh.add_triangle(2 * i, 2 * i + 1, 2 * i + 2);
                mesh.add_triangle(2 * i + 1, 2 * i + 2, 2 * i + 3);
            }
            painter.add(Shape::mesh(mesh));
        }
        if line.dashed {
            painter.extend(Shape::dashed_line(&points, Stroke::new(1.5, color), 4., 3.));
        } else if fade {
            let stroke = PathStroke::new_uv(1.5, move |_, at| color.gamma_multiply(strength(at.x)));
            painter.add(Shape::line(points, stroke));
        } else {
            painter.add(Shape::line(points, Stroke::new(1.5, color)));
        }
    }
}

/// The frame of a graph: `rows` by `columns` lines in the graph's own color.
pub fn plot_frame(ui: &Ui, rect: Rect, color: Color32, rows: usize, columns: usize) {
    let grid = Stroke::new(1., color.gamma_multiply(0.18));
    for row in 1..rows {
        let y = rect.top() + rect.height() * row as f32 / rows as f32;
        ui.painter().hline(rect.x_range(), y, grid);
    }
    for column in 1..columns {
        let x = rect.left() + rect.width() * column as f32 / columns as f32;
        ui.painter().vline(x, rect.y_range(), grid);
    }
    let edge = Stroke::new(1., color.gamma_multiply(0.6));
    ui.painter()
        .rect_stroke(rect, CornerRadius::same(3), edge, StrokeKind::Inside);
}

/// The top of a graph of rates: the first of 100, 200, 500 KiB, 1, 2, 5 MiB… that holds `value`.
pub fn ceiling(value: f32) -> f32 {
    let units = (1..5).map(|power| 1024_f32.powi(power));
    units
        .flat_map(|unit| [1., 2., 5., 10., 20., 50., 100., 200., 500.].map(|n| n * unit))
        .find(|top| *top >= value.max(100. * 1024.))
        .unwrap_or(value)
}

/// A key and its value on one line of a details list.
pub fn fact(ui: &mut Ui, name: &str, value: &str) {
    let p = palette(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 24.), Sense::hover());
    let split = (rect.width() * 0.42).min(150.);
    let (left, right) = rect.split_left_right_at_x(rect.left() + split);
    text(ui, left, Align2::LEFT_CENTER, name, theme::body(), p.ink_2);
    let shown = text(ui, right, Align2::LEFT_CENTER, value, theme::body(), p.ink);
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{name} {value}")));
    if shown.width() > right.width() - 12. {
        response.on_hover_text(value);
    }
}

/// A figure under its name, the unit smaller, as on the performance page.
pub fn metric(ui: &Ui, rect: Rect, name: &str, value: &str, unit: &str) {
    let p = palette(ui);
    text(ui, rect, Align2::LEFT_TOP, name, theme::body(), p.ink_2);
    let at = pos2(rect.left(), rect.top() + 48.);
    let parts = [
        (value, FontId::proportional(20.), p.ink),
        (" ", theme::body(), p.ink_2),
        (unit, theme::body(), p.ink_2),
    ];
    run(ui, at, &parts, rect.right());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_stays_between_its_samples() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(100., 100.));
        let values = VecDeque::from([0., 100., 0., 0., 50.]);
        let points = curve(&values, 100., rect);
        assert!(points.iter().all(|p| rect.expand(0.01).contains(*p)));
        assert_eq!(points.last().unwrap().y, 50.);
        assert!(curve(&VecDeque::from([1.]), 1., rect).is_empty());
    }

    #[test]
    fn a_rate_scale_holds_its_value() {
        for value in [0., 5e2, 3e4, 9e5, 4e6, 7.2e7, 3e9] {
            let top = ceiling(value);
            assert!(top >= value, "{value} {top}");
        }
    }
}
