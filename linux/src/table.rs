//! A list with sortable columns that lays out only the rows in view.

use eframe::egui::{
    self, Align2, FontId, Rect, Role, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextStyle, Ui,
    WidgetInfo, pos2, vec2,
};

pub struct Column {
    pub title: &'static str,
    /// Points; 0 for the one that takes what is left.
    pub width: f32,
    pub right: bool,
}

pub const fn column(title: &'static str, width: f32, right: bool) -> Column {
    Column {
        title,
        width,
        right,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub column: usize,
    pub descending: bool,
}

const PAD: f32 = 8.;

/// Text cut to its cell: figures at the right, everything else at the left.
fn cell(ui: &Ui, rect: Rect, text: &str, right: bool, font: &FontId, color: egui::Color32) -> Rect {
    let inner = rect.shrink2(vec2(PAD, 0.));
    let (at, align) = if right {
        (inner.right_center(), Align2::RIGHT_CENTER)
    } else {
        (inner.left_center(), Align2::LEFT_CENTER)
    };
    ui.painter()
        .with_clip_rect(inner.intersect(ui.clip_rect()))
        .text(at, align, text, font.clone(), color)
}

fn focus_ring(ui: &Ui, rect: Rect) {
    let stroke = ui.visuals().widgets.active.bg_stroke;
    ui.painter()
        .rect_stroke(rect, 4., stroke, StrokeKind::Inside);
}

/// Draws the list and returns the row clicked. `text` gives a cell's text.
pub fn show(
    ui: &mut Ui,
    id: &str,
    columns: &[Column],
    sort: &mut Sort,
    rows: usize,
    selected: impl Fn(usize) -> bool,
    text: impl Fn(usize, usize) -> String,
) -> Option<usize> {
    let font = TextStyle::Body.resolve(ui.style());
    let height = (font.size * 1.9).round();
    let fixed: f32 = columns.iter().map(|column| column.width).sum();
    let bar = ui.spacing().scroll.bar_width + ui.spacing().scroll.bar_inner_margin;
    let width = (ui.available_width() - bar).max(fixed + 160.);
    let rest = width - fixed;
    let mut clicked = None;
    ScrollArea::horizontal().id_salt((id, "x")).show(ui, |ui| {
        ui.set_width(width + bar);
        ui.spacing_mut().item_spacing.y = 0.;
        let cells = |row: Rect| {
            let mut x = row.left();
            columns.iter().map(move |column| {
                let wide = if column.width == 0. {
                    rest
                } else {
                    column.width
                };
                let rect = Rect::from_min_size(pos2(x, row.top()), vec2(wide, row.height()));
                x += wide;
                rect
            })
        };
        let (header, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        for (index, rect) in cells(header).enumerate() {
            let column = &columns[index];
            let response = ui
                .interact(
                    rect,
                    ui.scope_id().with((id, "head", index)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, column.title));
            if response.clicked() {
                // Figures begin with the largest, names with the first.
                sort.descending = if sort.column == index {
                    !sort.descending
                } else {
                    column.right
                };
                sort.column = index;
            }
            let current = sort.column == index;
            let visuals = ui.visuals();
            let color = if current || response.hovered() || response.has_focus() {
                visuals.strong_text_color()
            } else {
                visuals.weak_text_color()
            };
            let text = cell(ui, rect, column.title, column.right, &font, color);
            if response.has_focus() {
                focus_ring(ui, rect);
            }
            if current {
                // Drawn: the bundled fonts have no such arrow.
                let x = if column.right {
                    text.left() - 8.
                } else {
                    text.right() + 8.
                };
                let y = if sort.descending { 3. } else { -3. };
                let at = |dx, dy| pos2(x + dx, text.center().y + dy);
                let points = vec![at(-4., -y), at(4., -y), at(0., y)];
                ui.painter()
                    .add(Shape::convex_polygon(points, color, Stroke::NONE));
            }
        }
        ui.separator();
        ScrollArea::vertical()
            .id_salt((id, "y"))
            .auto_shrink(false)
            .show_rows(ui, height, rows, |ui, range| {
                for row in range {
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(width, height), Sense::click());
                    let chosen = selected(row);
                    response.widget_info(|| {
                        let all: Vec<_> = (0..columns.len()).map(|c| text(row, c)).collect();
                        WidgetInfo::selected(Role::ListItem, true, chosen, all.join(", "))
                    });
                    let visuals = ui.visuals();
                    let color = if chosen {
                        ui.painter()
                            .rect_filled(rect, 4., visuals.selection.bg_fill);
                        visuals.selection.stroke.color
                    } else {
                        if response.hovered() || response.has_focus() {
                            ui.painter().rect_filled(rect, 4., visuals.faint_bg_color);
                        }
                        visuals.text_color()
                    };
                    for (index, rect) in cells(rect).enumerate() {
                        cell(
                            ui,
                            rect,
                            &text(row, index),
                            columns[index].right,
                            &font,
                            color,
                        );
                    }
                    if response.has_focus() {
                        focus_ring(ui, rect);
                    }
                    if response.clicked() {
                        clicked = Some(row);
                    }
                }
            });
    });
    clicked
}
