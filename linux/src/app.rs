//! The window.

use crate::i18n::Lang;
use crate::linux::{self, Connection, Service, ServiceAction, StartupApp};
use crate::sampler::{self, Job, News, Page, Process, Snapshot};
use crate::settings::{Settings, Theme, write_whole};
use crate::specs::{self, Section};
use crate::table::{self, Sort, column};
use eframe::egui::{
    self, Align, Button, CentralPanel, Color32, ComboBox, Id, Key, Layout, Modal, Panel, RichText,
    ScrollArea, Sense, Slider, Stroke, TextEdit, Ui, ViewportBuilder, vec2,
};
use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::Signal;

/// Samples a graph shows.
const HISTORY: usize = 120;
const CPU: Color32 = Color32::from_rgb(56, 152, 236);
const MEMORY: Color32 = Color32::from_rgb(160, 110, 230);
const DISK: Color32 = Color32::from_rgb(64, 170, 110);
const NETWORK: Color32 = Color32::from_rgb(224, 140, 50);
const GPU: Color32 = Color32::from_rgb(220, 90, 120);

pub fn run(settings: Settings, page: Page, ask_lang: bool) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            // The desktop file's name: docks and Hyprland rules go by it.
            .with_app_id("vigie")
            .with_title("Vigie")
            .with_inner_size([1100., 720.])
            .with_min_inner_size([640., 420.]),
        ..Default::default()
    };
    eframe::run_native(
        "vigie",
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            // The keyboard's place is seen on every control.
            ctx.all_styles_mut(|style| {
                style.visuals.widgets.active.bg_stroke = Stroke::new(2., CPU);
            });
            let (jobs, news) =
                sampler::start(settings.clone(), page, move || ctx.request_repaint())
                    .map_err(|error| error.to_string())?;
            Ok(Box::new(Vigie::new(settings, page, ask_lang, jobs, news)))
        }),
    )
}

#[derive(Default)]
struct History {
    cpu: VecDeque<f32>,
    memory: VecDeque<f32>,
    read: VecDeque<f32>,
    written: VecDeque<f32>,
    received: VecDeque<f32>,
    sent: VecDeque<f32>,
    gpu: VecDeque<f32>,
}

fn push(values: &mut VecDeque<f32>, value: f32) {
    if values.len() == HISTORY {
        values.pop_front();
    }
    values.push_back(value);
}

impl History {
    fn take(&mut self, s: &Snapshot) {
        push(&mut self.cpu, s.cpu);
        push(&mut self.memory, percent(s.memory_used, s.memory_total));
        push(&mut self.read, s.disk_read as f32);
        push(&mut self.written, s.disk_written as f32);
        push(&mut self.received, s.received as f32);
        push(&mut self.sent, s.sent as f32);
        let gpu = s.gpus.iter().filter_map(|gpu| gpu.usage).fold(0., f32::max);
        push(&mut self.gpu, gpu);
    }
}

fn percent(part: u64, whole: u64) -> f32 {
    part as f32 / whole.max(1) as f32 * 100.
}

/// A question asked before something that cannot be undone.
struct Question {
    text: String,
    yes: &'static str,
    job: Job,
}

struct Vigie {
    settings: Settings,
    lang: Lang,
    page: Page,
    ask_lang: bool,
    jobs: Sender<Job>,
    news: Receiver<News>,
    snapshot: Snapshot,
    history: History,
    services: Option<Result<Vec<Service>, String>>,
    connections: Vec<Connection>,
    startup: Vec<StartupApp>,
    specs: Vec<Section>,
    search: String,
    grouped: bool,
    sorts: [Sort; 4],
    /// The process selected, with its start: the number alone may be reused.
    process: Option<(u32, u64)>,
    service: Option<(String, bool)>,
    startup_file: Option<String>,
    question: Option<Question>,
    toast: Option<(String, bool, Instant)>,
}

/// One row of the process list: a process, or all those of one name.
struct Row<'a> {
    first: &'a Process,
    count: usize,
    cpu: f32,
    memory: u64,
    disk: u64,
}

fn process_rows<'a>(all: &'a [Process], search: &str, grouped: bool, sort: Sort) -> Vec<Row<'a>> {
    let search = search.trim().to_lowercase();
    let found = all.iter().filter(|p| {
        search.is_empty()
            || p.name.to_lowercase().contains(&search)
            || p.command.to_lowercase().contains(&search)
            || p.user.to_lowercase() == search
            || p.pid.to_string() == search
    });
    let mut rows: Vec<Row> = Vec::new();
    let mut names: HashMap<&str, usize> = HashMap::new();
    for process in found {
        let disk = process.read + process.written;
        if grouped {
            if let Some(&at) = names.get(process.name.as_str()) {
                let row = &mut rows[at];
                row.count += 1;
                row.cpu += process.cpu;
                row.memory += process.memory;
                row.disk += disk;
                // The oldest one speaks for its group.
                if (process.started, process.pid) < (row.first.started, row.first.pid) {
                    row.first = process;
                }
                continue;
            }
            names.insert(&process.name, rows.len());
        }
        rows.push(Row {
            first: process,
            count: 1,
            cpu: process.cpu,
            memory: process.memory,
            disk,
        });
    }
    rows.sort_by(|a, b| {
        let order = match sort.column {
            0 => by_text(&a.first.name, &b.first.name),
            1 => a.first.pid.cmp(&b.first.pid),
            2 => by_text(&a.first.user, &b.first.user),
            3 => a.cpu.total_cmp(&b.cpu),
            4 => a.memory.cmp(&b.memory),
            5 => a.disk.cmp(&b.disk),
            _ => a.first.status.cmp(&b.first.status),
        };
        directed(order, sort).then(a.first.pid.cmp(&b.first.pid))
    });
    rows
}

fn by_text(a: &str, b: &str) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase())
}

fn directed(order: Ordering, sort: Sort) -> Ordering {
    if sort.descending {
        order.reverse()
    } else {
        order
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
        "pid,parent,name,user,cpu_percent,memory_bytes,read_bytes_per_s,written_bytes_per_s,status,threads,command\n",
    );
    for p in processes {
        out += &format!(
            "{},{},{},{},{:.2},{},{},{},{},{},{}\n",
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
            quote(&p.command)
        );
    }
    out
}

/// The user's documents folder when there is one, else the home folder.
fn export_path(name: &str, extension: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let documents = home.join("Documents");
    let dir = if documents.is_dir() { documents } else { home };
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some(dir.join(format!("vigie-{name}-{seconds}.{extension}")))
}

impl Vigie {
    fn new(
        settings: Settings,
        page: Page,
        ask_lang: bool,
        jobs: Sender<Job>,
        news: Receiver<News>,
    ) -> Self {
        let sort = |column, descending| Sort { column, descending };
        Self {
            lang: settings.lang.unwrap_or_else(Lang::system),
            settings,
            page,
            ask_lang,
            jobs,
            news,
            snapshot: Snapshot::default(),
            history: History::default(),
            services: None,
            connections: Vec::new(),
            startup: Vec::new(),
            specs: Vec::new(),
            search: String::new(),
            grouped: false,
            sorts: [
                sort(3, true),
                sort(0, false),
                sort(3, false),
                sort(0, false),
            ],
            process: None,
            service: None,
            startup_file: None,
            question: None,
            toast: None,
        }
    }

    fn t(&self, fr: &'static str, en: &'static str) -> &'static str {
        self.lang.t(fr, en)
    }

    fn send(&mut self, job: Job) {
        if self.jobs.send(job).is_err() {
            let text = self.t("La collecte s’est arrêtée", "Collection has stopped");
            self.say(text.to_owned(), true);
        }
    }

    fn say(&mut self, text: String, error: bool) {
        self.toast = Some((text, error, Instant::now()));
    }

    /// Saves the settings and hands them to the sampler.
    fn configure(&mut self) {
        if let Err(error) = self.settings.save() {
            let text = self.t("Paramètres non enregistrés : ", "Settings not saved: ");
            self.say(format!("{text}{error}"), true);
        }
        self.send(Job::Configure(self.settings.clone()));
    }

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
        self.settings.lang = Some(lang);
        self.configure();
    }

    fn read_news(&mut self) {
        while let Ok(news) = self.news.try_recv() {
            match news {
                News::Snapshot(snapshot) => {
                    self.history.take(&snapshot);
                    self.snapshot = *snapshot;
                }
                News::Services(services) => self.services = Some(services),
                News::Connections(connections) => self.connections = connections,
                News::Startup(apps) => self.startup = apps,
                News::Specs(specs) => self.specs = specs,
                News::Done(Ok(())) => {
                    let text = self.t("Action effectuée", "Done");
                    self.say(text.to_owned(), false);
                }
                News::Done(Err(error)) => self.say(error, true),
            }
        }
    }

    fn export(&mut self, name: &str, extension: &str, text: &str) {
        let Some(path) = export_path(name, extension) else {
            return;
        };
        match write_whole(&path, text) {
            Ok(()) => {
                let saved = self.t("Enregistré : ", "Saved: ");
                self.say(format!("{saved}{}", path.display()), false);
            }
            Err(error) => self.say(error.to_string(), true),
        }
    }

    // ---- Frame ----------------------------------------------------------------

    fn navigation(&mut self, ui: &mut Ui) {
        ui.add_space(10.);
        ui.heading("Vigie");
        ui.weak(concat!("v", env!("CARGO_PKG_VERSION")));
        ui.add_space(12.);
        let pages = [
            (Page::Processes, "Processus", "Processes"),
            (Page::Performance, "Performances", "Performance"),
            (Page::Services, "Services", "Services"),
            (Page::Connections, "Connexions", "Connections"),
            (Page::Startup, "Démarrage", "Startup"),
            (Page::Specs, "Spécifications", "Specifications"),
            (Page::Settings, "Paramètres", "Settings"),
        ];
        for (index, (page, fr, en)) in pages.into_iter().enumerate() {
            let button = Button::selectable(self.page == page, self.t(fr, en))
                .min_size(vec2(ui.available_width(), 30.));
            let hint = format!("Ctrl+{}", index + 1);
            let key = [
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
            ][index];
            let pressed = ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, key));
            if (ui.add(button).on_hover_text(hint).clicked() || pressed) && self.page != page {
                self.page = page;
                self.search.clear();
                self.send(Job::Show(page));
            }
        }
    }

    fn status(&self, ui: &mut Ui) {
        let (s, lang) = (&self.snapshot, self.lang);
        ui.horizontal(|ui| {
            ui.label(format!("CPU {} %", lang.number(s.cpu.into(), 0)));
            ui.separator();
            let memory = percent(s.memory_used, s.memory_total);
            ui.label(format!("RAM {} %", lang.number(memory.into(), 0)));
            if let Some(t) = s.cpu_temperature {
                ui.separator();
                ui.label(format!("{} °C", lang.number(t.into(), 0)));
            }
            ui.separator();
            ui.label(format!(
                "{} {}",
                s.processes.len(),
                self.t("processus", "processes")
            ));
            if let Some((text, error, _)) = &self.toast {
                ui.separator();
                let color = if *error {
                    ui.visuals().error_fg_color
                } else {
                    ui.visuals().strong_text_color()
                };
                ui.add(egui::Label::new(RichText::new(text).color(color)).truncate());
            }
        });
    }

    fn search_box(&mut self, ui: &mut Ui) {
        let hint = self.t("Rechercher (Ctrl+F)", "Search (Ctrl+F)");
        let response = ui.add(
            TextEdit::singleline(&mut self.search)
                .hint_text(hint)
                .desired_width(220.),
        );
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::F)) {
            response.request_focus();
        }
    }

    // ---- Pages ------------------------------------------------------------------

    fn processes(&mut self, ui: &mut Ui) {
        let lang = self.lang;
        let selected = self
            .process
            .and_then(|(pid, started)| {
                let mut all = self.snapshot.processes.iter();
                all.find(|p| p.pid == pid && p.started == started)
            })
            .cloned();
        let mut export = false;
        ui.horizontal(|ui| {
            self.search_box(ui);
            let text = self.t("Grouper par nom", "Group by name");
            ui.checkbox(&mut self.grouped, text);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                export = ui
                    .button(self.t("Exporter en CSV", "Export as CSV"))
                    .clicked();
            });
        });
        if export {
            let text = csv(&self.snapshot.processes);
            self.export("processus", "csv", &text);
        }
        if let Some(process) = &selected {
            Panel::bottom("process-details")
                .resizable(false)
                .show(ui, |ui| self.process_details(ui, process));
        }
        ui.add_space(6.);
        let columns = [
            column(self.t("Nom", "Name"), 0., false),
            column("PID", 80., true),
            column(self.t("Utilisateur", "User"), 120., false),
            column("CPU", 80., true),
            column(self.t("Mémoire", "Memory"), 110., true),
            column(self.t("Disque", "Disk"), 120., true),
            column(self.t("État", "State"), 110., false),
        ];
        let rows = process_rows(
            &self.snapshot.processes,
            &self.search,
            self.grouped,
            self.sorts[0],
        );
        let clicked = table::show(
            ui,
            "processes",
            &columns,
            &mut self.sorts[0],
            rows.len(),
            |row| self.process == Some((rows[row].first.pid, rows[row].first.started)),
            |row, column| {
                let row = &rows[row];
                match column {
                    0 if row.count > 1 => format!("{} ({})", row.first.name, row.count),
                    0 => row.first.name.clone(),
                    1 => row.first.pid.to_string(),
                    2 => row.first.user.clone(),
                    3 => format!("{} %", lang.number(row.cpu.into(), 1)),
                    4 => lang.bytes(row.memory),
                    5 => format!("{}/s", lang.bytes(row.disk)),
                    _ => status(&row.first.status, lang).to_owned(),
                }
            },
        );
        if let Some(row) = clicked {
            let key = (rows[row].first.pid, rows[row].first.started);
            self.process = (self.process != Some(key)).then_some(key);
        }
    }

    fn process_details(&mut self, ui: &mut Ui, p: &Process) {
        let lang = self.lang;
        ui.add_space(8.);
        ui.horizontal(|ui| {
            ui.strong(format!("{} · PID {}", p.name, p.pid));
            ui.weak(format!(
                "{} {} · threads {} · {} {}",
                self.t("parent", "parent"),
                p.parent.map_or("–".into(), |n| n.to_string()),
                p.threads,
                self.t("actif depuis", "running for"),
                lang.duration(p.run_time),
            ));
        });
        let command = if p.command.is_empty() {
            &p.exe
        } else {
            &p.command
        };
        ui.add(egui::Label::new(RichText::new(command).monospace()).truncate())
            .on_hover_text(command);
        ui.add_space(4.);
        ui.horizontal(|ui| {
            let signal = |signal| Job::Signal {
                pid: p.pid,
                started: p.started,
                signal,
            };
            if ui.button(self.t("Terminer", "End")).clicked() {
                self.question = Some(Question {
                    text: format!(
                        "{} {} ({}) ? {}",
                        self.t("Terminer", "End"),
                        p.name,
                        p.pid,
                        self.t(
                            "Les données non enregistrées peuvent être perdues.",
                            "Unsaved data may be lost."
                        )
                    ),
                    yes: self.t("Terminer", "End"),
                    job: signal(Signal::Term),
                });
            }
            if ui.button(self.t("Forcer l’arrêt", "Force stop")).clicked() {
                self.question = Some(Question {
                    text: format!(
                        "{} {} ({}) ? {}",
                        self.t("Forcer l’arrêt de", "Force stop"),
                        p.name,
                        p.pid,
                        self.t(
                            "Le processus ne pourra rien enregistrer.",
                            "The process cannot save anything first."
                        )
                    ),
                    yes: self.t("Forcer l’arrêt", "Force stop"),
                    job: signal(Signal::Kill),
                });
            }
            if ui.button(self.t("Suspendre", "Suspend")).clicked() {
                self.send(signal(Signal::Stop));
            }
            if ui.button(self.t("Reprendre", "Resume")).clicked() {
                self.send(signal(Signal::Continue));
            }
            let priorities = [
                (-5, self.t("Haute (−5)", "High (−5)")),
                (0, self.t("Normale (0)", "Normal (0)")),
                (10, self.t("Basse (10)", "Low (10)")),
                (19, self.t("Très basse (19)", "Lowest (19)")),
            ];
            let nice = linux::nice(p.pid);
            let shown = nice.map_or("–".to_owned(), |n| format!("nice {n}"));
            ui.label(self.t("Priorité", "Priority"));
            ComboBox::from_id_salt("nice")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for (value, name) in priorities {
                        if ui.selectable_label(nice == Some(value), name).clicked() {
                            self.send(Job::Renice {
                                pid: p.pid,
                                started: p.started,
                                nice: value,
                            });
                        }
                    }
                });
            if ui
                .button(self.t("Copier la commande", "Copy command"))
                .clicked()
            {
                ui.ctx().copy_text(command.clone());
            }
        });
        ui.add_space(6.);
    }

    fn performance(&self, ui: &mut Ui) {
        let (s, h, lang) = (&self.snapshot, &self.history, self.lang);
        let rate = |bytes: u64| format!("{}/s", lang.bytes(bytes));
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.columns(2, |ui| {
                let load = s.load.map(|l| lang.number(l, 2)).join("  ");
                graph(
                    &mut ui[0],
                    self.t("Processeur", "Processor"),
                    &format!(
                        "{} % · {} {load}",
                        lang.number(s.cpu.into(), 0),
                        self.t("charge", "load")
                    ),
                    &[(&h.cpu, CPU)],
                    Some(100.),
                );
                graph(
                    &mut ui[1],
                    self.t("Mémoire", "Memory"),
                    &format!(
                        "{} / {} · swap {}",
                        lang.bytes(s.memory_used),
                        lang.bytes(s.memory_total),
                        lang.bytes(s.swap_used)
                    ),
                    &[(&h.memory, MEMORY)],
                    Some(100.),
                );
                graph(
                    &mut ui[0],
                    self.t("Disques", "Disks"),
                    &format!(
                        "{} {} · {} {}",
                        self.t("lecture", "read"),
                        rate(s.disk_read),
                        self.t("écriture", "write"),
                        rate(s.disk_written)
                    ),
                    &[(&h.read, DISK), (&h.written, NETWORK)],
                    None,
                );
                graph(
                    &mut ui[1],
                    self.t("Réseau", "Network"),
                    &format!(
                        "{} {} · {} {}",
                        self.t("réception", "received"),
                        rate(s.received),
                        self.t("envoi", "sent"),
                        rate(s.sent)
                    ),
                    &[(&h.received, NETWORK), (&h.sent, CPU)],
                    None,
                );
            });
            for gpu in &s.gpus {
                let mut parts = Vec::new();
                if gpu.asleep {
                    parts.push(self.t("en veille", "asleep").to_owned());
                }
                if let Some(usage) = gpu.usage {
                    parts.push(format!("{} %", lang.number(usage.into(), 0)));
                }
                if let (Some(used), Some(total)) = (gpu.memory_used, gpu.memory_total) {
                    parts.push(format!("{} / {}", lang.bytes(used), lang.bytes(total)));
                }
                if let Some(t) = gpu.temperature {
                    parts.push(format!("{} °C", lang.number(t.into(), 0)));
                }
                ui.horizontal_wrapped(|ui| {
                    ui.strong("GPU");
                    ui.label(&gpu.name);
                    ui.weak(parts.join(" · "));
                });
            }
            if s.gpus.iter().any(|gpu| gpu.usage.is_some()) {
                graph(ui, "GPU", "", &[(&h.gpu, GPU)], Some(100.));
            }
            ui.add_space(10.);
            ui.strong(self.t("Cœurs logiques", "Logical cores"));
            ui.horizontal_wrapped(|ui| {
                for (index, usage) in s.cores.iter().enumerate() {
                    let text = format!("{index} : {} %", lang.number((*usage).into(), 0));
                    ui.add(
                        egui::ProgressBar::new(usage / 100.)
                            .desired_width(120.)
                            .fill(CPU.gamma_multiply(0.6))
                            .text(text),
                    );
                }
            });
            if !s.temperatures.is_empty() {
                ui.add_space(10.);
                ui.strong(self.t("Températures", "Temperatures"));
                egui::Grid::new("temperatures")
                    .num_columns(4)
                    .spacing([24., 4.])
                    .show(ui, |ui| {
                        for pair in s.temperatures.chunks(2) {
                            for (label, value) in pair {
                                ui.label(label);
                                ui.monospace(format!("{} °C", lang.number((*value).into(), 0)));
                            }
                            ui.end_row();
                        }
                    });
            }
        });
    }

    fn service_list(&mut self, ui: &mut Ui) {
        let mut act = None;
        let services = match &self.services {
            None => {
                ui.spinner();
                return;
            }
            Some(Err(error)) => {
                ui.label(self.t("Cette page demande systemd.", "This page needs systemd."));
                ui.weak(error);
                return;
            }
            Some(Ok(services)) => services.clone(),
        };
        let chosen = services
            .iter()
            .find(|s| self.service.as_ref() == Some(&(s.name.clone(), s.user)));
        ui.horizontal(|ui| {
            self.search_box(ui);
            ui.add_enabled_ui(chosen.is_some(), |ui| {
                for (fr, en, action) in [
                    ("Démarrer", "Start", ServiceAction::Start),
                    ("Arrêter", "Stop", ServiceAction::Stop),
                    ("Redémarrer", "Restart", ServiceAction::Restart),
                ] {
                    if ui.button(self.t(fr, en)).clicked() {
                        act = Some((action, self.t(fr, en)));
                    }
                }
            });
        });
        if let (Some((action, verb)), Some(service)) = (act, chosen) {
            let job = Job::Service(service.clone(), action);
            if action == ServiceAction::Start {
                self.send(job);
            } else {
                self.question = Some(Question {
                    text: format!("{verb} {} ?", service.name),
                    yes: verb,
                    job,
                });
            }
        }
        ui.add_space(6.);
        let search = self.search.trim().to_lowercase();
        let sort = self.sorts[1];
        let mut rows: Vec<_> = services
            .iter()
            .filter(|s| {
                s.name.to_lowercase().contains(&search)
                    || s.description.to_lowercase().contains(&search)
            })
            .collect();
        rows.sort_by(|a, b| {
            let order = match sort.column {
                0 => by_text(&a.name, &b.name),
                1 => (&a.active, &a.sub).cmp(&(&b.active, &b.sub)),
                2 => a.user.cmp(&b.user),
                _ => by_text(&a.description, &b.description),
            };
            directed(order, sort).then_with(|| a.name.cmp(&b.name))
        });
        let columns = [
            column(self.t("Service", "Service"), 300., false),
            column(self.t("État", "State"), 150., false),
            column(self.t("Portée", "Scope"), 110., false),
            column(self.t("Description", "Description"), 0., false),
        ];
        let (own, system) = (self.t("utilisateur", "user"), self.t("système", "system"));
        let clicked = table::show(
            ui,
            "services",
            &columns,
            &mut self.sorts[1],
            rows.len(),
            |row| self.service.as_ref() == Some(&(rows[row].name.clone(), rows[row].user)),
            |row, column| {
                let s = rows[row];
                match column {
                    0 => s.name.trim_end_matches(".service").to_owned(),
                    1 => format!("{} ({})", s.active, s.sub),
                    2 => if s.user { own } else { system }.to_owned(),
                    _ => s.description.clone(),
                }
            },
        );
        if let Some(row) = clicked {
            self.service = Some((rows[row].name.clone(), rows[row].user));
        }
    }

    fn connection_list(&mut self, ui: &mut Ui) {
        self.search_box(ui);
        ui.add_space(6.);
        let names: HashMap<u32, &str> = self
            .snapshot
            .processes
            .iter()
            .map(|p| (p.pid, p.name.as_str()))
            .collect();
        let name = |c: &Connection| {
            c.pid
                .and_then(|pid| names.get(&pid).copied())
                .unwrap_or("–")
        };
        let search = self.search.trim().to_lowercase();
        let sort = self.sorts[2];
        let mut rows: Vec<_> = self
            .connections
            .iter()
            .filter(|c| {
                search.is_empty()
                    || [name(c), c.protocol, c.state]
                        .iter()
                        .any(|text| text.to_lowercase().contains(&search))
                    || c.local.to_string().contains(&search)
                    || c.remote.to_string().contains(&search)
            })
            .collect();
        rows.sort_by(|a, b| {
            let order = match sort.column {
                0 => a.protocol.cmp(b.protocol),
                1 => a.local.cmp(&b.local),
                2 => a.remote.cmp(&b.remote),
                3 => a.state.cmp(b.state),
                4 => by_text(name(a), name(b)),
                _ => a.pid.cmp(&b.pid),
            };
            directed(order, sort).then(a.local.cmp(&b.local))
        });
        let columns = [
            column(self.t("Protocole", "Protocol"), 100., false),
            column(self.t("Adresse locale", "Local address"), 230., false),
            column(self.t("Adresse distante", "Remote address"), 0., false),
            column(self.t("État", "State"), 120., false),
            column(self.t("Processus", "Process"), 170., false),
            column("PID", 80., true),
        ];
        table::show(
            ui,
            "connections",
            &columns,
            &mut self.sorts[2],
            rows.len(),
            |_| false,
            |row, column| {
                let c = rows[row];
                match column {
                    0 => c.protocol.to_owned(),
                    1 => c.local.to_string(),
                    2 => c.remote.to_string(),
                    3 => c.state.to_owned(),
                    4 => name(c).to_owned(),
                    _ => c.pid.map_or("–".into(), |pid| pid.to_string()),
                }
            },
        );
    }

    fn startup_list(&mut self, ui: &mut Ui) {
        let mut switch = None;
        ui.horizontal(|ui| {
            self.search_box(ui);
            let mut apps = self.startup.iter();
            let chosen = apps.find(|app| self.startup_file.as_ref() == Some(&app.file));
            let text = match chosen {
                Some(app) if app.enabled => self.t("Désactiver", "Disable"),
                _ => self.t("Activer", "Enable"),
            };
            if ui
                .add_enabled(chosen.is_some(), Button::new(text))
                .clicked()
            {
                switch = chosen.cloned();
            }
        });
        if let Some(app) = switch {
            let enabled = !app.enabled;
            self.send(Job::Startup(app, enabled));
        }
        ui.weak(self.t(
            "Entrées XDG (~/.config/autostart, /etc/xdg/autostart). Les programmes lancés par la configuration de Hyprland ou de Sway n’y figurent pas.",
            "XDG entries (~/.config/autostart, /etc/xdg/autostart). Programs started by the Hyprland or Sway configuration are not among them.",
        ));
        ui.add_space(6.);
        let search = self.search.trim().to_lowercase();
        let sort = self.sorts[3];
        let mut rows: Vec<_> = self
            .startup
            .iter()
            .filter(|app| app.name.to_lowercase().contains(&search))
            .collect();
        rows.sort_by(|a, b| {
            let order = match sort.column {
                0 => by_text(&a.name, &b.name),
                1 => b.enabled.cmp(&a.enabled),
                2 => a.system.cmp(&b.system),
                _ => by_text(&a.command, &b.command),
            };
            directed(order, sort).then_with(|| a.file.cmp(&b.file))
        });
        let columns = [
            column(self.t("Nom", "Name"), 260., false),
            column(self.t("État", "State"), 110., false),
            column(self.t("Portée", "Scope"), 110., false),
            column(self.t("Commande", "Command"), 0., false),
        ];
        let lang = self.lang;
        let clicked = table::show(
            ui,
            "startup",
            &columns,
            &mut self.sorts[3],
            rows.len(),
            |row| self.startup_file.as_ref() == Some(&rows[row].file),
            |row, column| {
                let app = rows[row];
                match column {
                    0 => app.name.clone(),
                    1 if app.enabled => lang.t("activé", "enabled").to_owned(),
                    1 => lang.t("désactivé", "disabled").to_owned(),
                    2 if app.system => lang.t("système", "system").to_owned(),
                    2 => lang.t("utilisateur", "user").to_owned(),
                    _ => app.command.clone(),
                }
            },
        );
        if let Some(row) = clicked {
            self.startup_file = Some(rows[row].file.clone());
        }
    }

    fn specifications(&mut self, ui: &mut Ui) {
        let (mut copy, mut save) = (false, false);
        ui.horizontal(|ui| {
            copy = ui.button(self.t("Copier", "Copy")).clicked();
            save = ui
                .button(self.t("Enregistrer en Markdown", "Save as Markdown"))
                .clicked();
            ui.weak(self.t(
                "Sans numéro de série ni adresse.",
                "No serial number, no address.",
            ));
        });
        if copy || save {
            let text = specs::markdown(&self.specs, self.lang);
            if copy {
                ui.ctx().copy_text(text);
                let done = self.t("Copié", "Copied");
                self.say(done.to_owned(), false);
            } else {
                self.export("specs", "md", &text);
            }
        }
        ui.add_space(6.);
        if self.specs.is_empty() {
            ui.spinner();
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for section in &self.specs {
                ui.add_space(8.);
                ui.strong(section.title);
                egui::Grid::new(section.title)
                    .num_columns(2)
                    .min_col_width(170.)
                    .spacing([16., 6.])
                    .show(ui, |ui| {
                        for (name, value) in &section.rows {
                            ui.weak(*name);
                            ui.label(value);
                            ui.end_row();
                        }
                    });
            }
        });
    }

    fn preferences(&mut self, ui: &mut Ui) {
        let before = self.settings.clone();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.;
            ui.strong(self.t("Langue", "Language"));
            ui.horizontal(|ui| {
                for (lang, name) in [(Lang::Fr, "Français"), (Lang::En, "English")] {
                    if ui.selectable_label(self.lang == lang, name).clicked() {
                        self.set_lang(lang);
                    }
                }
            });
            let text = self.t(
                "Demander la langue à chaque lancement",
                "Ask for the language at every start",
            );
            ui.checkbox(&mut self.settings.ask_lang, text);
            ui.separator();
            ui.strong(self.t("Thème", "Theme"));
            ui.horizontal(|ui| {
                for (theme, fr, en) in [
                    (Theme::System, "Système", "System"),
                    (Theme::Dark, "Sombre", "Dark"),
                    (Theme::Light, "Clair", "Light"),
                ] {
                    let text = self.t(fr, en);
                    ui.selectable_value(&mut self.settings.theme, theme, text);
                }
            });
            ui.separator();
            ui.strong(self.t("Actualisation", "Refresh"));
            ui.horizontal(|ui| {
                for ms in [500, 1000, 1500, 3000, 5000] {
                    let text = format!("{} s", self.lang.number(ms as f64 / 1000., 1));
                    ui.selectable_value(&mut self.settings.interval_ms, ms, text);
                }
            });
            ui.separator();
            ui.strong(self.t("Alertes", "Alerts"));
            let text = self.t(
                "Notifier quand une mesure reste au-dessus de son seuil",
                "Notify when a reading stays above its limit",
            );
            ui.checkbox(&mut self.settings.alerts, text);
            let names = [
                self.t("Processeur", "Processor"),
                self.t("Mémoire", "Memory"),
                self.t("Température", "Temperature"),
            ];
            let on = self.settings.alerts;
            let s = &mut self.settings;
            for (name, value, unit) in [
                (names[0], &mut s.alert_cpu, " %"),
                (names[1], &mut s.alert_memory, " %"),
                (names[2], &mut s.alert_temperature, " °C"),
            ] {
                let slider = Slider::new(value, 40.0..=100.)
                    .suffix(unit)
                    .step_by(1.)
                    .fixed_decimals(0);
                ui.add_enabled(on, slider.text(name));
            }
            ui.separator();
            ui.weak(self.t(
                "Vigie est libre (AGPL-3.0) et dérivé d’Argus, de Ray-lea.",
                "Vigie is free software (AGPL-3.0) derived from Argus, by Ray-lea.",
            ));
            ui.hyperlink_to("github.com/Jimo0x/Vigie", "https://github.com/Jimo0x/Vigie");
        });
        // A slider being dragged is saved once, when it is let go.
        let settled = !ui.input(|i| i.pointer.any_down());
        let id = Id::unique("settings-changed");
        let changed = before != self.settings || ui.data(|d| d.get_temp(id).unwrap_or(false));
        ui.data_mut(|d| d.insert_temp(id, changed && !settled));
        if changed && settled {
            self.configure();
        }
    }

    // ---- Dialogs -------------------------------------------------------------------

    fn language_dialog(&mut self, ctx: &egui::Context) {
        Modal::new(Id::unique("language")).show(ctx, |ui| {
            ui.set_width(380.);
            ui.vertical_centered(|ui| {
                ui.add_space(8.);
                ui.heading("Vigie");
                ui.label("Choisissez votre langue");
                ui.label("Choose your language");
                ui.add_space(12.);
            });
            ui.columns(2, |ui| {
                for (ui, (lang, name)) in ui
                    .iter_mut()
                    .zip([(Lang::Fr, "Français"), (Lang::En, "English")])
                {
                    let button = Button::new(RichText::new(name).size(18.))
                        .min_size(vec2(ui.available_width(), 56.));
                    let response = ui.vertical_centered_justified(|ui| ui.add(button)).inner;
                    if response.clicked() {
                        self.ask_lang = false;
                        self.set_lang(lang);
                    }
                }
            });
            ui.add_space(8.);
            let again = "Demander à chaque lancement / Ask at every start";
            ui.checkbox(&mut self.settings.ask_lang, again);
        });
    }

    fn question_dialog(&mut self, ctx: &egui::Context) {
        let Some(question) = &self.question else {
            return;
        };
        let (mut yes, mut no) = (false, false);
        let modal = Modal::new(Id::unique("question")).show(ctx, |ui| {
            ui.set_width(380.);
            ui.label(&question.text);
            ui.add_space(12.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                yes = ui.button(question.yes).clicked();
                no = ui.button(self.lang.t("Annuler", "Cancel")).clicked();
            });
        });
        if yes {
            if let Some(question) = self.question.take() {
                self.send(question.job);
            }
        } else if no || modal.should_close() {
            self.question = None;
        }
    }
}

impl eframe::App for Vigie {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.read_news();
        ui.ctx().set_theme(match self.settings.theme {
            Theme::System => egui::ThemePreference::System,
            Theme::Dark => egui::ThemePreference::Dark,
            Theme::Light => egui::ThemePreference::Light,
        });
        const SHOWN: Duration = Duration::from_secs(6);
        self.toast.take_if(|(_, _, since)| since.elapsed() > SHOWN);
        Panel::left("navigation")
            .resizable(false)
            .exact_size(160.)
            .show(ui, |ui| self.navigation(ui));
        Panel::bottom("status")
            .resizable(false)
            .show(ui, |ui| self.status(ui));
        CentralPanel::default().show(ui, |ui| match self.page {
            Page::Processes => self.processes(ui),
            Page::Performance => self.performance(ui),
            Page::Services => self.service_list(ui),
            Page::Connections => self.connection_list(ui),
            Page::Startup => self.startup_list(ui),
            Page::Specs => self.specifications(ui),
            Page::Settings => self.preferences(ui),
        });
        let ctx = ui.ctx().clone();
        if self.ask_lang {
            self.language_dialog(&ctx);
        } else {
            self.question_dialog(&ctx);
        }
    }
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

/// Lines over the last samples, the newest at the right. Without a `limit`,
/// the highest value in view is the top.
fn graph(
    ui: &mut Ui,
    title: &str,
    detail: &str,
    lines: &[(&VecDeque<f32>, Color32)],
    limit: Option<f32>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.strong(title);
        ui.weak(detail);
    });
    let size = vec2(ui.available_width(), 110.);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Image, true, format!("{title} {detail}"))
    });
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 4., ui.visuals().extreme_bg_color);
    let grid = ui.visuals().widgets.noninteractive.bg_stroke;
    for quarter in 1..4 {
        let y = rect.top() + rect.height() * quarter as f32 / 4.;
        painter.hline(rect.x_range(), y, Stroke::new(0.5, grid.color));
    }
    let top = limit.unwrap_or_else(|| {
        let all = lines.iter().flat_map(|(values, _)| values.iter());
        all.copied().fold(1024., f32::max) * 1.1
    });
    let step = rect.width() / (HISTORY - 1) as f32;
    for (values, color) in lines {
        let points: Vec<_> = values
            .iter()
            .rev()
            .enumerate()
            .map(|(age, value)| {
                let height = (value / top).clamp(0., 1.) * (rect.height() - 4.);
                egui::pos2(
                    rect.right() - age as f32 * step,
                    rect.bottom() - 2. - height,
                )
            })
            .collect();
        painter.line(points, Stroke::new(1.8, *color));
    }
    ui.add_space(10.);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, name: &str, cpu: f32) -> Process {
        Process {
            pid,
            name: name.into(),
            cpu,
            memory: 10,
            started: u64::from(pid),
            ..Default::default()
        }
    }

    #[test]
    fn rows_are_searched_grouped_and_sorted() {
        let all = [
            process(3, "web", 1.),
            process(1, "web", 2.),
            process(2, "Shell", 2.5),
        ];
        let by_cpu = Sort {
            column: 3,
            descending: true,
        };
        let pids = |search, grouped| {
            process_rows(&all, search, grouped, by_cpu)
                .iter()
                .map(|row| (row.first.pid, row.count))
                .collect::<Vec<_>>()
        };
        assert_eq!(pids("", false), [(2, 1), (1, 1), (3, 1)]);
        assert_eq!(pids("", true), [(1, 2), (2, 1)]);
        assert_eq!(pids("shell", false), [(2, 1)]);
        assert_eq!(pids("3", false), [(3, 1)]);
    }

    #[test]
    fn exported_fields_are_quoted_and_run_no_formula() {
        let mut one = process(1, "a\"b", 0.);
        one.command = "=cmd()".into();
        let text = csv(&[one]);
        let line = text.lines().nth(1).unwrap();
        assert!(line.contains("\"a\"\"b\""), "{line}");
        assert!(line.ends_with("\"'=cmd()\""), "{line}");
    }
}
