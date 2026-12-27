//! The Processes page: the overview band, the list, and the details pane.

use crate::app::{Question, Vigie, by_text, directed, percent};
use crate::i18n::Lang;
use crate::linux::{self, App};
use crate::sampler::{Job, Process};
use crate::specs::Part;
use crate::table::{self, Sort, column};
use crate::theme::{self, Heat, Palette, palette};
use crate::widgets::{self, Icon, Line, badge, combo, fact, icon_button, run, text};
use eframe::egui::{
    self, Align2, Button, Color32, FontId, Frame, Image, ImageSource, Margin, Rect, RichText,
    ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2, load::Bytes, pos2, vec2,
};
use std::collections::{HashMap, HashSet};
use sysinfo::Signal;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Categories,
    Tree,
    List,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    Apps,
    Background,
    System,
}

impl Category {
    fn name(self, lang: Lang) -> &'static str {
        match self {
            Self::Apps => lang.t("Applications", "Apps"),
            Self::Background => lang.t("Processus en arrière-plan", "Background processes"),
            Self::System => lang.t("Processus système", "System processes"),
        }
    }

    fn color(self, p: &Palette) -> Color32 {
        match self {
            Self::Apps => p.apps,
            Self::Background => p.background,
            Self::System => p.system,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Sums {
    cpu: f32,
    memory: u64,
    read: u64,
    written: u64,
    network: u64,
    gpu: f32,
}

impl Sums {
    fn of<'a>(processes: impl IntoIterator<Item = &'a Process>) -> Self {
        let mut sums = Self::default();
        for p in processes {
            sums.cpu += p.cpu;
            sums.memory += p.memory;
            sums.read += p.read;
            sums.written += p.written;
            sums.network += p.received + p.sent;
            sums.gpu += p.gpu;
        }
        sums
    }
}

/// One row of the list.
struct Row<'a> {
    category: Option<Category>,
    /// The process, or the oldest of those the row stands for.
    first: &'a Process,
    /// The application's name where one is known, else the process's.
    name: &'a str,
    count: usize,
    depth: usize,
    /// What folds the row, for the rows that do.
    key: Option<String>,
    open: bool,
    sums: Sums,
}

impl<'a> Row<'a> {
    fn one(first: &'a Process, name: &'a str, depth: usize) -> Self {
        Self {
            category: None,
            first,
            name,
            count: 1,
            depth,
            key: None,
            open: false,
            sums: Sums::of([first]),
        }
    }
}

/// The installed application a process belongs to.
fn app_of<'a>(process: &Process, apps: &'a HashMap<String, App>) -> Option<&'a App> {
    let file = process.exe.rsplit('/').next().unwrap_or_default();
    let file = file.trim_end_matches(" (deleted)").to_lowercase();
    apps.get(&file)
        .or_else(|| apps.get(&process.name.to_lowercase()))
}

fn found(process: &Process, search: &str) -> bool {
    search.is_empty()
        || process.name.to_lowercase().contains(search)
        || process.command.to_lowercase().contains(search)
        || process.user.to_lowercase() == search
        || process.pid.to_string() == search
}

fn order(rows: &mut [Row], sort: Sort) {
    rows.sort_by(|a, b| {
        let order = match sort.column {
            0 => by_text(a.name, b.name),
            1 => a.first.pid.cmp(&b.first.pid),
            2 => by_text(&a.first.user, &b.first.user),
            3 => a.sums.cpu.total_cmp(&b.sums.cpu),
            4 => a.sums.memory.cmp(&b.sums.memory),
            5 => a.sums.read.cmp(&b.sums.read),
            6 => a.sums.written.cmp(&b.sums.written),
            7 => a.sums.network.cmp(&b.sums.network),
            _ => a.sums.gpu.total_cmp(&b.sums.gpu),
        };
        directed(order, sort).then(a.first.pid.cmp(&b.first.pid))
    });
}

struct List<'a> {
    all: &'a [Process],
    apps: &'a HashMap<String, App>,
    user: &'a str,
    search: &'a str,
    sort: Sort,
    /// Rows not in their usual state: categories and branches begin open,
    /// applications folded.
    flipped: &'a HashSet<String>,
}

impl<'a> List<'a> {
    fn name(&self, process: &'a Process) -> &'a str {
        app_of(process, self.apps).map_or(process.name.as_str(), |app| &app.name)
    }

    fn rows(&self, view: View) -> Vec<Row<'a>> {
        let search = self.search.trim().to_lowercase();
        let found: Vec<_> = self.all.iter().filter(|p| found(p, &search)).collect();
        match view {
            View::Categories => self.categories(&found),
            // A branch without its trunk would mislead: a search gives a list.
            View::Tree if search.is_empty() => self.tree(),
            View::Tree | View::List => {
                let mut rows: Vec<_> = found
                    .into_iter()
                    .map(|p| Row::one(p, self.name(p), 0))
                    .collect();
                order(&mut rows, self.sort);
                rows
            }
        }
    }

    fn categories(&self, found: &[&'a Process]) -> Vec<Row<'a>> {
        let mut rows = Vec::new();
        for category in [Category::Apps, Category::Background, Category::System] {
            let mut groups: Vec<(&str, Vec<&Process>)> = Vec::new();
            let mut places: HashMap<&str, usize> = HashMap::new();
            for process in found {
                let own = process.user == self.user;
                let app = app_of(process, self.apps);
                let its = match (own, app) {
                    (true, Some(_)) => Category::Apps,
                    (true, None) => Category::Background,
                    (false, _) => Category::System,
                };
                if its != category {
                    continue;
                }
                let name = app.map_or(process.name.as_str(), |app| &app.name);
                let place = *places.entry(name).or_insert(groups.len());
                if place == groups.len() {
                    groups.push((name, Vec::new()));
                }
                groups[place].1.push(process);
            }
            let Some(first) = groups.first().map(|(_, members)| members[0]) else {
                continue;
            };
            let key = format!("{category:?}");
            let open = !self.flipped.contains(&key);
            rows.push(Row {
                category: Some(category),
                count: groups.len(),
                key: Some(key),
                open,
                sums: Sums::of(
                    groups
                        .iter()
                        .flat_map(|(_, members)| members.iter().copied()),
                ),
                ..Row::one(first, "", 0)
            });
            if !open {
                continue;
            }
            let mut members_of = HashMap::new();
            let mut heads: Vec<_> = groups
                .into_iter()
                .map(|(name, members)| {
                    let oldest = members.iter().min_by_key(|p| (p.started, p.pid));
                    let mut row = Row::one(oldest.expect("a group has a member"), name, 0);
                    if members.len() > 1 {
                        let key = format!("{category:?}/{name}");
                        row.count = members.len();
                        row.sums = Sums::of(members.iter().copied());
                        row.open = self.flipped.contains(&key);
                        row.key = Some(key);
                        members_of.insert(name, members);
                    }
                    row
                })
                .collect();
            order(&mut heads, self.sort);
            for head in heads {
                let inside = head.open.then(|| members_of.remove(head.name)).flatten();
                rows.push(head);
                let mut inside: Vec<_> = inside
                    .into_iter()
                    .flatten()
                    .map(|p| Row::one(p, &p.name, 1))
                    .collect();
                order(&mut inside, self.sort);
                rows.extend(inside);
            }
        }
        rows
    }

    fn tree(&self) -> Vec<Row<'a>> {
        let known: HashSet<u32> = self.all.iter().map(|p| p.pid).collect();
        let mut children: HashMap<Option<u32>, Vec<Row>> = HashMap::new();
        for process in self.all {
            // The kernel's threads are not listed: their children stand alone.
            let parent = process
                .parent
                .filter(|pid| known.contains(pid) && *pid != process.pid);
            let row = Row::one(process, self.name(process), 0);
            children.entry(parent).or_default().push(row);
        }
        for rows in children.values_mut() {
            order(rows, self.sort);
            rows.reverse();
        }
        let mut rows = Vec::new();
        let mut waiting = children.remove(&None).unwrap_or_default();
        while let Some(mut row) = waiting.pop() {
            if let Some(mut below) = children.remove(&Some(row.first.pid)) {
                let key = format!("{}@{}", row.first.pid, row.first.started);
                row.open = !self.flipped.contains(&key);
                row.key = Some(key);
                if row.open {
                    below
                        .iter_mut()
                        .for_each(|child| child.depth = row.depth + 1);
                    waiting.append(&mut below);
                }
            }
            rows.push(row);
        }
        rows
    }
}

/// Fields as RFC 4180 asks, and no field a spreadsheet would run as a formula.
fn csv(processes: &[Process]) -> String {
    let quote = |text: &str| {
        let guard = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
            "'"
        } else {
            ""
        };
        format!("\"{guard}{}\"", text.replace('"', "\"\""))
    };
    let mut out = String::from(
        "pid,parent,name,user,cpu_percent,memory_bytes,read_bytes_per_s,written_bytes_per_s,status,threads,command,received_bytes_per_s,sent_bytes_per_s,gpu_percent\n",
    );
    for p in processes {
        out += &format!(
            "{},{},{},{},{:.2},{},{},{},{},{},{},{},{},{:.2}\n",
            p.pid,
            p.parent.map(|n| n.to_string()).unwrap_or_default(),
            quote(&p.name),
            quote(&p.user),
            p.cpu,
            p.memory,
            p.read,
            p.written,
            quote(&p.status),
            p.threads,
            quote(&p.command),
            p.received,
            p.sent,
            p.gpu
        );
    }
    out
}

fn status(name: &str, lang: Lang) -> &str {
    match name {
        "Runnable" => lang.t("en cours", "running"),
        "Sleeping" => lang.t("en attente", "sleeping"),
        "Idle" => lang.t("inactif", "idle"),
        "Stopped" => lang.t("suspendu", "stopped"),
        "Zombie" => "zombie",
        other => other,
    }
}

pub fn app_icon(ui: &Ui, center: egui::Pos2, size: f32, app: Option<&App>, color: Color32) {
    if let Some((address, bytes)) = app.and_then(|app| app.icon.as_ref()) {
        let source = ImageSource::Bytes {
            uri: address.clone().into(),
            bytes: Bytes::Shared(bytes.clone()),
        };
        let image = Image::new(source);
        // A file that cannot be read leaves the plain icon.
        if image.load_for_size(ui.ctx(), Vec2::splat(size)).is_ok() {
            image.paint_at(ui, Rect::from_center_size(center, Vec2::splat(size)));
            return;
        }
    }
    Icon::AppWindow.paint(ui, center, size * 0.9, color);
}

struct Vital<'a> {
    name: &'a str,
    color: Color32,
    scale: String,
    figure: String,
    unit: String,
    detail: String,
    lines: Vec<Line<'a>>,
    top: f32,
}

/// A figure and its unit apart: `12,3` and `Gio`.
fn split(text: &str) -> (String, String) {
    let (figure, unit) = text.rsplit_once(' ').unwrap_or((text, ""));
    (figure.to_owned(), unit.to_owned())
}

impl Vigie {
    pub fn processes(&mut self, ui: &mut Ui) {
        // Like Argus, the band and the pane go when the window runs out of room.
        let space = ui.available_size();
        if space.y > 460. && space.x > 640. {
            let (band, _) = ui.allocate_exact_size(vec2(space.x, 128.), Sense::hover());
            self.vitals(ui, band);
            ui.add_space(4.);
        }
        let p = palette(ui);
        let whole = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(whole);
        ui.painter().add(widgets::card(p).paint(whole));
        let mut list = whole.shrink(1.);
        if self.pane && whole.width() > 860. {
            let (left, right) = list.split_left_right_at_x(list.right() - 348.);
            list = left;
            let edge = Stroke::new(1., p.stroke);
            ui.painter().vline(right.left(), right.y_range(), edge);
            let builder = UiBuilder::new().max_rect(right.shrink2(vec2(16., 12.)));
            ui.scope_builder(builder, |ui| self.pane(ui));
        }
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| self.process_list(ui));
    }

    fn vitals(&self, ui: &Ui, band: Rect) {
        let (s, h, lang, p) = (&self.snapshot, &self.history, self.lang, palette(ui));
        let rate = |bytes: u64| format!("{}/s", lang.bytes(bytes));
        let line = |key: &str| Line {
            values: h.get(key),
            dashed: false,
        };
        let highest = |keys: &[&str]| {
            let all = keys.iter().flat_map(|key| h.get(key).iter().copied());
            widgets::ceiling(all.fold(0., f32::max))
        };
        let number = |value: f32| lang.number(value.into(), 0);
        let (used, used_unit) = split(&lang.bytes(s.memory_used));
        let (disk, disk_unit) = split(&rate(s.disk_read + s.disk_written));
        let (network, network_unit) = split(&rate(s.received + s.sent));
        let busiest = s.disks.iter().map(|disk| disk.active).fold(0., f32::max);
        let (disk_top, network_top) = (highest(&["disk"]), highest(&["net"]));
        let mut heat = s
            .cpu_temperature
            .map(|t| format!("   {} °C", number(t)))
            .unwrap_or_default();
        heat.insert_str(0, &self.clock());
        let mut vitals = vec![
            Vital {
                name: "CPU",
                color: p.cpu,
                scale: lang.percent(100., 0),
                figure: number(s.cpu),
                unit: "%".into(),
                detail: heat,
                lines: vec![line("cpu")],
                top: 100.,
            },
            Vital {
                name: self.t("Mémoire", "Memory"),
                color: p.memory,
                scale: lang.bytes(s.memory_total),
                figure: used,
                unit: format!("{used_unit} / {}", lang.bytes(s.memory_total)),
                detail: lang.percent(percent(s.memory_used, s.memory_total), 0),
                lines: vec![line("mem")],
                top: 100.,
            },
            Vital {
                name: self.t("Disque", "Disk"),
                color: p.disk,
                scale: lang.scale(disk_top),
                figure: disk,
                unit: disk_unit,
                detail: format!("{} {}", self.t("Actif", "Active"), lang.percent(busiest, 0)),
                lines: vec![line("disk")],
                top: disk_top,
            },
            Vital {
                name: self.t("Réseau", "Network"),
                color: p.network,
                scale: lang.scale(network_top),
                figure: network,
                unit: network_unit,
                detail: format!(
                    "{} : {}   {} : {}",
                    self.t("R", "R"),
                    rate(s.received),
                    self.t("E", "S"),
                    rate(s.sent)
                ),
                lines: vec![line("net")],
                top: network_top,
            },
        ];
        // No graph of nothing where no card tells its usage.
        if let Some(gpu) = s.busiest_gpu() {
            let heat = gpu.temperature.map(|t| format!("{} °C", number(t)));
            vitals.push(Vital {
                name: "GPU",
                color: p.gpu,
                scale: lang.percent(100., 0),
                figure: number(gpu.usage.unwrap_or(0.)),
                unit: "%".into(),
                detail: heat.unwrap_or_default(),
                lines: vec![line("gpu")],
                top: 100.,
            });
        }
        ui.painter().add(widgets::card(p).paint(band));
        // The first is wider, as in Argus.
        let part = band.width() / (vitals.len() as f32 + 0.3);
        let mut left = band.left();
        for (index, vital) in vitals.iter().enumerate() {
            let width = if index == 0 { part * 1.3 } else { part };
            let cell = Rect::from_min_size(pos2(left, band.top()), vec2(width, band.height()));
            left += width;
            if index > 0 {
                let edge = Stroke::new(1., p.stroke);
                ui.painter().vline(cell.left(), cell.y_range(), edge);
            }
            let inside = cell.shrink2(vec2(16., 0.));
            let graph = Rect::from_min_max(
                pos2(cell.left() + width * 0.24, cell.top() + 21.),
                pos2(cell.right() - 1., cell.bottom() - 10.),
            );
            widgets::plot(ui, graph, &vital.lines, vital.top, vital.color, true);
            let dot = pos2(inside.left() + 3., cell.top() + 21.);
            ui.painter().circle_filled(dot, 3., vital.color);
            let name = Rect::from_min_size(dot + vec2(8., -9.), vec2(inside.width() - 11., 18.));
            let shown = text(
                ui,
                name,
                Align2::LEFT_CENTER,
                vital.name,
                theme::body(),
                p.ink_2,
            );
            let scale = Rect::from_min_size(cell.min + vec2(0., 3.), vec2(width - 16., 16.));
            text(
                ui,
                scale,
                Align2::RIGHT_CENTER,
                &vital.scale,
                theme::small(),
                p.ink_2,
            );
            ui.painter().hline(
                shown.right() + 12.0..=cell.right(),
                graph.top(),
                Stroke::new(1., vital.color.gamma_multiply(0.35)),
            );
            let parts = [
                (vital.figure.as_str(), theme::light(34.), p.ink),
                (" ", theme::body(), p.ink_2),
                (vital.unit.as_str(), FontId::proportional(14.), p.ink_2),
            ];
            run(
                ui,
                pos2(inside.left(), cell.top() + 74.),
                &parts,
                inside.right(),
            );
            let detail = Rect::from_min_size(
                pos2(inside.left(), cell.top() + 75.),
                vec2(inside.width(), 18.),
            );
            text(
                ui,
                detail,
                Align2::LEFT_CENTER,
                &vital.detail,
                theme::small(),
                p.ink_2,
            );
        }
    }

    pub fn export_processes(&mut self) {
        let text = csv(&self.snapshot.processes);
        self.export("processus", "csv", &text);
    }

    fn process_list(&mut self, ui: &mut Ui) {
        let (lang, p) = (self.lang, palette(ui));
        let s = &self.snapshot;
        let columns = [
            column(self.t("Nom", "Name"), 0., false),
            column("PID", 68., true),
            column(self.t("Utilisateur", "User"), 84., false),
            column("CPU", 66., true),
            column(self.t("Mémoire", "Memory"), 88., true),
            column(self.t("Lecture", "Disk read"), 92., true),
            column(self.t("Écriture", "Disk write"), 92., true),
            column(self.t("Réseau", "Network"), 92., true),
            column("GPU", 60., true),
        ];
        let rate = |bytes: u64| match bytes {
            0 => "0".to_owned(),
            _ => format!("{}/s", lang.bytes(bytes)),
        };
        let whole = |value: f32| lang.percent(value, 0);
        let totals = [
            format!("{} {}", s.processes.len(), self.t("processus", "processes")),
            String::new(),
            String::new(),
            whole(s.cpu),
            whole(percent(s.memory_used, s.memory_total)),
            rate(s.disk_read),
            rate(s.disk_written),
            rate(s.received + s.sent),
            s.busiest_gpu()
                .map_or("–".to_owned(), |gpu| whole(gpu.usage.unwrap_or(0.))),
        ];
        let list = List {
            all: &s.processes,
            apps: &self.apps,
            user: &s.user,
            search: &self.search,
            sort: self.sorts[0],
            flipped: &self.flipped,
        };
        let rows = list.rows(self.view);
        let chosen = self.process;
        let mut fold = None;
        let figures = |row: &Row| {
            let sums = row.sums;
            let part = |value: f32| lang.percent(value, usize::from((0.05..10.).contains(&value)));
            [
                (
                    part(sums.cpu),
                    theme::heat(Heat::Percent, sums.cpu.into()),
                    sums.cpu >= 0.05,
                ),
                (
                    lang.bytes(sums.memory),
                    theme::heat(Heat::Memory, sums.memory as f64),
                    sums.memory > 0,
                ),
                (
                    rate(sums.read),
                    theme::heat(Heat::Rate, sums.read as f64),
                    sums.read > 0,
                ),
                (
                    rate(sums.written),
                    theme::heat(Heat::Rate, sums.written as f64),
                    sums.written > 0,
                ),
                (
                    rate(sums.network),
                    theme::heat(Heat::Rate, sums.network as f64),
                    sums.network > 0,
                ),
                (
                    part(sums.gpu),
                    theme::heat(Heat::Percent, sums.gpu.into()),
                    sums.gpu >= 0.05,
                ),
            ]
        };
        let clicked = table::show(
            ui,
            "processes",
            &columns,
            &totals,
            &mut self.sorts[0],
            rows.len(),
            |row| {
                let row = &rows[row];
                row.category.is_none() && chosen == Some((row.first.pid, row.first.started))
            },
            |row| {
                let row = &rows[row];
                let name = row.category.map_or(row.name, |c| c.name(lang));
                let texts = figures(row).map(|(text, ..)| text).join(", ");
                format!("{name}, {}, {texts}", row.count)
            },
            |ui, index, cells| {
                let row = &rows[index];
                let y = cells[0].center().y;
                let left = cells[0].left();
                let indent = row.depth.min(12) as f32 * 18.;
                if let Some(category) = row.category {
                    let color = category.color(p);
                    let line = cells.iter().fold(cells[0], |a, b| a.union(*b));
                    let strong = [color.gamma_multiply(0.14), color.gamma_multiply(0.05)];
                    ui.painter().add(egui::Shape::gradient_rect(
                        line,
                        egui::Direction::LeftToRight,
                        strong,
                    ));
                    let mark = Rect::from_center_size(pos2(left + 36., y), Vec2::splat(8.));
                    ui.painter().rect_filled(mark, 2., color);
                }
                if let Some(key) = &row.key {
                    let center = pos2(left + 14. + indent, y);
                    let area = Rect::from_center_size(center, Vec2::splat(24.));
                    let response = ui.interact(area, ui.scope_id().with(key), Sense::click());
                    response.widget_info(|| {
                        let name = lang.t("Déplier", "Expand");
                        egui::WidgetInfo::selected(egui::Role::Button, true, row.open, name)
                    });
                    if response.hovered() || response.has_focus() {
                        ui.painter().rect_filled(area, 4., p.hover_strong);
                    }
                    let icon = if row.open {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronRight
                    };
                    icon.paint(ui, center, 13., p.ink_2);
                    if response.clicked() {
                        fold = Some(key.clone());
                    }
                }
                let app = app_of(row.first, list.apps);
                let mut place = cells[0].with_min_x(left + 48. + indent);
                if let Some(category) = row.category {
                    let font = FontId::proportional(14.);
                    let name = text(
                        ui,
                        place,
                        Align2::LEFT_CENTER,
                        category.name(lang),
                        font,
                        p.ink,
                    );
                    let at = pos2(name.right() + 8., y);
                    badge(ui, at, &row.count.to_string(), category.color(p), true);
                } else {
                    app_icon(ui, pos2(left + 36. + indent, y), 16., app, p.ink_2);
                    place.min.x += 4.;
                    let name = text(
                        ui,
                        place,
                        Align2::LEFT_CENTER,
                        row.name,
                        theme::body(),
                        p.ink,
                    );
                    let mut x = name.right() + 8.;
                    if row.count > 1 && place.right() - x > 40. {
                        x = badge(ui, pos2(x, y), &row.count.to_string(), p.ink_2, true) + 8.;
                    }
                    let state = match row.first.status.as_str() {
                        "Stopped" | "Zombie" if row.count == 1 => {
                            Some(status(&row.first.status, lang))
                        }
                        _ => None,
                    };
                    if let Some(state) = state.filter(|_| place.right() - x > 80.) {
                        x = badge(ui, pos2(x, y), state, p.ink_2, false) + 8.;
                    }
                    if row.name != row.first.name && place.right() - x > 30. {
                        let rest = place.with_min_x(x);
                        let name = &row.first.name;
                        text(ui, rest, Align2::LEFT_CENTER, name, theme::body(), p.ink_3);
                    }
                    if row.count == 1 {
                        let pid = row.first.pid.to_string();
                        table::put(ui, cells[1], &pid, true, theme::body(), p.ink_3);
                    }
                    table::put(ui, cells[2], &row.first.user, false, theme::body(), p.ink_3);
                }
                for (cell, (value, heat, live)) in cells[3..].iter().zip(figures(row)) {
                    let quiet = row.category.is_some() || !live;
                    if heat > 0. && row.category.is_none() {
                        ui.painter()
                            .rect_filled(*cell, 0., p.heat.gamma_multiply(heat));
                    }
                    let color = if quiet { p.ink_3 } else { p.ink };
                    table::put(ui, *cell, &value, true, theme::body(), color);
                }
            },
        );
        let clicked = clicked.map(|index| {
            let row = &rows[index];
            (
                row.category.and(row.key.clone()),
                (row.first.pid, row.first.started),
            )
        });
        match clicked {
            Some((Some(key), _)) => fold = Some(key),
            Some((None, key)) => self.process = (self.process != Some(key)).then_some(key),
            None => {}
        }
        if let Some(key) = fold
            && !self.flipped.remove(&key)
        {
            self.flipped.insert(key);
        }
    }

    // ---- Details pane -----------------------------------------------------------

    fn pane(&mut self, ui: &mut Ui) {
        let selected = self.process.and_then(|(pid, started)| {
            let mut all = self.snapshot.processes.iter();
            all.find(|p| p.pid == pid && p.started == started).cloned()
        });
        let id = selected.as_ref().map_or(0, |process| process.pid);
        ScrollArea::vertical()
            .id_salt(("pane", id))
            .auto_shrink(false)
            .show(ui, |ui| match &selected {
                Some(process) => self.process_details(ui, process),
                None => self.this_computer(ui),
            });
    }

    fn this_computer(&self, ui: &mut Ui) {
        let p = palette(ui);
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.), Sense::hover());
        Icon::Monitor.paint(ui, head.left_center() + vec2(16., 0.), 30., p.ink);
        let title = head.with_min_x(head.left() + 44.);
        let name = self.t("Ce PC", "This PC");
        text(
            ui,
            title,
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(18.),
            p.ink,
        );
        ui.add_space(6.);
        Frame::new()
            .stroke(Stroke::new(1., p.stroke))
            .corner_radius(6)
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (icon, _) = ui.allocate_exact_size(Vec2::splat(16.), Sense::hover());
                    Icon::Lightbulb.paint(ui, icon.center(), 14., p.accent);
                    ui.label(RichText::new(self.t("Astuce", "Tip")).color(p.ink));
                });
                ui.add(egui::Label::new(RichText::new(self.t(
                    "Sélectionnez un processus pour voir ses détails. Sélectionnez-le de nouveau pour revenir ici.",
                    "Select a process to see its details. Select it again to come back here.",
                )).color(p.ink_2)).wrap());
            });
        ui.add_space(8.);
        for section in &self.specs {
            let (icon, color) = match section.part {
                Part::System => (Icon::Info, p.accent),
                Part::Computer => (Icon::Monitor, p.system),
                Part::Processor => (Icon::Cpu, p.cpu),
                Part::Memory => (Icon::MemoryStick, p.memory),
                Part::Graphics => (Icon::Gpu, p.gpu),
                Part::Storage => (Icon::HardDrive, p.disk),
                Part::Network => (Icon::Network, p.network),
                Part::Battery => (Icon::Battery, p.battery),
            };
            // Devices of one kind have a card each; other sections have one.
            let single = matches!(section.part, Part::Graphics | Part::Storage | Part::Network);
            if single {
                let volume = self.t("Volume", "Volume");
                for (name, value) in section.rows.iter().filter(|(name, _)| *name != volume) {
                    let (strong, rest) = value.split_once(" · ").unwrap_or((value, ""));
                    device(ui, icon, color, name, strong, rest);
                }
            } else if let Some(((_, strong), rest)) = section.rows.split_first() {
                let rest: Vec<_> = rest
                    .iter()
                    .map(|(name, value)| format!("{name} {value}"))
                    .collect();
                device(ui, icon, color, section.title, strong, &rest.join(" · "));
            }
        }
    }

    fn process_details(&mut self, ui: &mut Ui, process: &Process) {
        let (lang, p) = (self.lang, palette(ui));
        let app = app_of(process, &self.apps);
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.), Sense::hover());
        app_icon(ui, head.left_center() + vec2(16., 0.), 32., app, p.ink_2);
        let (above, below) = head
            .with_min_x(head.left() + 44.)
            .split_top_bottom_at_y(head.top() + 25.);
        let name = app.map_or(process.name.as_str(), |app| &app.name);
        text(
            ui,
            above,
            Align2::LEFT_BOTTOM,
            name,
            FontId::proportional(17.),
            p.ink,
        );
        let line = format!("{} · PID {}", process.name, process.pid);
        text(ui, below, Align2::LEFT_TOP, &line, theme::small(), p.ink_2);
        ui.add_space(8.);

        let signal = |signal| Job::Signal {
            pid: process.pid,
            started: process.started,
            signal,
        };
        let wide = vec2((ui.available_width() - 8.) / 2., 32.);
        let end = self.t("Terminer", "End");
        let force = self.t("Forcer l’arrêt", "Force stop");
        ui.horizontal(|ui| {
            let button = Button::new(RichText::new(end).color(p.on_accent))
                .fill(p.accent)
                .min_size(wide);
            if ui.add(button).clicked() {
                let warning = self.t(
                    "Les données non enregistrées peuvent être perdues.",
                    "Unsaved data may be lost.",
                );
                self.question = Some(Question {
                    text: format!("{end} {} ({}) ? {warning}", process.name, process.pid),
                    yes: end,
                    job: signal(Signal::Term),
                });
            }
            if ui
                .add(Button::new(RichText::new(force).color(p.danger)).min_size(wide))
                .clicked()
            {
                let verb = self.t("Forcer l’arrêt de", "Force stop");
                let warning = self.t(
                    "Le processus ne pourra rien enregistrer.",
                    "The process cannot save anything first.",
                );
                self.question = Some(Question {
                    text: format!("{verb} {} ({}) ? {warning}", process.name, process.pid),
                    yes: force,
                    job: signal(Signal::Kill),
                });
            }
        });
        ui.horizontal(|ui| {
            for (name, which) in [
                (self.t("Suspendre", "Suspend"), Signal::Stop),
                (self.t("Reprendre", "Resume"), Signal::Continue),
            ] {
                if ui.add(Button::new(name).min_size(wide)).clicked() {
                    self.send(signal(which));
                }
            }
        });
        let command = if process.command.is_empty() {
            &process.exe
        } else {
            &process.command
        };
        let priorities = [
            (-5, self.t("Haute (−5)", "High (−5)")),
            (0, self.t("Normale (0)", "Normal (0)")),
            (10, self.t("Basse (10)", "Low (10)")),
            (19, self.t("Très basse (19)", "Lowest (19)")),
        ];
        let nice = linux::nice(process.pid);
        ui.add_space(4.);
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.t("Priorité", "Priority")).color(p.ink_2));
            let known = priorities.iter().find(|(value, _)| nice == Some(*value));
            let shown = known.map(|(_, name)| (*name).to_owned());
            let shown = shown.or_else(|| nice.map(|n| format!("nice {n}")));
            combo("nice")
                .width(ui.available_width())
                .selected_text(shown.unwrap_or_else(|| "–".to_owned()))
                .show_ui(ui, |ui| {
                    for (value, name) in priorities {
                        if ui.selectable_label(nice == Some(value), name).clicked() {
                            self.send(Job::Renice {
                                pid: process.pid,
                                started: process.started,
                                nice: value,
                            });
                        }
                    }
                });
        });
        ui.add_space(8.);
        ui.separator();
        let rate = |bytes: u64| format!("{}/s", lang.bytes(bytes));
        let parent = process.parent.map_or("–".into(), |pid| {
            let mut all = self.snapshot.processes.iter();
            let found = all.find(|p| p.pid == pid);
            found.map_or_else(|| pid.to_string(), |p| format!("{} ({pid})", p.name))
        });
        ui.spacing_mut().item_spacing.y = 0.;
        for (name, value) in [
            (
                self.t("État", "State"),
                status(&process.status, lang).to_owned(),
            ),
            (self.t("Utilisateur", "User"), process.user.clone()),
            (self.t("Parent", "Parent"), parent),
            ("CPU", lang.percent(process.cpu, 1)),
            (self.t("Mémoire", "Memory"), lang.bytes(process.memory)),
            (self.t("Lecture", "Disk read"), rate(process.read)),
            (self.t("Écriture", "Disk write"), rate(process.written)),
            (self.t("Réception", "Receive"), rate(process.received)),
            (self.t("Envoi", "Send"), rate(process.sent)),
            ("GPU", lang.percent(process.gpu, 1)),
            ("Threads", process.threads.to_string()),
            (
                self.t("Actif depuis", "Running for"),
                lang.duration(process.run_time),
            ),
            (self.t("Programme", "Program"), process.exe.clone()),
        ] {
            fact(ui, name, &value);
        }
        ui.add_space(8.);
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.t("Commande", "Command")).color(p.ink_2));
            let copy = self.t("Copier la commande", "Copy command");
            if icon_button(ui, Icon::Copy, copy, false).clicked() {
                ui.ctx().copy_text(command.clone());
            }
        });
        ui.add_space(4.);
        // A browser's command may take pages: its start is enough to see.
        let mut shown: String = command.chars().take(600).collect();
        if shown.len() < command.len() {
            shown.push('…');
        }
        let shown = RichText::new(shown).font(theme::mono()).color(p.ink_2);
        ui.add(egui::Label::new(shown).wrap().selectable(true));
    }
}

/// A piece of hardware in the pane: a tinted icon, its kind, name and figures.
fn device(ui: &mut Ui, icon: Icon, color: Color32, kind: &str, name: &str, rest: &str) {
    let p = palette(ui);
    ui.horizontal_top(|ui| {
        let (tile, _) = ui.allocate_exact_size(Vec2::splat(32.), Sense::hover());
        ui.painter()
            .rect_filled(tile, 6., color.gamma_multiply(0.2));
        icon.paint(ui, tile.center(), 16., color);
        ui.add_space(4.);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            let small = |text: &str| RichText::new(text).font(theme::small()).color(p.ink_2);
            ui.label(small(kind));
            let name = RichText::new(name).font(theme::semibold(13.));
            ui.add(egui::Label::new(name.color(p.ink)).wrap());
            if !rest.is_empty() {
                ui.add(egui::Label::new(small(rest)).wrap());
            }
        });
    });
    ui.add_space(12.);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, name: &str, cpu: f32) -> Process {
        Process {
            pid,
            name: name.into(),
            user: "me".into(),
            cpu,
            memory: 10,
            started: u64::from(pid),
            ..Default::default()
        }
    }

    fn shown(
        all: &[Process],
        view: View,
        search: &str,
        flipped: &[&str],
    ) -> Vec<(u32, usize, usize)> {
        let web = App {
            name: "Web".into(),
            icon: None,
        };
        let flipped = flipped.iter().map(|key| (*key).to_owned()).collect();
        let list = List {
            all,
            apps: &HashMap::from([("web".to_owned(), web)]),
            user: "me",
            search,
            sort: Sort {
                column: 3,
                descending: true,
            },
            flipped: &flipped,
        };
        let rows = list.rows(view);
        let rows = rows.iter().map(|row| match row.category {
            Some(category) => (0, category as usize, row.count),
            None => (row.first.pid, row.count, row.depth),
        });
        rows.collect()
    }

    #[test]
    fn rows_are_searched_grouped_and_sorted() {
        let mut other = process(4, "init", 0.);
        other.user = "root".into();
        let all = [
            process(3, "web", 1.),
            process(1, "web", 2.),
            process(2, "Shell", 2.5),
            other,
        ];
        let list = |search| shown(&all, View::List, search, &[]);
        assert_eq!(list(""), [(2, 1, 0), (1, 1, 0), (3, 1, 0), (4, 1, 0)]);
        assert_eq!(list("shell"), [(2, 1, 0)]);
        assert_eq!(list("3"), [(3, 1, 0)]);
        let grouped = |flipped: &[&str]| shown(&all, View::Categories, "", flipped);
        let folded = [
            (0, 0, 1),
            (1, 2, 0),
            (0, 1, 1),
            (2, 1, 0),
            (0, 2, 1),
            (4, 1, 0),
        ];
        assert_eq!(grouped(&[]), folded);
        let opened = grouped(&["Apps/Web", "Background", "System"]);
        assert_eq!(
            opened,
            [
                (0, 0, 1),
                (1, 2, 0),
                (1, 1, 1),
                (3, 1, 1),
                (0, 1, 1),
                (0, 2, 1)
            ]
        );
    }

    #[test]
    fn the_tree_puts_children_under_their_parent() {
        let mut all = [
            process(1, "init", 0.),
            process(2, "a", 1.),
            process(3, "b", 2.),
            process(4, "c", 0.),
        ];
        all[1].parent = Some(1);
        all[2].parent = Some(1);
        all[3].parent = Some(3);
        let tree = |flipped: &[&str]| shown(&all, View::Tree, "", flipped);
        assert_eq!(tree(&[]), [(1, 1, 0), (3, 1, 1), (4, 1, 2), (2, 1, 1)]);
        assert_eq!(tree(&["1@1"]), [(1, 1, 0)]);
    }

    #[test]
    fn exported_fields_are_quoted_and_run_no_formula() {
        let mut one = process(1, "a\"b", 0.);
        one.command = "=cmd()".into();
        let text = csv(&[one]);
        let line = text.lines().nth(1).unwrap();
        assert!(line.contains("\"a\"\"b\""), "{line}");
        assert!(line.contains(",\"'=cmd()\",0,0,0.00"), "{line}");
    }
}
