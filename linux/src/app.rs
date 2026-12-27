//! The window: its state, title bar, tabs, status bar and dialogs. Each page
//! has a module of its own.

use crate::history::Past;
use crate::i18n::Lang;
use crate::linux::{App, Connection, Service, StartupApp};
use crate::processes::View;
use crate::sampler::{self, Job, News, Page, Snapshot};
use crate::settings::{Settings, Theme, write_whole};
use crate::specs::Section;
use crate::table::Sort;
use crate::theme::{self, palette};
use crate::widgets::{
    HISTORY, Icon, badge, caption_button, combo, focus_ring, icon_button, logo, text,
};
use eframe::egui::{
    self, Align, Align2, Button, CentralPanel, CursorIcon, FontId, Frame, Id, Key, Layout, Margin,
    Modal, Panel, Rect, ResizeDirection, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit,
    Ui, UiBuilder, ViewportBuilder, ViewportCommand, pos2, vec2,
};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Seconds between two readings, as offered in the settings and the status bar.
pub const INTERVALS: [u64; 5] = [500, 1000, 1500, 3000, 5000];

pub fn run(settings: Settings, page: Page, ask_lang: bool) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            // The desktop file's name: docks and Hyprland rules go by it.
            .with_app_id("vigie")
            .with_title("Vigie")
            // Like Argus, the window draws its own title bar.
            .with_decorations(false)
            .with_inner_size([1280., 800.])
            .with_min_inner_size([640., 420.]),
        ..Default::default()
    };
    eframe::run_native(
        "vigie",
        options,
        Box::new(move |cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            theme::install(&cc.egui_ctx);
            let ctx = cc.egui_ctx.clone();
            let (jobs, news) =
                sampler::start(settings.clone(), page, move || ctx.request_repaint())
                    .map_err(|error| error.to_string())?;
            Ok(Box::new(Vigie::new(settings, page, ask_lang, jobs, news)))
        }),
    )
}

/// The last samples of each reading, by name: `cpu`, `disk:sda`, `gpu:0`…
#[derive(Default)]
pub struct History {
    series: HashMap<String, VecDeque<f32>>,
    none: VecDeque<f32>,
}

impl History {
    pub fn get(&self, key: &str) -> &VecDeque<f32> {
        self.series.get(key).unwrap_or(&self.none)
    }

    fn push(&mut self, key: &str, value: f32) {
        if !self.series.contains_key(key) {
            self.series.insert(key.to_owned(), VecDeque::new());
        }
        if let Some(values) = self.series.get_mut(key) {
            if values.len() == HISTORY {
                values.pop_front();
            }
            values.push_back(value);
        }
    }

    fn take(&mut self, s: &Snapshot) {
        self.push("cpu", s.cpu);
        for (index, usage) in s.cores.iter().enumerate() {
            self.push(&format!("core:{index}"), *usage);
        }
        self.push("mem", percent(s.memory_used, s.memory_total));
        self.push("swap", percent(s.swap_used, s.swap_total));
        self.push("disk", (s.disk_read + s.disk_written) as f32);
        for disk in &s.disks {
            self.push(&format!("disk:{}", disk.name), disk.active);
            self.push(&format!("disk-read:{}", disk.name), disk.read as f32);
            self.push(&format!("disk-write:{}", disk.name), disk.written as f32);
        }
        self.push("net", (s.received + s.sent) as f32);
        for network in &s.networks {
            self.push(
                &format!("received:{}", network.name),
                network.received as f32,
            );
            self.push(&format!("sent:{}", network.name), network.sent as f32);
        }
        if let Some(gpu) = s.busiest_gpu() {
            self.push("gpu", gpu.usage.unwrap_or(0.));
        }
        for (index, gpu) in s.gpus.iter().enumerate() {
            if let Some(usage) = gpu.usage {
                self.push(&format!("gpu:{index}"), usage);
            }
        }
        if let Some(battery) = &s.battery {
            self.push("battery", battery.percent);
        }
    }
}

pub fn percent(part: u64, whole: u64) -> f32 {
    part as f32 / whole.max(1) as f32 * 100.
}

pub fn by_text(a: &str, b: &str) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase())
}

pub fn directed(order: Ordering, sort: Sort) -> Ordering {
    if sort.descending {
        order.reverse()
    } else {
        order
    }
}

/// A question asked before something that cannot be undone.
pub struct Question {
    pub text: String,
    pub yes: &'static str,
    pub job: Job,
}

pub struct Vigie {
    pub settings: Settings,
    pub lang: Lang,
    pub page: Page,
    ask_lang: bool,
    jobs: Sender<Job>,
    news: Receiver<News>,
    /// Readings are left aside: the figures stay as they are.
    pub paused: bool,
    pub snapshot: Snapshot,
    pub history: History,
    /// The recorded history and how it is shown.
    pub past: Past,
    pub apps: HashMap<String, App>,
    pub services: Option<Result<Vec<Service>, String>>,
    pub connections: Vec<Connection>,
    pub startup: Vec<StartupApp>,
    pub specs: Vec<Section>,
    pub search: String,
    pub view: View,
    /// The rows folded or unfolded by hand.
    pub flipped: HashSet<String>,
    pub pane: bool,
    pub sorts: [Sort; 5],
    /// The process selected, with its start: the number alone may be reused.
    pub process: Option<(u32, u64)>,
    pub service: Option<(String, bool)>,
    /// The device shown on the performance page, and whether by core.
    pub device: String,
    pub by_core: bool,
    pub question: Option<Question>,
    toast: Option<(String, bool, Instant)>,
}

fn dialog(ctx: &egui::Context, name: &str) -> Modal {
    let frame = Frame::popup(&ctx.global_style()).inner_margin(20);
    Modal::new(Id::unique(name)).frame(frame)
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
            paused: false,
            snapshot: Snapshot::default(),
            history: History::default(),
            past: Past::default(),
            apps: HashMap::new(),
            services: None,
            connections: Vec::new(),
            startup: Vec::new(),
            specs: Vec::new(),
            search: String::new(),
            view: View::Categories,
            flipped: HashSet::new(),
            pane: true,
            sorts: [
                sort(3, true),
                sort(0, false),
                sort(3, false),
                sort(0, false),
                sort(1, true),
            ],
            process: None,
            service: None,
            device: "cpu".to_owned(),
            by_core: false,
            question: None,
            toast: None,
        }
    }

    pub fn t(&self, fr: &'static str, en: &'static str) -> &'static str {
        self.lang.t(fr, en)
    }

    /// The processor's clock, empty where the kernel does not give it.
    pub fn clock(&self) -> String {
        match self.snapshot.cpu_mhz {
            0 => String::new(),
            mhz => format!("{} GHz", self.lang.number(mhz as f64 / 1000., 2)),
        }
    }

    pub fn send(&mut self, job: Job) {
        if self.jobs.send(job).is_err() {
            let text = self.t("La collecte s’est arrêtée", "Collection has stopped");
            self.say(text.to_owned(), true);
        }
    }

    pub fn say(&mut self, text: String, error: bool) {
        self.toast = Some((text, error, Instant::now()));
    }

    /// Saves the settings and hands them to the sampler.
    pub fn configure(&mut self) {
        if let Err(error) = self.settings.save() {
            let text = self.t("Paramètres non enregistrés : ", "Settings not saved: ");
            self.say(format!("{text}{error}"), true);
        }
        self.send(Job::Configure(self.settings.clone()));
    }

    pub fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
        self.settings.lang = Some(lang);
        self.configure();
    }

    fn read_news(&mut self) {
        while let Ok(news) = self.news.try_recv() {
            match news {
                News::Snapshot(_) if self.paused => {}
                News::Snapshot(snapshot) => {
                    self.history.take(&snapshot);
                    self.snapshot = *snapshot;
                }
                News::Services(services) => self.services = Some(services),
                News::Connections(connections) => self.connections = connections,
                News::Startup(apps) => self.startup = apps,
                News::Past(from, to, frames) => self.past.take(from, to, frames),
                News::Specs(specs) => self.specs = specs,
                News::Applications(apps) => self.apps = apps,
                News::Done(Ok(())) => {
                    let text = self.t("Action effectuée", "Done");
                    self.say(text.to_owned(), false);
                }
                News::Done(Err(error)) => self.say(error, true),
            }
        }
    }

    pub fn export(&mut self, name: &str, extension: &str, text: &str) {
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

    fn title_bar(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        let bar = ui.max_rect();
        let handle = ui.interact(bar, Id::unique("title-bar"), Sense::click_and_drag());
        if handle.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        if handle.double_clicked() {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }
        logo(ui, pos2(bar.left() + 28., bar.center().y), 22.);
        let name = Rect::from_min_size(pos2(bar.left() + 50., bar.top()), vec2(80., bar.height()));
        text(
            ui,
            name,
            Align2::LEFT_CENTER,
            "Vigie",
            FontId::proportional(14.),
            p.ink,
        );

        let buttons = Rect::from_min_max(pos2(bar.right() - 132., bar.top()), bar.max);
        ui.scope_builder(UiBuilder::new().max_rect(buttons), |ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            ui.horizontal_top(|ui| {
                let ctx = ui.ctx().clone();
                let command = |command| ctx.send_viewport_cmd(command);
                let (small, large, close) = (
                    self.t("Réduire", "Minimize"),
                    self.t("Agrandir", "Maximize"),
                    self.t("Fermer", "Close"),
                );
                if caption_button(ui, Icon::Minus, small, false).clicked() {
                    command(ViewportCommand::Minimized(true));
                }
                if caption_button(ui, Icon::Square, large, false).clicked() {
                    command(ViewportCommand::Maximized(!maximized));
                }
                if caption_button(ui, Icon::X, close, true).clicked() {
                    command(ViewportCommand::Close);
                }
            });
        });

        let hint = match self.page {
            Page::Processes => self.t(
                "Rechercher un nom, un PID, une commande",
                "Search name, PID or command",
            ),
            Page::Services => self.t(
                "Rechercher un nom, une description",
                "Search name or description",
            ),
            Page::Startup => self.t("Rechercher un nom", "Search name"),
            Page::History => self.t("Rechercher un processus", "Search process"),
            Page::Connections => self.t(
                "Rechercher une adresse, un processus",
                "Search address or process",
            ),
            _ => return,
        };
        // Centered in the window, as long as the buttons leave it room.
        let room = (buttons.left() - name.right() - 16.).min(384.);
        let center = bar
            .center()
            .x
            .min(buttons.left() - 8. - room / 2.)
            .max(name.right() + room / 2.);
        let field = Rect::from_center_size(pos2(center, bar.center().y), vec2(room, 32.));
        ui.painter().rect(
            field,
            4.,
            p.control,
            Stroke::new(1., p.stroke),
            StrokeKind::Inside,
        );
        Icon::Search.paint(ui, field.left_center() + vec2(18., 0.), 15., p.ink_2);
        let keys = "Ctrl+F";
        let wide = room > 300.;
        let inside = Rect::from_min_max(
            field.min + vec2(34., 0.),
            field.max - vec2(if wide { 62. } else { 6. }, 0.),
        );
        let edit = TextEdit::singleline(&mut self.search)
            .id(Id::unique("search"))
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .hint_text(RichText::new(hint).color(p.ink_3));
        // One line of text, centered in the field.
        let line = Rect::from_center_size(inside.center(), vec2(inside.width(), 18.));
        let response = ui.put(line, edit);
        if wide {
            let key =
                Rect::from_center_size(pos2(field.right() - 32., field.center().y), vec2(48., 18.));
            let edge = Stroke::new(1., p.stroke_strong);
            ui.painter().rect_stroke(key, 3., edge, StrokeKind::Inside);
            text(
                ui,
                key,
                Align2::CENTER_CENTER,
                keys,
                FontId::proportional(11.),
                p.ink_3,
            );
        }
        if response.has_focus() {
            focus_ring(ui, field);
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::F)) {
            response.request_focus();
        }
    }

    fn show_page(&mut self, page: Page) {
        if self.page != page {
            self.page = page;
            self.search.clear();
            self.send(Job::Show(page));
        }
    }

    fn tabs(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        let bar = ui.max_rect();
        let tools = match self.page {
            Page::Processes => 210.,
            Page::Services => 120.,
            Page::Specs => 80.,
            _ => 0.,
        };
        let (left, right) = bar.split_left_right_at_x(bar.right() - tools);
        let pages = [
            (Page::Processes, "Processus", "Processes"),
            (Page::Performance, "Performances", "Performance"),
            (Page::Services, "Services", "Services"),
            (Page::Startup, "Démarrage", "Startup"),
            (Page::Connections, "Connexions", "Connections"),
            (Page::History, "Historique", "History"),
            (Page::Specs, "Spécifications", "Specifications"),
            (Page::Settings, "Paramètres", "Settings"),
            (Page::About, "À propos", "About"),
        ];
        let keys = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        ui.scope_builder(UiBuilder::new().max_rect(left), |ui| {
            ui.style_mut().spacing.scroll.bar_width = 0.;
            ScrollArea::horizontal().show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                ui.horizontal(|ui| {
                    for (index, ((page, fr, en), key)) in pages.into_iter().zip(keys).enumerate() {
                        let (on, name) = (self.page == page, self.t(fr, en));
                        let color = if on { p.ink } else { p.ink_2 };
                        let font = if on {
                            theme::semibold(13.)
                        } else {
                            theme::body()
                        };
                        let galley = ui.painter().layout_no_wrap(name.to_owned(), font, color);
                        // As wide as in bold: the tabs do not move when chosen.
                        let width = ui
                            .painter()
                            .layout_no_wrap(name.to_owned(), theme::semibold(13.), color)
                            .size()
                            .x
                            + 24.;
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(width, 32.), Sense::click());
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(egui::Role::Tab, true, on, name)
                        });
                        if response.hovered() && !on {
                            ui.painter().rect_filled(rect, 4., p.hover);
                        }
                        let at = rect.center() - galley.size() / 2.;
                        ui.painter().galley(at, galley, color);
                        if on {
                            let mark = Rect::from_center_size(
                                pos2(rect.center().x, rect.bottom() - 2.),
                                vec2(16., 3.),
                            );
                            ui.painter().rect_filled(mark, 1.5, p.accent);
                        }
                        if response.has_focus() {
                            focus_ring(ui, rect);
                        }
                        let pressed = ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, key));
                        let hint = format!("Ctrl+{}", index + 1);
                        if response.on_hover_text(hint).clicked() || pressed {
                            self.show_page(page);
                        }
                    }
                });
            });
        });
        let builder = UiBuilder::new()
            .max_rect(right)
            .layout(Layout::right_to_left(Align::Center));
        ui.scope_builder(builder, |ui| match self.page {
            Page::Processes => {
                let export = self.t("Exporter en CSV", "Export as CSV");
                if icon_button(ui, Icon::Download, export, false).clicked() {
                    self.export_processes();
                }
                let pane = self.t("Panneau de détails", "Details pane");
                if icon_button(ui, Icon::PanelRight, pane, self.pane).clicked() {
                    self.pane = !self.pane;
                }
                let views = [
                    (
                        View::Categories,
                        Some(Icon::LayoutGrid),
                        self.t("Par catégorie", "By category"),
                    ),
                    (
                        View::Tree,
                        Some(Icon::ListTree),
                        self.t("Arborescence", "Tree"),
                    ),
                    (View::List, Some(Icon::List), self.t("Liste", "List")),
                ];
                crate::widgets::segmented(ui, &mut self.view, &views);
            }
            Page::Services => self.service_tools(ui),
            Page::Specs => self.specs_tools(ui),
            _ => {}
        });
    }

    fn status(&mut self, ui: &mut Ui) {
        let (lang, p) = (self.lang, palette(ui));
        let bar = ui.max_rect();
        let version = concat!("v", env!("CARGO_PKG_VERSION"));
        let y = bar.center().y;
        let mut x = badge(ui, pos2(bar.left() + 4., y), version, p.ink_3, false) + 18.;

        // The right end first: what remains is for the figures and messages.
        let builder = UiBuilder::new()
            .max_rect(bar)
            .layout(Layout::right_to_left(Align::Center));
        let tools = ui.scope_builder(builder, |ui| {
            ui.spacing_mut().interact_size.y = 22.;
            ui.spacing_mut().button_padding.y = 2.;
            let rights = if self.snapshot.admin {
                self.t("Administrateur", "Administrator")
            } else {
                self.t("Utilisateur standard", "Standard user")
            };
            ui.label(RichText::new(rights).font(theme::small()).color(p.ink_2));
            let (icon, _) = ui.allocate_exact_size(vec2(14., 14.), Sense::hover());
            Icon::Shield.paint(ui, icon.center(), 13., p.ink_2);
            ui.add_space(8.);
            let (icon, name) = if self.paused {
                (Icon::Play, self.t("Reprendre", "Resume"))
            } else {
                (Icon::Pause, self.t("Mettre en pause", "Pause"))
            };
            let (rect, response) = ui.allocate_exact_size(vec2(24., 22.), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            if response.hovered() || response.has_focus() {
                ui.painter().rect_filled(rect, 4., p.hover_strong);
            }
            icon.paint(ui, rect.center(), 13., p.ink);
            if response.on_hover_text(name).clicked() {
                self.paused = !self.paused;
            }
            let every = |ms: u64| {
                let seconds = lang.number(ms as f64 / 1000., usize::from(!ms.is_multiple_of(1000)));
                format!("{} {seconds} s", lang.t("Toutes les", "Updates every"))
            };
            let shown = if self.paused {
                self.t("En pause", "Paused").to_owned()
            } else {
                every(self.settings.interval_ms)
            };
            let before = self.settings.interval_ms;
            combo("interval")
                .selected_text(RichText::new(shown).font(theme::small()))
                .show_ui(ui, |ui| {
                    for ms in INTERVALS {
                        ui.selectable_value(&mut self.settings.interval_ms, ms, every(ms));
                    }
                });
            if self.settings.interval_ms != before {
                self.paused = false;
                self.configure();
            }
            ui.min_rect().left()
        });
        let end = tools.inner - 12.;

        if let Some((message, error, _)) = &self.toast {
            let color = if *error { p.danger } else { p.ink };
            let place = Rect::from_min_max(pos2(x, bar.top()), pos2(end, bar.bottom()));
            text(
                ui,
                place,
                Align2::LEFT_CENTER,
                message,
                theme::body(),
                color,
            );
            return;
        }
        let s = &self.snapshot;
        let threads: usize = s.processes.iter().map(|process| process.threads).sum();
        for (name, value) in [
            (
                self.t("Processus", "Processes"),
                s.processes.len().to_string(),
            ),
            ("Threads", threads.to_string()),
            (self.t("En cache", "Cached"), lang.bytes(s.cached)),
            ("Swap", lang.bytes(s.swap_used)),
            (self.t("Actif depuis", "Up time"), lang.duration(s.uptime)),
        ] {
            let width = |text: &str| {
                let font = theme::small();
                let galley = ui.painter().layout_no_wrap(text.to_owned(), font, p.ink);
                galley.size().x
            };
            let whole = width(name) + 5. + width(&value);
            if x + whole > end {
                break;
            }
            let at = Rect::from_min_max(pos2(x, bar.top()), pos2(x + whole + 1., bar.bottom()));
            text(ui, at, Align2::LEFT_CENTER, name, theme::small(), p.ink_3);
            text(
                ui,
                at,
                Align2::RIGHT_CENTER,
                &value,
                theme::small(),
                p.ink_2,
            );
            x += whole + 20.;
        }
    }

    /// Without the system's frame, the window's own edges resize it.
    fn edges(&self, ctx: &egui::Context) {
        use ResizeDirection::{
            East, North, NorthEast, NorthWest, South, SouthEast, SouthWest, West,
        };
        let window = ctx.content_rect();
        let (at, pressed, free) = ctx.input(|i| {
            let view = i.viewport();
            let filled = view.maximized.unwrap_or(false) || view.fullscreen.unwrap_or(false);
            (i.pointer.hover_pos(), i.pointer.primary_pressed(), !filled)
        });
        let Some(at) = at.filter(|_| free) else {
            return;
        };
        const EDGE: f32 = 5.;
        let (west, east) = (at.x < window.left() + EDGE, at.x > window.right() - EDGE);
        let (north, south) = (at.y < window.top() + EDGE, at.y > window.bottom() - EDGE);
        let (direction, cursor) = match (north, south, west, east) {
            (true, _, true, _) => (NorthWest, CursorIcon::ResizeNorthWest),
            (true, _, _, true) => (NorthEast, CursorIcon::ResizeNorthEast),
            (_, true, true, _) => (SouthWest, CursorIcon::ResizeSouthWest),
            (_, true, _, true) => (SouthEast, CursorIcon::ResizeSouthEast),
            (true, ..) => (North, CursorIcon::ResizeNorth),
            (_, true, ..) => (South, CursorIcon::ResizeSouth),
            (_, _, true, _) => (West, CursorIcon::ResizeWest),
            (_, _, _, true) => (East, CursorIcon::ResizeEast),
            _ => return,
        };
        ctx.set_cursor_icon(cursor);
        if pressed {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }

    // ---- Dialogs -------------------------------------------------------------------

    fn language_dialog(&mut self, ctx: &egui::Context) {
        dialog(ctx, "language").show(ctx, |ui| {
            ui.set_width(400.);
            ui.vertical_centered(|ui| {
                ui.add_space(12.);
                let (place, _) = ui.allocate_exact_size(vec2(56., 56.), Sense::hover());
                logo(ui, place.center(), 56.);
                ui.add_space(6.);
                ui.label(RichText::new("Vigie").font(theme::semibold(20.)));
                ui.label("Choisissez votre langue");
                ui.weak("Choose your language");
                ui.add_space(12.);
            });
            ui.columns(2, |ui| {
                for (ui, (lang, name)) in ui
                    .iter_mut()
                    .zip([(Lang::Fr, "Français"), (Lang::En, "English")])
                {
                    let button = Button::new(RichText::new(name).size(16.))
                        .min_size(vec2(ui.available_width(), 48.));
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
        let modal = dialog(ctx, "question").show(ctx, |ui| {
            let p = palette(ui);
            ui.set_width(400.);
            ui.add_space(4.);
            ui.add(egui::Label::new(&question.text).wrap());
            ui.add_space(16.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button = Button::new(RichText::new(question.yes).color(p.on_accent));
                yes = ui.add(button.fill(p.accent)).clicked();
                no = ui.button(self.lang.t("Annuler", "Cancel")).clicked();
            });
        });
        if yes {
            if let Some(question) = self.question.take() {
                if matches!(question.job, Job::Forget) {
                    self.past.forget();
                }
                self.send(question.job);
            }
        } else if no || modal.should_close() {
            self.question = None;
        }
    }
}

impl eframe::App for Vigie {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.draw(ui);
    }
}

impl Vigie {
    fn draw(&mut self, ui: &mut Ui) {
        self.read_news();
        ui.ctx().set_theme(match self.settings.theme {
            Theme::System => egui::ThemePreference::System,
            Theme::Dark => egui::ThemePreference::Dark,
            Theme::Light => egui::ThemePreference::Light,
        });
        const SHOWN: Duration = Duration::from_secs(6);
        self.toast.take_if(|(_, _, since)| since.elapsed() > SHOWN);
        let p = palette(ui);
        let frame = |x, y| {
            Frame::new()
                .fill(p.window)
                .inner_margin(Margin::symmetric(x, y))
        };
        Panel::top("title")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(48.)
            .frame(frame(0, 0))
            .show(ui, |ui| self.title_bar(ui));
        Panel::top("tabs")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(38.)
            .frame(frame(13, 0))
            .show(ui, |ui| self.tabs(ui));
        Panel::bottom("status")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(31.)
            .frame(frame(13, 0))
            .show(ui, |ui| self.status(ui));
        CentralPanel::default()
            .frame(frame(13, 0))
            .show(ui, |ui| match self.page {
                Page::Processes => self.processes(ui),
                Page::Performance => self.performance(ui),
                Page::Services => self.service_list(ui),
                Page::Connections => self.connection_list(ui),
                Page::Startup => self.startup_list(ui),
                Page::History => self.past(ui),
                Page::Specs => self.specifications(ui),
                Page::Settings => self.preferences(ui),
                Page::About => self.about(ui),
            });
        let ctx = ui.ctx().clone();
        self.edges(&ctx);
        if self.ask_lang {
            self.language_dialog(&ctx);
        } else {
            self.question_dialog(&ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::Battery;
    use crate::sampler::{Disk, Network, Process};
    use eframe::egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Vec2};
    use std::sync::mpsc::channel;

    /// A window without a screen: what is drawn, and what is done to it.
    struct Window {
        ctx: egui::Context,
        app: Vigie,
        jobs: Receiver<Job>,
        size: Vec2,
    }

    impl Window {
        fn open(size: Vec2) -> Self {
            let ctx = egui::Context::default();
            egui_extras::install_image_loaders(&ctx);
            theme::install(&ctx);
            let (jobs, asked) = channel();
            let (tell, news) = channel();
            let mut app = Vigie::new(Settings::default(), Page::Processes, false, jobs, news);
            app.lang = Lang::Fr;
            let process = |pid: u32, name: &str| Process {
                pid,
                name: name.into(),
                user: "me".into(),
                cpu: 50. / pid as f32,
                memory: 3 << 30,
                started: 9,
                command: "é".repeat(700),
                ..Default::default()
            };
            tell.send(News::Snapshot(Box::new(Snapshot {
                user: "me".into(),
                cores: vec![10.; 40],
                memory_total: 8 << 30,
                disks: vec![Disk::default()],
                networks: vec![Network::default()],
                gpus: vec![Default::default()],
                battery: Some(Battery::default()),
                temperatures: vec![("x".into(), 50.); 3],
                processes: vec![process(1, "one"), process(2, "two")],
                ..Default::default()
            })))
            .unwrap();
            Self {
                ctx,
                app,
                jobs: asked,
                size,
            }
        }

        fn frame(&mut self, events: Vec<Event>) {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                events,
                ..Default::default()
            };
            let mut drawn = self.ctx.run_ui(input, |ui| self.app.draw(ui));
            // No graphics card is there to take the images.
            drawn.textures_delta.clear();
        }

        fn click(&mut self, at: Pos2) {
            self.frame(vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
        }
    }

    #[test]
    fn every_page_is_drawn_at_every_size() {
        for size in [
            vec2(300., 200.),
            vec2(700., 500.),
            vec2(1280., 800.),
            vec2(2560., 1440.),
        ] {
            let mut window = Window::open(size);
            for page in [
                Page::Processes,
                Page::Performance,
                Page::Services,
                Page::Startup,
                Page::Connections,
                Page::History,
                Page::Specs,
                Page::Settings,
                Page::About,
            ] {
                window.app.page = page;
                window.frame(Vec::new());
                window.frame(Vec::new());
            }
            window.app.page = Page::Performance;
            for device in ["cpu", "mem", "disk:", "net:", "gpu:0", "battery"] {
                window.app.device = device.into();
                window.app.by_core = device == "cpu";
                window.frame(Vec::new());
            }
        }
    }

    #[test]
    fn a_process_is_chosen_and_asked_about_before_it_ends() {
        let mut window = Window::open(vec2(1280., 800.));
        window.frame(Vec::new());
        window.frame(Vec::new());
        // The rows begin under the band and the header; the first is the category.
        let row = |index: f32| pos2(300., 276. + 15. + 30. * index);
        window.click(row(1.));
        assert_eq!(window.app.process, Some((1, 9)));
        // "Terminer", at the top of the details pane.
        window.click(pos2(1000., 306.));
        assert!(window.app.question.is_some());
        assert!(window.jobs.try_recv().is_err());
        window.app.question = None;
        window.click(row(1.));
        assert_eq!(window.app.process, None);
        // The category folds, and takes its rows with it.
        window.click(row(0.));
        assert!(window.app.flipped.contains("Background"));
    }

    #[test]
    fn the_history_is_asked_for_pinned_and_zoomed() {
        use crate::record::{Frame, Program};
        let mut window = Window::open(vec2(1280., 800.));
        window.app.page = Page::History;
        window.frame(Vec::new());
        let Ok(Job::Past(from, to)) = window.jobs.try_recv() else {
            panic!("the page asks for its frames");
        };
        assert_eq!(to - from, 300);
        let program = Program {
            name: "web".into(),
            cpu: 12.,
            memory: 1e9,
            ..Default::default()
        };
        let frame = |index: u64| Frame {
            time: from + index * 5,
            values: vec![Some(40.); 10],
            peak: 60.,
            programs: vec![program.clone()],
        };
        let frames = (0..60).filter(|index| !(20..30).contains(index)).map(frame);
        window.app.past.take(from, to, frames.collect());
        window.frame(Vec::new());
        // The only program, in the table under the curves.
        window.click(pos2(300., 555.));
        assert!(
            window.app.past.follows("web"),
            "{:?}",
            window.app.past.held()
        );
        window.click(pos2(700., 200.));
        let (pinned, zoomed) = window.app.past.held();
        assert!(pinned && !zoomed);
        window.frame(vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0., 200.),
            modifiers: Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        }]);
        (0..5).for_each(|_| window.frame(Vec::new()));
        assert!(window.app.past.held().1);
        // Back to live, at the right of the readings.
        window.click(pos2(1200., 102.));
        assert_eq!(window.app.past.held(), (false, false));
    }

    #[test]
    fn a_tab_changes_the_page_and_ctrl_f_the_field() {
        let mut window = Window::open(vec2(1280., 800.));
        window.frame(Vec::new());
        window.app.search = "x".into();
        window.click(pos2(150., 64.));
        assert_eq!(window.app.page, Page::Performance);
        assert!(window.app.search.is_empty());
        assert!(matches!(
            window.jobs.try_recv(),
            Ok(Job::Show(Page::Performance))
        ));
        window.app.page = Page::Services;
        window.frame(Vec::new());
        let key = |pressed| Event::Key {
            key: Key::F,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::CTRL | Modifiers::COMMAND,
        };
        window.frame(vec![key(true)]);
        window.frame(vec![key(false), Event::Text("ssh".into())]);
        assert_eq!(window.app.search, "ssh");
    }
}
