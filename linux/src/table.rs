//! A list with sortable columns that lays out only the rows in view.

use crate::theme::{self, palette};
use crate::widgets::{Icon, focus_ring, text};
use eframe::egui::{
    self, Align2, Color32, FontId, Rect, Role, ScrollArea, Sense, Ui, WidgetInfo, pos2, vec2,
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

const ROW: f32 = 30.;
const PAD: f32 = 12.;

/// The part of a cell its text takes.
pub fn inner(cell: Rect) -> Rect {
    cell.shrink2(vec2(PAD, 0.))
}

/// A cell's text: figures at the right, everything else at the left.
pub fn put(ui: &Ui, cell: Rect, value: &str, right: bool, font: FontId, color: Color32) {
    let align = if right {
        Align2::RIGHT_CENTER
    } else {
        Align2::LEFT_CENTER
    };
    text(ui, inner(cell), align, value, font, color);
}

/// Draws the list and returns the row clicked. `totals`, when given, stand
/// over the titles; `label` says a row aloud; `paint` draws its cells.
#[expect(clippy::too_many_arguments, reason = "one caller names each of them")]
pub fn show(
    ui: &mut Ui,
    id: &str,
    columns: &[Column],
    totals: &[String],
    sort: &mut Sort,
    rows: usize,
    selected: impl Fn(usize) -> bool,
    label: impl Fn(usize) -> String,
    mut paint: impl FnMut(&mut Ui, usize, &[Rect]),
) -> Option<usize> {
    let p = palette(ui);
    let fixed: f32 = columns.iter().map(|column| column.width).sum();
    let bar = ui.spacing().scroll.allocated_width();
    let width = (ui.available_width() - bar).max(fixed + 200.);
    let rest = width - fixed;
    let cells = |row: Rect| -> Vec<Rect> {
        let mut x = row.left();
        columns
            .iter()
            .map(|column| {
                let wide = if column.width == 0. {
                    rest
                } else {
                    column.width
                };
                let rect = Rect::from_min_size(pos2(x, row.top()), vec2(wide, row.height()));
                x += wide;
                rect
            })
            .collect()
    };
    let mut clicked = None;
    ScrollArea::horizontal().id_salt((id, "x")).show(ui, |ui| {
        ui.set_width(width + bar);
        ui.spacing_mut().item_spacing.y = 0.;
        let high = if totals.is_empty() { 40. } else { 52. };
        let (header, _) = ui.allocate_exact_size(vec2(width, high), Sense::hover());
        for (index, rect) in cells(header).into_iter().enumerate() {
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
            let color = if current || response.hovered() || response.has_focus() {
                p.ink
            } else {
                p.ink_2
            };
            let mut place = inner(rect);
            if let Some(total) = totals.get(index) {
                let (above, below) = place.split_top_bottom_at_y(place.top() + 27.);
                let align = if column.right {
                    Align2::RIGHT_BOTTOM
                } else {
                    Align2::LEFT_BOTTOM
                };
                text(ui, above, align, total, FontId::proportional(14.5), p.ink);
                place = below;
            }
            // Room for the arrow beside the title.
            if current && column.right {
                place.min.x += 14.;
            } else if current {
                place.max.x -= 14.;
            }
            let align = if column.right {
                Align2::RIGHT_CENTER
            } else {
                Align2::LEFT_CENTER
            };
            let shown = text(ui, place, align, column.title, theme::small(), color);
            if response.has_focus() {
                focus_ring(ui, rect);
            }
            if current {
                let x = if column.right {
                    shown.left() - 8.
                } else {
                    shown.right() + 8.
                };
                let arrow = if sort.descending {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronUp
                };
                arrow.paint(ui, pos2(x, shown.center().y), 11., color);
            }
        }
        ui.painter().hline(
            header.x_range(),
            header.bottom(),
            egui::Stroke::new(1., p.stroke),
        );
        ScrollArea::vertical()
            .id_salt((id, "y"))
            .auto_shrink(false)
            .show_rows(ui, ROW, rows, |ui, range| {
                for row in range {
                    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
                    let chosen = selected(row);
                    response.widget_info(|| {
                        WidgetInfo::selected(Role::ListItem, true, chosen, label(row))
                    });
                    if chosen {
                        ui.painter()
                            .rect_filled(rect, 0., p.accent.gamma_multiply(0.14));
                    } else if response.hovered() || response.has_focus() {
                        ui.painter().rect_filled(rect, 0., p.hover);
                    }
                    paint(ui, row, &cells(rect));
                    if chosen {
                        let mark = Rect::from_center_size(
                            rect.left_center() + vec2(1.5, 0.),
                            vec2(3., 16.),
                        );
                        ui.painter().rect_filled(mark, 1.5, p.accent);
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
