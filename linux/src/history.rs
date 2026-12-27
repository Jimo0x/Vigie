//! The History page: what was recorded, as lanes over a common time axis, and
//! the programs at the moment pointed at.

use crate::app::{Vigie, by_text, directed, percent};
use crate::i18n::Lang;
use crate::processes::app_icon;
use crate::record::{self, Frame, Program, Reading, STEP};
use crate::sampler::Job;
use crate::table::{self, column};
use crate::theme::{self, Heat, Palette, palette};
use crate::widgets::{self, Icon, card, combo, focus_ring, text};
use chrono::{Local, Offset, TimeZone};
use eframe::egui::{
    self, Align2, Color32, Mesh, Pos2, Rect, Role, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder,
    Vec2, WidgetInfo, pos2, vec2,
};
use std::time::{Duration, Instant};

const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;
/// The ranges offered, in seconds.
const RANGES: [u64; 6] = [300, HOUR, 3 * HOUR, DAY, 3 * DAY, 7 * DAY];
/// The closest look, in seconds.
const CLOSEST: f64 = 60.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lane {
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
    Temperature,
    Battery,
}

const LANES: [Lane; 7] = [
    Lane::Cpu,
    Lane::Memory,
    Lane::Disk,
    Lane::Network,
    Lane::Gpu,
    Lane::Temperature,
    Lane::Battery,
];

impl Lane {
    fn name(self, lang: Lang) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Memory => lang.t("Mémoire", "Memory"),
            Self::Disk => lang.t("Disque", "Disk"),
            Self::Network => lang.t("Réseau", "Network"),
            Self::Gpu => "GPU",
            Self::Temperature => lang.t("Température", "Temperature"),
            Self::Battery => lang.t("Batterie", "Battery"),
        }
    }

    fn color(self, p: &Palette) -> Color32 {
        match self {
            Self::Cpu => p.cpu,
            Self::Memory => p.memory,
            Self::Disk => p.disk,
            Self::Network => p.network,
            Self::Gpu => p.gpu,
            Self::Temperature => p.temperature,
            Self::Battery => p.battery,
        }
    }

    /// The solid curve and the dashed one, each with its name.
    fn readings(self, lang: Lang) -> (Reading, Option<(&'static str, Reading, &'static str)>) {
        match self {
            Self::Cpu => (Reading::Cpu, None),
            Self::Memory => (Reading::Memory, None),
            Self::Disk => (
                Reading::DiskRead,
                Some((
                    lang.t("Lecture", "Read"),
                    Reading::DiskWritten,
                    lang.t("Écriture", "Write"),
                )),
            ),
            Self::Network => (
                Reading::Received,
                Some((
                    lang.t("Réception", "Receive"),
                    Reading::Sent,
                    lang.t("Envoi", "Send"),
                )),
            ),
            Self::Gpu => (Reading::Gpu, None),
            Self::Temperature => (
                Reading::CpuTemperature,
                Some(("CPU", Reading::GpuTemperature, "GPU")),
            ),
            Self::Battery => (Reading::Battery, None),
        }
    }

    fn is_rate(self) -> bool {
        matches!(self, Self::Disk | Self::Network)
    }

    fn format(self, value: f64, lang: Lang) -> String {
        match self {
            Self::Disk | Self::Network => format!("{}/s", lang.bytes(value as u64)),
            Self::Temperature => format!("{} °C", lang.number(value, 0)),
            _ => lang.percent(value as f32, 0),
        }
    }

    /// The figure of the whole lane: both directions of a rate together.
    fn value(self, frame: &Frame, lang: Lang) -> Option<f64> {
        let (first, second) = self.readings(lang);
        let first = frame.get(first);
        match second {
            Some((_, second, _)) if self.is_rate() => {
                Some(first? + frame.get(second).unwrap_or(0.))
            }
            Some((_, second, _)) => first.or_else(|| frame.get(second)),
            None => first,
        }
    }

    /// The part of a program, in the unit of the lane.
    fn part(self, program: &Program, memory: u64) -> Option<f64> {
        Some(match self {
            Self::Cpu => program.cpu.into(),
            Self::Memory => percent(program.memory as u64, memory).into(),
            Self::Disk => program.disk,
            Self::Network => program.network,
            Self::Gpu => program.gpu.into(),
            Self::Temperature | Self::Battery => return None,
        })
    }
}

/// What was recorded between two moments.
#[derive(Default)]
struct Loaded {
    from: u64,
    to: u64,
    frames: Vec<Frame>,
}

impl Loaded {
    /// Seconds a frame stands for here.
    fn width(&self) -> u64 {
        record::width(self.to.saturating_sub(self.from))
    }

    /// When a frame ends: at the next one, unless nothing was recorded between.
    fn end(&self, index: usize) -> u64 {
        let begun = self.frames[index].time;
        let width = self.width();
        // Readings may come five seconds apart, hence a frame every ten.
        let near = |next: &&Frame| next.time - begun <= width.max(3 * STEP);
        let next = self.frames.get(index + 1).filter(near);
        next.map_or((begun + width).min(self.to.max(begun)), |next| next.time)
    }

    fn at(&self, time: f64) -> Option<usize> {
        let after = self
            .frames
            .partition_point(|frame| frame.time as f64 <= time);
        let index = after.checked_sub(1)?;
        (time <= self.end(index) as f64).then_some(index)
    }

    /// The stretches with nothing recorded, within the moments loaded.
    fn gaps(&self) -> Vec<(u64, u64)> {
        let mut gaps = Vec::new();
        let mut last = self.from;
        for index in 0..self.frames.len() {
            let begun = self.frames[index].time;
            if begun > last + 2 * STEP.max(self.width()) || (index > 0 && begun > last) {
                gaps.push((last, begun));
            }
            last = self.end(index);
        }
        if self.to > last + 3 * STEP.max(self.width()) {
            gaps.push((last, self.to));
        }
        gaps
    }
}

#[derive(Clone, Copy)]
enum Grab {
    /// Moves the box, held this far from its start.
    Move(f64),
    /// Draws a new one, from here.
    Select(f64),
}

pub struct Past {
    range: u64,
    lanes: Vec<Lane>,
    /// The moments asked for, and when.
    asked: Option<((u64, u64), Instant)>,
    detail_asked: Option<(u64, u64)>,
    full: Loaded,
    /// The part zoomed in on, read again with more points.
    detail: Loaded,
    /// The part shown; None for the whole range, which follows the clock.
    view: Option<(f64, f64)>,
    moved: Instant,
    pinned: Option<f64>,
    hovered: Option<f64>,
    program: Option<String>,
    grab: Option<Grab>,
    size: Option<(u64, Instant)>,
}

impl Default for Past {
    fn default() -> Self {
        Self {
            range: RANGES[0],
            lanes: vec![Lane::Cpu, Lane::Memory],
            asked: None,
            detail_asked: None,
            full: Loaded::default(),
            detail: Loaded::default(),
            view: None,
            moved: Instant::now(),
            pinned: None,
            hovered: None,
            program: None,
            grab: None,
            size: None,
        }
    }
}

impl Past {
    pub fn take(&mut self, from: u64, to: u64, frames: Vec<Frame>) {
        let loaded = Loaded { from, to, frames };
        if self.asked.is_some_and(|(asked, _)| asked == (from, to)) {
            self.full = loaded;
        } else if self.detail_asked == Some((from, to)) {
            self.detail = loaded;
        }
    }

    pub fn forget(&mut self) {
        *self = Self {
            range: self.range,
            lanes: std::mem::take(&mut self.lanes),
            ..Self::default()
        };
    }

    /// The size of the files, read again now and then.
    pub fn size(&mut self) -> u64 {
        let known = self
            .size
            .filter(|(_, since)| since.elapsed() < Duration::from_secs(5));
        let size = known.map_or_else(
            || record::folder().map_or(0, |folder| record::size(&folder)),
            |(size, _)| size,
        );
        if known.is_none() {
            self.size = Some((size, Instant::now()));
        }
        size
    }

    #[cfg(test)]
    pub fn follows(&self, program: &str) -> bool {
        self.program.as_deref() == Some(program)
    }

    /// Whether a moment is pinned, and whether the curves are zoomed.
    #[cfg(test)]
    pub fn held(&self) -> (bool, bool) {
        (self.pinned.is_some(), self.view.is_some())
    }

    fn whole(&self) -> (f64, f64) {
        (self.full.from as f64, self.full.to as f64)
    }

    fn shown(&self) -> (f64, f64) {
        self.view.unwrap_or_else(|| self.whole())
    }

    /// The finer reading once it has come, the whole range until then.
    fn data(&self) -> &Loaded {
        let (from, to) = self.shown();
        let fits = self.detail.from as f64 <= from && self.detail.to as f64 >= to;
        if self.view.is_some() && fits && self.detail.width() < self.full.width() {
            &self.detail
        } else {
            &self.full
        }
    }

    fn look(&mut self, from: f64, to: f64) {
        let (first, last) = self.whole();
        let whole = last - first;
        let span = (to - from).clamp(CLOSEST.min(whole), whole.max(CLOSEST));
        let from = from.clamp(first, (last - span).max(first));
        self.view = (span < whole).then_some((from, from + span));
        self.moved = Instant::now();
    }
}

fn clock(time: f64, format: &str) -> String {
    let local = Local.timestamp_opt(time as i64, 0).single();
    local.map_or_else(String::new, |time| time.format(format).to_string())
}

/// The marks of a time axis, on round hours of the local clock.
fn ticks(from: f64, to: f64, most: usize) -> Vec<(f64, String)> {
    const STEPS: [u64; 17] = [
        5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 10800, 21600, 43200, 86400,
        172_800,
    ];
    let span = (to - from).max(1.);
    let fits = |step: &u64| span / *step as f64 <= most.max(1) as f64;
    let step = STEPS.into_iter().find(fits).unwrap_or(7 * DAY) as f64;
    let zone = Local.timestamp_opt(from as i64, 0).single();
    let ahead = zone.map_or(0, |time| time.offset().fix().local_minus_utc());
    let first = ((from + f64::from(ahead)) / step).ceil() * step - f64::from(ahead);
    let count = ((to - first) / step).floor().max(-1.) as i64 + 1;
    (0..count)
        .map(|index| {
            let time = first + index as f64 * step;
            let midnight = clock(time, "%H:%M:%S") == "00:00:00";
            let format = match step {
                _ if midnight => "%d/%m",
                step if step < 60. => "%H:%M:%S",
                _ => "%H:%M",
            };
            (time, clock(time, format))
        })
        .collect()
}

/// A place in time and value on the screen.
struct Scale {
    rect: Rect,
    from: f64,
    to: f64,
    top: f64,
}

impl Scale {
    fn x(&self, time: f64) -> f32 {
        let part = (time - self.from) / (self.to - self.from).max(1.);
        self.rect.left() + part as f32 * self.rect.width()
    }

    fn y(&self, value: f64) -> f32 {
        self.rect.bottom() - (value / self.top).clamp(0., 1.) as f32 * self.rect.height()
    }

    fn time(&self, x: f32) -> f64 {
        let part = f64::from((x - self.rect.left()) / self.rect.width().max(1.));
        self.from + part.clamp(0., 1.) * (self.to - self.from)
    }
}

/// Curves in steps: a frame's value holds until the next one.
fn steps(data: &Loaded, scale: &Scale, value: impl Fn(&Frame) -> Option<f64>) -> Vec<Vec<Pos2>> {
    let mut runs: Vec<Vec<Pos2>> = Vec::new();
    let mut last = None;
    for (index, frame) in data.frames.iter().enumerate() {
        let (begun, end) = (frame.time, data.end(index));
        let Some(value) = value(frame) else {
            last = None;
            continue;
        };
        if end as f64 <= scale.from || begun as f64 >= scale.to {
            last = None;
            continue;
        }
        if last != Some(begun) {
            runs.push(Vec::new());
        }
        if let Some(run) = runs.last_mut() {
            run.push(pos2(scale.x(begun as f64), scale.y(value)));
            run.push(pos2(scale.x(end as f64), scale.y(value)));
        }
        last = Some(end);
    }
    runs
}

fn draw(painter: &egui::Painter, runs: Vec<Vec<Pos2>>, color: Color32, dashed: bool, fill: bool) {
    let bottom = painter.clip_rect().bottom();
    for run in runs {
        if fill {
            let mut mesh = Mesh::default();
            for pair in run.as_chunks::<2>().0 {
                let first = mesh.vertices.len() as u32;
                for point in pair {
                    mesh.colored_vertex(*point, color.gamma_multiply(0.22));
                    mesh.colored_vertex(pos2(point.x, bottom), color.gamma_multiply(0.04));
                }
                mesh.add_triangle(first, first + 1, first + 2);
                mesh.add_triangle(first + 1, first + 2, first + 3);
            }
            painter.add(Shape::mesh(mesh));
        }
        let stroke = Stroke::new(1.5, color);
        if dashed {
            painter.extend(Shape::dashed_line(&run, stroke, 4., 3.));
        } else {
            painter.add(Shape::line(run, stroke));
        }
    }
}

/// Diagonal lines where nothing was recorded.
fn hatch(ui: &Ui, rect: Rect, label: &str) {
    let p = palette(ui);
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let stroke = Stroke::new(1., p.ink_3.gamma_multiply(0.25));
    let high = rect.height();
    for index in 0..((rect.width() + high) / 9.) as usize + 1 {
        let x = rect.left() + index as f32 * 9.;
        painter.line_segment([pos2(x, rect.top()), pos2(x - high, rect.bottom())], stroke);
    }
    if rect.width() > 110. && high > 24. {
        let font = theme::small();
        let galley = painter.layout_no_wrap(label.to_owned(), font, p.ink_3);
        let place = Rect::from_center_size(rect.center(), galley.size() + vec2(12., 4.));
        painter.rect_filled(place, 4., p.window);
        painter.galley(place.min + vec2(6., 2.), galley, p.ink_3);
    }
}

fn range_name(seconds: u64, lang: Lang) -> &'static str {
    match seconds {
        300 => "5 minutes",
        HOUR => lang.t("1 heure", "1 hour"),
        10_800 => lang.t("3 heures", "3 hours"),
        DAY => lang.t("1 jour", "1 day"),
        259_200 => lang.t("3 jours", "3 days"),
        _ => lang.t("7 jours", "7 days"),
    }
}

impl Vigie {
    /// Asks for the frames the page is short of.
    fn load_past(&mut self) {
        let now = record::now();
        let past = &self.past;
        let every = record::width(past.range).max(STEP);
        let waits = past.asked.is_none_or(|((from, to), since)| {
            let same = to - from == past.range;
            !same || (!self.paused && since.elapsed().as_secs() >= every)
        });
        if waits {
            let moments = (now - past.range, now);
            self.past.asked = Some((moments, Instant::now()));
            self.send(Job::Past(moments.0, moments.1));
        }
        // Once the hand has stopped, the part in view is read more finely.
        let past = &self.past;
        if let Some((from, to)) = past.view
            && past.grab.is_none()
            && past.moved.elapsed() > Duration::from_millis(200)
        {
            let moments = (from as u64, to.ceil() as u64);
            if past.detail_asked != Some(moments)
                && record::width(moments.1 - moments.0) < past.full.width()
            {
                self.past.detail_asked = Some(moments);
                self.send(Job::Past(moments.0, moments.1));
            }
        }
    }

    pub fn past(&mut self, ui: &mut Ui) {
        self.load_past();
        let p = palette(ui);
        let whole = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(whole);
        let (bar, rest) = whole.split_top_bottom_at_y(whole.top() + 38.);
        let foot = 66.;
        let wanted = self.past.lanes.len() as f32 * 130. + foot;
        let least = (rest.height() * 0.5).min(wanted.max(210.));
        let high = wanted.clamp(least, (rest.height() - 170.).max(least));
        let (chart, below) = rest.split_top_bottom_at_y(rest.top() + high);
        let below = below.with_min_y(below.top() + 9.);

        ui.painter().add(card(p).paint(chart));
        self.chart(ui, chart.shrink2(vec2(12., 6.)));
        self.pills(ui, bar.with_max_y(bar.bottom() - 6.));
        if below.height() > 60. {
            ui.painter().add(card(p).paint(below));
            ui.scope_builder(UiBuilder::new().max_rect(below.shrink(1.)), |ui| {
                self.programs(ui);
            });
        }
    }

    /// The moment the page describes: pointed at, pinned, or the latest.
    fn moment(&self) -> Option<f64> {
        self.past.hovered.or(self.past.pinned)
    }

    fn frame_read(&self) -> Option<&Frame> {
        let data = self.past.data();
        match self.moment() {
            Some(time) => data.at(time).map(|index| &data.frames[index]),
            None if self.past.view.is_some() => {
                let (_, to) = self.past.shown();
                data.at(to - 1.).map(|index| &data.frames[index])
            }
            None => data.frames.last(),
        }
    }

    /// The readings at the moment described; pressed, one opens its lane.
    fn pills(&mut self, ui: &mut Ui, bar: Rect) {
        let (lang, p) = (self.lang, palette(ui));
        let frame = self.frame_read();
        // A sensor this computer has not needs no lane.
        let data = self.past.data();
        let known = |lane: &Lane| {
            let mut frames = data.frames.iter().rev().take(60);
            *lane != Lane::Battery && *lane != Lane::Gpu && *lane != Lane::Temperature
                || self.past.lanes.contains(lane)
                || frames.any(|frame| lane.value(frame, lang).is_some())
        };
        let pills: Vec<_> = LANES
            .into_iter()
            .filter(known)
            .map(|lane| {
                let value = frame.and_then(|frame| lane.value(frame, lang));
                let value = value.map_or("–".to_owned(), |value| lane.format(value, lang));
                (lane, value)
            })
            .collect();
        let mut pressed = None;
        let live = self.past.view.is_none() && self.past.pinned.is_none();
        let back = self.t("Revenir au direct", "Back to live");
        let mut resume = false;
        let compact = bar.width() < pills.len() as f32 * 142. + 150.;
        ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            ui.horizontal(|ui| {
                for (lane, value) in &pills {
                    let on = self.past.lanes.contains(lane);
                    let name = lane.name(lang);
                    // A fixed width: a pill does not move as its figure changes.
                    let long = if lane.is_rate() { 78. } else { 42. };
                    let label = ui.painter().layout_no_wrap(
                        name.to_owned(),
                        theme::body(),
                        if on { p.ink } else { p.ink_2 },
                    );
                    let figure = if compact { 0. } else { long };
                    let size = vec2(label.size().x + figure + 34., 30.);
                    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                    response.widget_info(|| {
                        WidgetInfo::selected(Role::CheckBox, true, on, format!("{name} {value}"))
                    });
                    let fill = match (on, response.hovered()) {
                        (true, _) => p.layer_strong,
                        (false, true) => p.hover_strong,
                        (false, false) => p.control,
                    };
                    let color = lane.color(p);
                    let edge = if on {
                        color.gamma_multiply(0.6)
                    } else {
                        p.stroke
                    };
                    ui.painter()
                        .rect(rect, 6., fill, Stroke::new(1., edge), StrokeKind::Inside);
                    let mark = rect.left_center() + vec2(14., 0.);
                    let square = Rect::from_center_size(mark, Vec2::splat(8.));
                    if on {
                        ui.painter().rect_filled(square, 2., color);
                    } else {
                        let edge = Stroke::new(1.5, color);
                        ui.painter()
                            .rect_stroke(square, 2., edge, StrokeKind::Inside);
                    }
                    let at = pos2(rect.left() + 24., rect.center().y - label.size().y / 2.);
                    ui.painter().galley(at, label, p.ink);
                    if !compact {
                        let place = rect.with_max_x(rect.right() - 10.);
                        let font = theme::semibold(13.);
                        text(ui, place, Align2::RIGHT_CENTER, value, font, p.ink);
                    }
                    if response.has_focus() {
                        focus_ring(ui, rect);
                    }
                    let hint = self.t("Afficher ou retirer la courbe", "Show or remove the curve");
                    if response.on_hover_text(hint).clicked() {
                        pressed = Some(*lane);
                    }
                }
                let room = ui.available_rect_before_wrap();
                let label = if live {
                    self.t("En direct", "Live")
                } else {
                    back
                };
                let wide = if live { 90. } else { 150. };
                let place = Rect::from_min_max(
                    pos2((room.right() - wide).max(room.left()), room.top()),
                    pos2(room.right(), room.top() + 30.),
                );
                let id = ui.scope_id().with("live");
                let response = ui.interact(place, id, Sense::click());
                response.widget_info(|| WidgetInfo::labeled(Role::Button, !live, label));
                if !live {
                    let fill = if response.hovered() {
                        p.hover_strong
                    } else {
                        p.control
                    };
                    let edge = Stroke::new(1., p.stroke);
                    ui.painter().rect(place, 6., fill, edge, StrokeKind::Inside);
                }
                let dot = if live && !self.paused {
                    p.accent
                } else {
                    p.ink_3
                };
                ui.painter()
                    .circle_filled(place.left_center() + vec2(14., 0.), 3.5, dot);
                let words = place.with_min_x(place.left() + 24.);
                text(
                    ui,
                    words,
                    Align2::LEFT_CENTER,
                    label,
                    theme::body(),
                    p.ink_2,
                );
                if response.has_focus() {
                    focus_ring(ui, place);
                }
                resume = response.clicked() && !live;
            });
        });
        if resume {
            self.past.view = None;
            self.past.pinned = None;
        }
        if let Some(lane) = pressed {
            let lanes = &mut self.past.lanes;
            if !lanes.contains(&lane) {
                lanes.push(lane);
                lanes.sort_by_key(|lane| *lane as usize);
            } else if lanes.len() > 1 {
                lanes.retain(|other| *other != lane);
            }
        }
    }

    fn chart(&mut self, ui: &mut Ui, area: Rect) {
        const GUTTER: f32 = 66.;
        let (lang, p) = (self.lang, palette(ui));
        let (above, foot) = area.split_top_bottom_at_y(area.bottom() - 58.);
        let plots = Rect::from_min_max(
            pos2(above.left() + GUTTER, above.top()),
            pos2(above.right() - 8., above.bottom()),
        );
        let (from, to) = self.past.shown();
        let scale = |rect: Rect, top: f64| Scale {
            rect,
            from,
            to,
            top,
        };
        let time_scale = scale(plots, 1.);

        // The hand on the curves: point, pin, slide, zoom.
        let id = ui.scope_id().with("lanes");
        let response = ui.interact(plots, id, Sense::click_and_drag());
        response
            .widget_info(|| WidgetInfo::labeled(Role::Image, true, self.t("Courbes", "Curves")));
        let at = response.hover_pos().map(|at| time_scale.time(at.x));
        self.past.hovered = at.filter(|_| !response.dragged());
        if response.clicked() {
            self.past.pinned = match self.past.pinned {
                Some(_) => None,
                None => at,
            };
        }
        if response.double_clicked() {
            self.past.view = None;
            self.past.pinned = None;
        }
        if response.dragged() && self.past.view.is_some() {
            let per_point = (to - from) / f64::from(plots.width().max(1.));
            let shift = f64::from(response.drag_delta().x) * per_point;
            self.past.look(from - shift, to - shift);
        }
        let wheel = ui.input(|i| i.smooth_scroll_delta().y);
        if let Some(at) = at.filter(|_| wheel != 0.) {
            let factor = f64::from((-wheel / 240.).exp());
            self.past
                .look(at - (at - from) * factor, at + (to - at) * factor);
        }

        let (from, to) = self.past.shown();
        let scale = |rect: Rect, top: f64| Scale {
            rect,
            from,
            to,
            top,
        };
        let data = self.past.data();
        let read = self.frame_read();
        let missing = self.t("Non enregistré", "Not recorded");
        let marks = ticks(from, to, (plots.width() / 90.) as usize);
        let high = plots.height() / self.past.lanes.len().max(1) as f32;
        for (index, lane) in self.past.lanes.iter().enumerate() {
            let top = plots.top() + index as f32 * high;
            let row = Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), high));
            let plot = Rect::from_min_max(
                pos2(plots.left(), row.top() + 26.),
                pos2(plots.right(), row.bottom() - 6.),
            );
            let color = lane.color(p);
            let (first, second) = lane.readings(lang);
            let inside = |frame: &&Frame| {
                let time = frame.time as f64;
                time <= to && time + data.width() as f64 >= from
            };
            let highest = || {
                let frames = data.frames.iter().filter(inside);
                let both = frames.flat_map(|frame| {
                    [frame.get(first), second.and_then(|(_, r, _)| frame.get(r))]
                });
                both.flatten().fold(0., f64::max)
            };
            let axis = if lane.is_rate() {
                widgets::ceiling(highest() as f32).into()
            } else {
                100.
            };
            let scale = scale(plot, axis);

            // The title row.
            let square =
                Rect::from_center_size(pos2(plots.left() + 6., row.top() + 13.), Vec2::splat(8.));
            ui.painter().rect_filled(square, 2., color);
            let title = Rect::from_min_max(
                pos2(square.right() + 8., row.top()),
                pos2(plots.right(), row.top() + 26.),
            );
            let value = read.and_then(|frame| lane.value(frame, lang));
            let value = value.map_or("–".into(), |value| lane.format(value, lang));
            let mut parts = vec![
                (lane.name(lang).to_owned(), theme::semibold(13.), p.ink),
                (format!("   {value}"), theme::semibold(13.), p.ink),
            ];
            if let Some((one, reading, other)) = second {
                for (name, reading) in [(one, first), (other, reading)] {
                    if let Some(value) = read.and_then(|frame| frame.get(reading)) {
                        let value = lane.format(value, lang);
                        parts.push((format!("    {name} {value}"), theme::small(), p.ink_2));
                    }
                }
            }
            if let Some(frame) = read.filter(|_| *lane == Lane::Cpu && data.width() > STEP) {
                let peak = lang.percent(frame.peak, 0);
                let text = format!("    {} {peak}", self.t("Maximum", "Peak"));
                parts.push((text, theme::small(), p.ink_3));
            }
            if let Some(name) = &self.past.program {
                let program = read.map(|frame| {
                    let found = frame.programs.iter().find(|p| p.name == *name);
                    found.cloned().unwrap_or_default()
                });
                let part = program.and_then(|p| lane.part(&p, self.snapshot.memory_total));
                if let Some(part) = part {
                    let text = format!("    {name} {}", lane.format(part, lang));
                    parts.push((text, theme::small(), p.ink));
                }
            }
            let parts: Vec<_> = parts
                .iter()
                .map(|(text, font, color)| (text.as_str(), font.clone(), *color))
                .collect();
            widgets::run(
                ui,
                pos2(title.left(), title.top() + 21.),
                &parts,
                title.right(),
            );

            // The grid, its figures at the left.
            let grid = Stroke::new(1., p.stroke);
            let rows = if plot.height() > 70. { 4 } else { 2 };
            for row in 0..=rows {
                let value = axis * f64::from(rows - row) / f64::from(rows);
                let y = plot.top() + plot.height() * row as f32 / rows as f32;
                ui.painter().hline(plot.x_range(), y, grid);
                let place = Rect::from_center_size(
                    pos2(area.left() + GUTTER / 2. - 4., y),
                    vec2(GUTTER - 4., 14.),
                );
                let label = if lane.is_rate() {
                    lang.scale(value as f32)
                } else {
                    lane.format(value, lang)
                };
                if rows == 2 || row % 2 == 0 {
                    text(
                        ui,
                        place,
                        Align2::RIGHT_CENTER,
                        &label,
                        theme::small(),
                        p.ink_3,
                    );
                }
            }
            for (time, _) in &marks {
                ui.painter().vline(scale.x(*time), plot.y_range(), grid);
            }

            for (begun, end) in data.gaps() {
                let (left, right) = (scale.x(begun as f64), scale.x(end as f64));
                let gap = Rect::from_x_y_ranges(left..=right, plot.y_range()).intersect(plot);
                if gap.is_positive() {
                    hatch(ui, gap, missing);
                }
            }
            let painter = ui.painter().with_clip_rect(plot.intersect(ui.clip_rect()));
            if *lane == Lane::Cpu && data.width() > STEP {
                let peaks = steps(data, &scale, |frame| Some(frame.peak.into()));
                for pair in peaks.iter().flat_map(|run| run.as_chunks::<2>().0) {
                    let band = Rect::from_two_pos(pair[0], pos2(pair[1].x, plot.bottom()));
                    painter.rect_filled(band, 0., color.gamma_multiply(0.08));
                }
            }
            let runs = steps(data, &scale, |frame| frame.get(first));
            draw(&painter, runs, color, false, true);
            if let Some((_, reading, _)) = second {
                let runs = steps(data, &scale, |frame| frame.get(reading));
                draw(&painter, runs, color.gamma_multiply(0.7), true, false);
            }
            if let Some(name) = &self.past.program {
                let memory = self.snapshot.memory_total;
                let runs = steps(data, &scale, |frame| {
                    let program = frame.programs.iter().find(|p| p.name == *name);
                    // Not among the busiest: too little to have been written.
                    let none = Program::default();
                    lane.part(program.unwrap_or(&none), memory)
                });
                draw(&painter, runs, p.ink, true, false);
            }
        }

        // The time under the lanes, and the moment described.
        let row = foot.with_max_y(foot.top() + 18.);
        for (time, label) in &marks {
            let x = time_x(plots, from, to, *time);
            let place = Rect::from_center_size(pos2(x, row.center().y), vec2(80., 16.));
            text(
                ui,
                place,
                Align2::CENTER_CENTER,
                label,
                theme::small(),
                p.ink_3,
            );
        }
        if let Some(time) = self.moment().filter(|time| (from..=to).contains(time)) {
            let x = time_x(plots, from, to, time);
            let line = Stroke::new(1., p.ink_2);
            ui.painter().vline(x, plots.y_range(), line);
            let format = if to - from > DAY as f64 {
                "%d/%m %H:%M"
            } else {
                "%H:%M:%S"
            };
            let label = clock(time, format);
            let galley = ui
                .painter()
                .layout_no_wrap(label, theme::small(), p.on_accent);
            let size = galley.size() + vec2(12., 2.);
            let x = x.clamp(plots.left() + size.x / 2., plots.right() - size.x / 2.);
            let place = Rect::from_center_size(pos2(x, row.center().y), size);
            ui.painter().rect_filled(place, 4., p.accent);
            ui.painter()
                .galley(place.min + vec2(6., 1.), galley, p.on_accent);
        }
        self.navigator(ui, foot.with_min_y(foot.bottom() - 36.));
    }

    /// The whole range in small, with a box around the part shown.
    fn navigator(&mut self, ui: &mut Ui, foot: Rect) {
        let (lang, p) = (self.lang, palette(ui));
        let (left, right) = foot.split_left_right_at_x(foot.left() + 118.);
        let mut range = self.past.range;
        let left = Rect::from_center_size(left.center(), vec2(left.width(), 30.));
        ui.scope_builder(UiBuilder::new().max_rect(left), |ui| {
            combo("history-range")
                .width(104.)
                .selected_text(range_name(range, lang))
                .show_ui(ui, |ui| {
                    for seconds in RANGES {
                        ui.selectable_value(&mut range, seconds, range_name(seconds, lang));
                    }
                });
        });
        if range != self.past.range {
            self.past.range = range;
            self.past.view = None;
            self.past.pinned = None;
            self.load_past();
        }
        let strip = Rect::from_min_max(right.min, pos2(right.right() - 8., right.bottom()));
        let edge = Stroke::new(1., p.stroke);
        ui.painter()
            .rect(strip, 4., p.window, edge, StrokeKind::Inside);
        let (first, last) = self.past.whole();
        let lane = self.past.lanes[0];
        let reading = lane.readings(lang).0;
        let values = self.past.full.frames.iter().filter_map(|f| f.get(reading));
        let top = if lane.is_rate() {
            widgets::ceiling(values.fold(0., f64::max) as f32).into()
        } else {
            100.
        };
        let scale = Scale {
            rect: strip.shrink(2.),
            from: first,
            to: last,
            top,
        };
        let painter = ui.painter().with_clip_rect(strip.intersect(ui.clip_rect()));
        let runs = steps(&self.past.full, &scale, |frame| frame.get(reading));
        draw(
            &painter,
            runs,
            lane.color(p).gamma_multiply(0.8),
            false,
            true,
        );
        let (from, to) = self.past.shown();
        let shown = Rect::from_x_y_ranges(scale.x(from)..=scale.x(to), strip.y_range());
        if self.past.view.is_some() {
            for side in [
                strip.with_max_x(shown.left()),
                strip.with_min_x(shown.right()),
            ] {
                painter.rect_filled(side, 0., p.window.gamma_multiply(0.6));
            }
        }
        let stroke = Stroke::new(1.5, p.accent);
        ui.painter()
            .rect_stroke(shown, 4., stroke, StrokeKind::Inside);

        let id = ui.scope_id().with("navigator");
        let response = ui.interact(strip, id, Sense::click_and_drag());
        response.widget_info(|| {
            let name = self.t("Période affichée", "Period shown");
            WidgetInfo::labeled(Role::Image, true, name)
        });
        let response = response.on_hover_text(self.t(
            "Glissez pour choisir une période, double-cliquez pour tout revoir.",
            "Drag to choose a period, double-click to see everything again.",
        ));
        if response.double_clicked() {
            self.past.view = None;
        }
        let time = response.interact_pointer_pos().map(|at| scale.time(at.x));
        if let Some(time) = time {
            if response.drag_started() {
                let begun = ui.input(|i| i.pointer.press_origin());
                let begun = begun.map_or(time, |at| scale.time(at.x));
                let held = self.past.view.is_some() && (from..=to).contains(&begun);
                self.past.grab = Some(if held {
                    Grab::Move(begun - from)
                } else {
                    Grab::Select(begun)
                });
            }
            match self.past.grab {
                Some(Grab::Move(offset)) if response.dragged() => {
                    let from = time - offset;
                    let span = to - self.past.shown().0;
                    self.past.look(from, from + span);
                }
                Some(Grab::Select(begun)) if response.dragged() => {
                    self.past.look(begun.min(time), begun.max(time));
                }
                _ => {}
            }
        }
        if !response.dragged() {
            self.past.grab = None;
        }
    }

    /// The programs of the frame described.
    fn programs(&mut self, ui: &mut Ui) {
        let (lang, p) = (self.lang, palette(ui));
        let whole = ui.available_rect_before_wrap();
        let data = self.past.data();
        let frame = self.frame_read();
        let width = data.width();
        let title = match frame {
            Some(frame) => {
                let day = if self.past.range > DAY || width >= 600 {
                    "%d/%m %H:%M"
                } else {
                    "%H:%M:%S"
                };
                let mut title = format!(
                    "{} {}",
                    self.t("Processus à", "Processes at"),
                    clock(frame.time as f64, day)
                );
                if width > STEP {
                    let over = self.t("moyenne sur", "average over");
                    let span = match width {
                        width if width >= HOUR => format!("{} h", width / HOUR),
                        width if width >= 60 => format!("{} min", width / 60),
                        width => format!("{width} s"),
                    };
                    title += &format!(" · {over} {span}");
                }
                title
            }
            None if data.frames.is_empty() => {
                let text = self.t(
                    "Rien d’enregistré sur cette période",
                    "Nothing recorded in this period",
                );
                text.to_owned()
            }
            None => self
                .t(
                    "Aucun enregistrement à cet instant",
                    "Nothing recorded at this moment",
                )
                .to_owned(),
        };
        let (head, list) = whole.split_top_bottom_at_y(whole.top() + 32.);
        let head = head.shrink2(vec2(12., 0.));
        let font = theme::semibold(13.);
        let shown = text(ui, head, Align2::LEFT_CENTER, &title, font, p.ink);
        let hint = if self.settings.record {
            self.t(
                "Cliquez sur les courbes pour garder un instant, sur un processus pour voir sa courbe.",
                "Click the curves to keep a moment, a process to see its curve.",
            )
        } else {
            self.t(
                "L’enregistrement est désactivé dans les paramètres.",
                "Recording is off in the settings.",
            )
        };
        let rest = head.with_min_x(shown.right() + 24.);
        text(
            ui,
            rest,
            Align2::RIGHT_CENTER,
            hint,
            theme::small(),
            p.ink_3,
        );

        let search = self.search.trim().to_lowercase();
        let name = |program: &Program| {
            let app = self.apps.get(&program.name.to_lowercase());
            app.map_or(program.name.clone(), |app| app.name.clone())
        };
        let mut rows: Vec<Program> = frame.map(|f| f.programs.clone()).unwrap_or_default();
        rows.retain(|program| {
            program.name.to_lowercase().contains(&search)
                || name(program).to_lowercase().contains(&search)
        });
        let sort = self.sorts[4];
        rows.sort_by(|a, b| {
            let order = match sort.column {
                0 => by_text(&name(a), &name(b)),
                1 => a.cpu.total_cmp(&b.cpu),
                2 => a.memory.total_cmp(&b.memory),
                3 => a.disk.total_cmp(&b.disk),
                4 => a.network.total_cmp(&b.network),
                _ => a.gpu.total_cmp(&b.gpu),
            };
            directed(order, sort).then_with(|| a.name.cmp(&b.name))
        });
        let columns = [
            column(self.t("Nom", "Name"), 0., false),
            column("CPU", 80., true),
            column(self.t("Mémoire", "Memory"), 100., true),
            column(self.t("Disque", "Disk"), 110., true),
            column(self.t("Réseau", "Network"), 110., true),
            column("GPU", 80., true),
        ];
        let rate = |value: f64| match value as u64 {
            0 => "0".to_owned(),
            bytes => format!("{}/s", lang.bytes(bytes)),
        };
        let part = |value: f32| lang.percent(value, usize::from((0.05..10.).contains(&value)));
        let figures = |p: &Program| {
            [
                (
                    part(p.cpu),
                    theme::heat(Heat::Percent, p.cpu.into()),
                    p.cpu >= 0.05,
                ),
                (
                    lang.bytes(p.memory as u64),
                    theme::heat(Heat::Memory, p.memory),
                    p.memory > 0.,
                ),
                (rate(p.disk), theme::heat(Heat::Rate, p.disk), p.disk >= 1.),
                (
                    rate(p.network),
                    theme::heat(Heat::Rate, p.network),
                    p.network >= 1.,
                ),
                (
                    part(p.gpu),
                    theme::heat(Heat::Percent, p.gpu.into()),
                    p.gpu >= 0.05,
                ),
            ]
        };
        let chosen = self.past.program.clone();
        let clicked = ui
            .scope_builder(UiBuilder::new().max_rect(list), |ui| {
                table::show(
                    ui,
                    "history",
                    &columns,
                    &[],
                    &mut self.sorts[4],
                    rows.len(),
                    |row| chosen.as_ref() == Some(&rows[row].name),
                    |row| {
                        let texts = figures(&rows[row]).map(|(text, ..)| text).join(", ");
                        format!("{}, {texts}", name(&rows[row]))
                    },
                    |ui, row, cells| {
                        let program = &rows[row];
                        let app = self.apps.get(&program.name.to_lowercase());
                        let place = table::inner(cells[0]);
                        let icon = pos2(place.left() + 8., place.center().y);
                        app_icon(ui, icon, 16., app, p.ink_2);
                        let place = place.with_min_x(icon.x + 16.);
                        let title = name(program);
                        let font = theme::body();
                        let shown = text(ui, place, Align2::LEFT_CENTER, &title, font, p.ink);
                        if title != program.name {
                            let rest = place.with_min_x(shown.right() + 8.);
                            let font = theme::body();
                            text(ui, rest, Align2::LEFT_CENTER, &program.name, font, p.ink_3);
                        }
                        for (cell, (value, heat, live)) in cells[1..].iter().zip(figures(program)) {
                            if heat > 0. {
                                ui.painter()
                                    .rect_filled(*cell, 0., p.heat.gamma_multiply(heat));
                            }
                            let color = if live { p.ink } else { p.ink_3 };
                            table::put(ui, *cell, &value, true, theme::body(), color);
                        }
                    },
                )
            })
            .inner;
        if let Some(row) = clicked {
            let name = rows[row].name.clone();
            self.past.program = (self.past.program.as_ref() != Some(&name)).then_some(name);
        }
    }

    /// The icon and name of the section in the settings.
    pub fn history_section(&self) -> (Icon, &'static str) {
        (Icon::History, self.t("Historique", "History"))
    }
}

fn time_x(plots: Rect, from: f64, to: f64, time: f64) -> f32 {
    let scale = Scale {
        rect: plots,
        from,
        to,
        top: 1.,
    };
    scale.x(time)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded(from: u64, to: u64, times: &[u64]) -> Loaded {
        let frame = |time: &u64| Frame {
            time: *time,
            values: vec![Some(50.)],
            ..Default::default()
        };
        Loaded {
            from,
            to,
            frames: times.iter().map(frame).collect(),
        }
    }

    #[test]
    fn a_gap_is_not_drawn_over() {
        let data = loaded(1000, 1300, &[1000, 1005, 1010, 1200, 1205, 1295]);
        assert_eq!(data.gaps(), [(1015, 1200), (1210, 1295)]);
        assert_eq!(data.at(1007.), Some(1));
        assert_eq!(data.at(1100.), None);
        assert_eq!(data.at(999.), None);
        let scale = Scale {
            rect: Rect::from_min_size(Pos2::ZERO, vec2(300., 100.)),
            from: 1000.,
            to: 1300.,
            top: 100.,
        };
        let runs = steps(&data, &scale, |frame| frame.get(Reading::Cpu));
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].first(), Some(&pos2(0., 50.)));
        assert_eq!(runs[0].last(), Some(&pos2(15., 50.)));
    }

    #[test]
    fn a_look_stays_within_the_range() {
        let mut past = Past {
            full: loaded(1000, 4600, &[]),
            ..Default::default()
        };
        past.look(0., 600.);
        assert_eq!(past.view, Some((1000., 1600.)));
        past.look(4500., 4510.);
        assert_eq!(past.view, Some((4500., 4560.)));
        past.look(900., 9000.);
        assert_eq!(past.view, None);
    }

    #[test]
    fn marks_are_round_and_few() {
        for span in [60., 300., 10_800., 86_400., 604_800.] {
            let marks = ticks(1_800_000_003., 1_800_000_003. + span, 8);
            assert!((1..=9).contains(&marks.len()), "{span} {marks:?}");
            assert!(
                marks
                    .iter()
                    .all(|(time, _)| (*time as u64).is_multiple_of(5))
            );
        }
    }
}
