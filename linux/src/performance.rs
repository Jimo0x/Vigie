//! The Performance page: a rail of devices, and the one chosen in full.

use crate::app::{Vigie, percent};
use crate::specs::{Part, adapter};
use crate::theme::{self, palette};
use crate::widgets::{self, Icon, Line, ceiling, fact, metric, plot, plot_frame, rail_item, text};
use eframe::egui::{
    Align2, Color32, FontId, Rect, RichText, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2,
};

struct Curve {
    key: String,
    name: &'static str,
    dashed: bool,
}

struct Device {
    key: String,
    title: String,
    model: String,
    line: String,
    color: Color32,
    /// What the graph measures.
    measure: &'static str,
    curves: Vec<Curve>,
    /// The top of the graph and its words; None for a rate, which finds its own.
    percent: bool,
    metrics: Vec<(&'static str, String)>,
    facts: Vec<(&'static str, String)>,
}

fn curve(key: impl Into<String>, name: &'static str, dashed: bool) -> Curve {
    Curve {
        key: key.into(),
        name,
        dashed,
    }
}

impl Vigie {
    fn facts(&self, part: Part) -> Vec<(&'static str, String)> {
        let mut sections = self.specs.iter();
        let section = sections.find(|section| section.part == part);
        section.map(|s| s.rows.clone()).unwrap_or_default()
    }

    fn devices(&self, ui: &Ui) -> Vec<Device> {
        let (s, lang, p) = (&self.snapshot, self.lang, palette(ui));
        let whole = |value: f32| lang.percent(value, 0);
        let degrees = |value: f32| format!("{} °C", lang.number(value.into(), 0));
        let rate = |bytes: u64| format!("{}/s", lang.bytes(bytes));
        let usage = self.t("% d’utilisation", "% Utilization");

        let mut facts = self.facts(Part::Processor);
        let model = facts.first().map(|(_, model)| model.clone());
        facts.drain(..facts.len().min(1));
        let threads: usize = s.processes.iter().map(|process| process.threads).sum();
        let mut metrics = vec![(self.t("Utilisation", "Utilization"), whole(s.cpu))];
        if s.cpu_mhz > 0 {
            metrics.push((self.t("Vitesse", "Speed"), self.clock()));
        }
        if let Some(t) = s.cpu_temperature {
            metrics.push((self.t("Température", "Temperature"), degrees(t)));
        }
        metrics.extend([
            (
                self.t("Processus", "Processes"),
                s.processes.len().to_string(),
            ),
            ("Threads", threads.to_string()),
            (
                self.t("Charge (1 min)", "Load (1 min)"),
                lang.number(s.load[0], 2),
            ),
            (
                self.t("Charge (15 min)", "Load (15 min)"),
                lang.number(s.load[2], 2),
            ),
            (self.t("Actif depuis", "Up time"), lang.duration(s.uptime)),
        ]);
        let mut devices = vec![Device {
            key: "cpu".into(),
            title: "CPU".into(),
            model: model.unwrap_or_default(),
            line: format!("{} {}", whole(s.cpu), self.clock()),
            color: p.cpu,
            measure: usage,
            curves: vec![curve("cpu", self.t("Total", "Total"), false)],
            percent: true,
            metrics,
            facts,
        }];

        let used = percent(s.memory_used, s.memory_total);
        let mut curves = vec![curve("mem", self.t("Mémoire", "Memory"), false)];
        if s.swap_total > 0 {
            curves.push(curve("swap", "Swap", true));
        }
        devices.push(Device {
            key: "mem".into(),
            title: self.t("Mémoire", "Memory").into(),
            model: lang.bytes(s.memory_total),
            line: format!("{} ({})", lang.bytes(s.memory_used), whole(used)),
            color: p.memory,
            measure: self.t("% de mémoire utilisée", "% Memory used"),
            curves,
            percent: true,
            metrics: vec![
                (self.t("Utilisée", "In use"), lang.bytes(s.memory_used)),
                (
                    self.t("Disponible", "Available"),
                    lang.bytes(s.memory_total.saturating_sub(s.memory_used)),
                ),
                (self.t("En cache", "Cached"), lang.bytes(s.cached)),
                (self.t("Swap utilisé", "Swap used"), lang.bytes(s.swap_used)),
            ],
            facts: self.facts(Part::Memory),
        });

        for (index, disk) in s.disks.iter().enumerate() {
            devices.push(Device {
                key: format!("disk:{}", disk.name),
                title: format!("{} {index} ({})", self.t("Disque", "Disk"), disk.name),
                model: disk.model.clone(),
                line: format!("{} {}", disk.kind, whole(disk.active)),
                color: p.disk,
                measure: self.t("Débit", "Transfer rate"),
                curves: vec![
                    curve(
                        format!("disk-read:{}", disk.name),
                        self.t("Lecture", "Read"),
                        false,
                    ),
                    curve(
                        format!("disk-write:{}", disk.name),
                        self.t("Écriture", "Write"),
                        true,
                    ),
                ],
                percent: false,
                metrics: vec![
                    (self.t("Temps actif", "Active time"), whole(disk.active)),
                    (self.t("Lecture", "Read speed"), rate(disk.read)),
                    (self.t("Écriture", "Write speed"), rate(disk.written)),
                ],
                facts: vec![
                    (self.t("Capacité", "Capacity"), lang.bytes(disk.size)),
                    (self.t("Type", "Type"), disk.kind.to_owned()),
                ],
            });
        }

        for network in &s.networks {
            let (received, sent) = (rate(network.received), rate(network.sent));
            devices.push(Device {
                key: format!("net:{}", network.name),
                title: adapter(&network.name, lang).into(),
                model: network.model.clone(),
                line: format!(
                    "{} {received} {} {sent}",
                    self.t("R :", "R:"),
                    self.t("E :", "S:")
                ),
                color: p.network,
                measure: self.t("Débit", "Throughput"),
                curves: vec![
                    curve(
                        format!("received:{}", network.name),
                        self.t("Réception", "Receive"),
                        false,
                    ),
                    curve(
                        format!("sent:{}", network.name),
                        self.t("Envoi", "Send"),
                        true,
                    ),
                ],
                percent: false,
                metrics: vec![
                    (self.t("Réception", "Receive"), received),
                    (self.t("Envoi", "Send"), sent),
                ],
                facts: vec![(self.t("Interface", "Interface"), network.name.clone())],
            });
        }

        for (index, gpu) in s.gpus.iter().enumerate() {
            let mut metrics = Vec::new();
            if let Some(value) = gpu.usage {
                metrics.push((self.t("Utilisation", "Utilization"), whole(value)));
            }
            if let Some(t) = gpu.temperature {
                metrics.push((self.t("Température", "Temperature"), degrees(t)));
            }
            if let Some(used) = gpu.memory_used {
                metrics.push((self.t("Mémoire utilisée", "Memory used"), lang.bytes(used)));
            }
            if let Some(total) = gpu.memory_total {
                metrics.push((self.t("Mémoire totale", "Total memory"), lang.bytes(total)));
            }
            let line: Vec<_> = if gpu.asleep {
                vec![self.t("En veille", "Asleep").to_owned()]
            } else if metrics.is_empty() {
                vec![
                    self.t("Aucune mesure publiée", "No reading published")
                        .to_owned(),
                ]
            } else {
                let short = metrics.iter().take(2);
                short.map(|(_, value)| value.clone()).collect()
            };
            devices.push(Device {
                key: format!("gpu:{index}"),
                title: format!("GPU {index}"),
                model: gpu.name.clone(),
                line: line.join("  "),
                color: p.gpu,
                measure: usage,
                curves: vec![curve(format!("gpu:{index}"), "GPU", false)],
                percent: true,
                metrics,
                facts: Vec::new(),
            });
        }

        if let Some(battery) = &s.battery {
            let status = match battery.status.as_str() {
                "Charging" => self.t("En charge", "Charging"),
                "Discharging" => self.t("Sur batterie", "Discharging"),
                "Full" => self.t("Pleine", "Full"),
                "Not charging" => self.t("Branchée, sans charge", "Plugged in, not charging"),
                other => other,
            };
            devices.push(Device {
                key: "battery".into(),
                title: self.t("Batterie", "Battery").into(),
                model: status.to_owned(),
                line: whole(battery.percent),
                color: p.battery,
                measure: self.t("% de charge", "% Charge"),
                curves: vec![curve("battery", self.t("Charge", "Charge"), false)],
                percent: true,
                metrics: vec![(self.t("Charge", "Charge"), whole(battery.percent))],
                facts: self.facts(Part::Battery),
            });
        }
        devices
    }

    fn lines(&self, device: &Device) -> (Vec<Line<'_>>, f32) {
        let lines: Vec<_> = device
            .curves
            .iter()
            .map(|curve| Line {
                values: self.history.get(&curve.key),
                dashed: curve.dashed,
            })
            .collect();
        let top = if device.percent {
            100.
        } else {
            let all = lines.iter().flat_map(|line| line.values.iter().copied());
            ceiling(all.fold(0., f32::max))
        };
        (lines, top)
    }

    pub fn performance(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        let devices = self.devices(ui);
        let whole = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(whole);
        // A narrow window gives the rail's graphs up first.
        let slim = whole.width() < 760.;
        let split = whole.left() + if slim { 150. } else { 248. };
        let (rail, main) = whole.split_left_right_at_x(split);

        ui.scope_builder(UiBuilder::new().max_rect(rail), |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                for device in &devices {
                    let on = device.key == self.device;
                    let (rect, response) = rail_item(ui, 70., on, &device.title);
                    if response.clicked() {
                        self.device.clone_from(&device.key);
                    }
                    let mut words = rect.shrink2(vec2(13., 9.));
                    if !slim {
                        let small = Rect::from_min_max(
                            pos2(rect.right() - 88., rect.top() + 14.),
                            pos2(rect.right() - 11., rect.bottom() - 14.),
                        );
                        words.max.x = small.left() - 8.;
                        let (lines, top) = self.lines(device);
                        plot(ui, small.shrink(1.), &lines, top, device.color, false);
                        plot_frame(ui, small, device.color, 1, 1);
                    }
                    let size = words.height() / 3.;
                    for (index, (words_, font, color)) in [
                        (&device.title, theme::semibold(13.), p.ink),
                        (&device.model, theme::small(), p.ink_2),
                        (&device.line, theme::small(), p.ink_2),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let top = words.top() + size * index as f32;
                        let row =
                            Rect::from_min_size(pos2(words.left(), top), vec2(words.width(), size));
                        text(ui, row, Align2::LEFT_CENTER, words_, font, color);
                    }
                }
            });
        });

        let main = main.with_min_x(main.left() + 16.);
        ui.painter().add(widgets::card(p).paint(main));
        // A device that has gone gives its place to the first.
        let chosen = devices.iter().find(|device| device.key == self.device);
        let Some(device) = chosen.or(devices.first()) else {
            return;
        };
        ui.scope_builder(
            UiBuilder::new().max_rect(main.shrink2(vec2(20., 14.))),
            |ui| {
                ScrollArea::vertical()
                    .id_salt(&device.key)
                    .auto_shrink(false)
                    .show(ui, |ui| self.device(ui, device));
            },
        );
    }

    fn device(&mut self, ui: &mut Ui, device: &Device) {
        let (p, is_cpu) = (palette(ui), device.key == "cpu");
        ui.horizontal(|ui| {
            ui.set_height(36.);
            ui.label(
                RichText::new(&device.title)
                    .font(FontId::proportional(26.))
                    .color(p.ink),
            );
            if is_cpu {
                ui.add_space(6.);
                let choices = [
                    (false, None, self.t("Vue d’ensemble", "Overview")),
                    (true, None, self.t("Détails", "Details")),
                ];
                widgets::segmented(ui, &mut self.by_core, &choices);
            }
            let rest = ui.available_rect_before_wrap();
            text(
                ui,
                rest,
                Align2::RIGHT_CENTER,
                &device.model,
                FontId::proportional(15.),
                p.ink_2,
            );
        });
        ui.add_space(8.);
        if is_cpu && self.by_core {
            self.cores(ui);
            return;
        }
        let (lines, top) = self.lines(device);
        let scale = if device.percent {
            self.lang.percent(100., 0)
        } else {
            self.lang.scale(top)
        };
        let caption = |ui: &mut Ui, left: &str, right: &str| {
            let size = vec2(ui.available_width(), 18.);
            let (row, _) = ui.allocate_exact_size(size, Sense::hover());
            text(ui, row, Align2::LEFT_CENTER, left, theme::small(), p.ink_2);
            text(
                ui,
                row,
                Align2::RIGHT_CENTER,
                right,
                theme::small(),
                p.ink_2,
            );
        };
        caption(ui, device.measure, &scale);
        let high = (ui.ctx().content_rect().height() * 0.26).clamp(168., 360.);
        let (graph, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::hover());
        response.widget_info(|| {
            let name = format!("{} {}", device.title, device.line);
            eframe::egui::WidgetInfo::labeled(eframe::egui::Role::Image, true, name)
        });
        if lines[0].values.is_empty() {
            let none = self.t(
                "Le pilote ne publie pas cette mesure.",
                "The driver does not publish this reading.",
            );
            text(
                ui,
                graph,
                Align2::CENTER_CENTER,
                none,
                theme::body(),
                p.ink_2,
            );
        }
        plot(ui, graph.shrink(1.), &lines, top, device.color, false);
        plot_frame(ui, graph, device.color, 4, 6);
        let span = self.settings.interval_ms as f64 / 1000. * widgets::HISTORY as f64;
        let span = format!(
            "{} {}",
            self.lang.number(span, 0),
            self.t("secondes", "seconds")
        );
        caption(ui, &span, "0");
        if device.curves.len() > 1 {
            ui.horizontal(|ui| {
                for curve in &device.curves {
                    let (mark, _) = ui.allocate_exact_size(vec2(14., 14.), Sense::hover());
                    let stroke = Stroke::new(1.5, device.color);
                    let ends = [mark.left_center(), mark.right_center()];
                    if curve.dashed {
                        let dashes = eframe::egui::Shape::dashed_line(&ends, stroke, 4., 3.);
                        ui.painter().extend(dashes);
                    } else {
                        ui.painter().line_segment(ends, stroke);
                    }
                    ui.label(
                        RichText::new(curve.name)
                            .font(theme::small())
                            .color(p.ink_2),
                    );
                    ui.add_space(8.);
                }
            });
        }
        ui.add_space(14.);

        // The figures in three columns, the fixed facts beside them where there is room.
        let width = ui.available_width();
        let beside = width > 700. && !device.facts.is_empty();
        let part = if beside { width * 0.58 } else { width };
        let columns = ((part / 150.) as usize).clamp(1, if beside { 3 } else { 5 });
        let rows = device.metrics.len().div_ceil(columns);
        let (place, _) = ui.allocate_exact_size(vec2(width, rows as f32 * 58.), Sense::hover());
        for (index, (name, value)) in device.metrics.iter().enumerate() {
            let size = vec2(part / columns as f32, 58.);
            let at = vec2(
                (index % columns) as f32 * size.x,
                (index / columns) as f32 * size.y,
            );
            let cell = Rect::from_min_size(place.min + at, size - vec2(8., 0.));
            // `5 j 14 h` is no figure with a unit.
            let (value, unit) = match value.rsplit_once(' ') {
                Some((figure, unit)) if !figure.contains(' ') => (figure, unit),
                None if value.ends_with('%') => (value.trim_end_matches('%'), "%"),
                _ => (value.as_str(), ""),
            };
            metric(ui, cell, name, value, unit);
        }
        let facts = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            for (name, value) in &device.facts {
                fact(ui, name, value);
            }
        };
        if beside {
            let side = Rect::from_min_max(
                pos2(place.left() + part + 8., place.top()),
                pos2(place.right(), place.top() + device.facts.len() as f32 * 24.),
            );
            ui.scope_builder(UiBuilder::new().max_rect(side), facts);
        } else {
            facts(ui);
        }
    }

    fn cores(&self, ui: &mut Ui) {
        let (s, lang, p) = (&self.snapshot, self.lang, palette(ui));
        ui.label(RichText::new(self.t("Cœurs logiques", "Logical processors")).color(p.ink_2));
        const GAP: f32 = 6.;
        let width = ui.available_width();
        let columns = ((width / 156.) as usize).clamp(1, 8);
        let size = vec2((width - GAP * (columns - 1) as f32) / columns as f32, 80.);
        let rows = s.cores.len().div_ceil(columns);
        let whole = vec2(width, rows as f32 * (size.y + GAP));
        let (place, _) = ui.allocate_exact_size(whole, Sense::hover());
        for (index, usage) in s.cores.iter().enumerate() {
            let at = vec2(
                (index % columns) as f32 * (size.x + GAP),
                (index / columns) as f32 * (size.y + GAP),
            );
            let tile = Rect::from_min_size(place.min + at, size);
            ui.painter().rect_filled(tile, 4., p.layer);
            let line = Line {
                values: self.history.get(&format!("core:{index}")),
                dashed: false,
            };
            let graph = tile.with_min_y(tile.top() + 22.).shrink(1.);
            plot(ui, graph, &[line], 100., p.cpu, false);
            plot_frame(ui, tile, p.cpu, 1, 1);
            let head = Rect::from_min_size(tile.min + vec2(8., 2.), vec2(size.x - 16., 20.));
            let name = index.to_string();
            text(
                ui,
                head,
                Align2::LEFT_CENTER,
                &name,
                theme::small(),
                p.ink_2,
            );
            let value = lang.percent(*usage, 0);
            text(
                ui,
                head,
                Align2::RIGHT_CENTER,
                &value,
                theme::small(),
                p.ink,
            );
        }
        if s.temperatures.is_empty() {
            return;
        }
        ui.add_space(8.);
        ui.horizontal(|ui| {
            let (icon, _) = ui.allocate_exact_size(vec2(16., 16.), Sense::hover());
            Icon::Thermometer.paint(ui, icon.center(), 15., p.temperature);
            ui.label(RichText::new(self.t("Températures", "Temperatures")).color(p.ink_2));
        });
        ui.columns(if width > 620. { 2 } else { 1 }, |ui| {
            let count = ui.len();
            for (index, (label, value)) in s.temperatures.iter().enumerate() {
                let ui = &mut ui[index % count];
                ui.spacing_mut().item_spacing.y = 0.;
                fact(
                    ui,
                    label,
                    &format!("{} °C", lang.number((*value).into(), 0)),
                );
            }
        });
    }
}
