//! The Services, Startup and Connections pages.

use crate::app::{Question, Vigie, by_text, directed};
use crate::linux::{Connection, Service, ServiceAction};
use crate::sampler::Job;
use crate::table::{self, column};
use crate::theme::{self, palette};
use crate::widgets::{Icon, card, icon_button, text, toggle_at};
use eframe::egui::{Align2, Rect, Stroke, Ui, UiBuilder, pos2, vec2};
use std::collections::HashMap;

/// A page that is one card: the list, and a line under it.
fn page<R>(ui: &mut Ui, left: &str, right: &str, list: impl FnOnce(&mut Ui) -> R) -> R {
    let p = palette(ui);
    let whole = ui.available_rect_before_wrap();
    ui.advance_cursor_after_rect(whole);
    ui.painter().add(card(p).paint(whole));
    let (above, foot) = whole.split_top_bottom_at_y(whole.bottom() - 30.);
    ui.painter()
        .hline(foot.x_range(), foot.top(), Stroke::new(1., p.stroke));
    let foot = foot.shrink2(vec2(13., 0.));
    let shown = text(ui, foot, Align2::LEFT_CENTER, left, theme::small(), p.ink_2);
    let rest = foot.with_min_x(shown.right() + 24.);
    text(
        ui,
        rest,
        Align2::RIGHT_CENTER,
        right,
        theme::small(),
        p.ink_2,
    );
    let builder = UiBuilder::new().max_rect(above.shrink(1.));
    ui.scope_builder(builder, list).inner
}

impl Vigie {
    fn chosen_service(&self) -> Option<Service> {
        let Some(Ok(services)) = &self.services else {
            return None;
        };
        let (name, user) = self.service.as_ref()?;
        let mut all = services.iter();
        all.find(|s| s.name == *name && s.user == *user).cloned()
    }

    /// The buttons beside the tabs, from the right.
    pub fn service_tools(&mut self, ui: &mut Ui) {
        let chosen = self.chosen_service();
        let mut act = None;
        ui.add_enabled_ui(chosen.is_some(), |ui| {
            for (icon, fr, en, action) in [
                (
                    Icon::RotateCw,
                    "Redémarrer",
                    "Restart",
                    ServiceAction::Restart,
                ),
                (Icon::Square, "Arrêter", "Stop", ServiceAction::Stop),
                (Icon::Play, "Démarrer", "Start", ServiceAction::Start),
            ] {
                let name = self.t(fr, en);
                if icon_button(ui, icon, name, false).clicked() {
                    act = Some((action, name));
                }
            }
        });
        let (Some((action, verb)), Some(service)) = (act, chosen) else {
            return;
        };
        let text = format!("{verb} {} ?", service.name);
        let job = Job::Service(service, action);
        if action == ServiceAction::Start {
            self.send(job);
        } else {
            self.question = Some(Question {
                text,
                yes: verb,
                job,
            });
        }
    }

    pub fn service_list(&mut self, ui: &mut Ui) {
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
            Some(Ok(services)) => services,
        };
        let p = palette(ui);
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
            column(self.t("État", "Status"), 160., false),
            column(self.t("Portée", "Scope"), 110., false),
            column(self.t("Description", "Description"), 0., false),
        ];
        let lang = self.lang;
        let scope = |s: &Service| {
            if s.user {
                lang.t("Utilisateur", "User")
            } else {
                lang.t("Système", "System")
            }
        };
        // systemd's words for the states seen most; the others stay as they are.
        let state = |s: &Service| match (s.active.as_str(), s.sub.as_str()) {
            ("active", "running") => lang.t("En cours", "Running").to_owned(),
            ("active", "exited") => lang.t("Terminé", "Finished").to_owned(),
            ("inactive", "dead") => lang.t("Arrêté", "Stopped").to_owned(),
            ("failed", _) => lang.t("Échec", "Failed").to_owned(),
            (active, sub) => format!("{active} ({sub})"),
        };
        let name = |s: &Service| s.name.trim_end_matches(".service").to_owned();
        let running = services.iter().filter(|s| s.sub == "running").count();
        let left = format!(
            "{running} {} {} {}",
            self.t("sur", "of"),
            services.len(),
            self.t("en cours", "running")
        );
        let right = self.t(
            "Un service système peut demander le mot de passe d’un administrateur.",
            "A system service may ask for an administrator's password.",
        );
        let clicked = page(ui, &left, right, |ui| {
            table::show(
                ui,
                "services",
                &columns,
                &[],
                &mut self.sorts[1],
                rows.len(),
                |row| self.service.as_ref() == Some(&(rows[row].name.clone(), rows[row].user)),
                |row| {
                    let s = rows[row];
                    format!("{}, {}, {}, {}", name(s), state(s), scope(s), s.description)
                },
                |ui, row, cells| {
                    let s = rows[row];
                    table::put(ui, cells[0], &name(s), false, theme::body(), p.ink);
                    let color = match (s.active.as_str(), s.sub.as_str()) {
                        ("failed", _) => p.danger,
                        ("active", "running") => p.network,
                        _ => p.ink_3,
                    };
                    let place = table::inner(cells[1]);
                    let dot = pos2(place.left() + 4., place.center().y);
                    ui.painter().circle_filled(dot, 3.5, color);
                    let place = place.with_min_x(dot.x + 10.);
                    text(
                        ui,
                        place,
                        Align2::LEFT_CENTER,
                        &state(s),
                        theme::body(),
                        p.ink,
                    );
                    table::put(ui, cells[2], scope(s), false, theme::body(), p.ink_2);
                    table::put(ui, cells[3], &s.description, false, theme::body(), p.ink_3);
                },
            )
        });
        if let Some(row) = clicked {
            self.service = Some((rows[row].name.clone(), rows[row].user));
        }
    }

    pub fn connection_list(&mut self, ui: &mut Ui) {
        let p = palette(ui);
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
                0 => by_text(name(a), name(b)),
                1 => a.pid.cmp(&b.pid),
                2 => a.protocol.cmp(b.protocol),
                3 => a.state.cmp(b.state),
                4 => a.local.cmp(&b.local),
                _ => a.remote.cmp(&b.remote),
            };
            directed(order, sort).then(a.local.cmp(&b.local))
        });
        let columns = [
            column(self.t("Processus", "Process"), 220., false),
            column("PID", 80., true),
            column(self.t("Protocole", "Protocol"), 100., false),
            column(self.t("État", "Status"), 140., false),
            column(self.t("Adresse locale", "Local address"), 260., false),
            column(self.t("Adresse distante", "Remote address"), 0., false),
        ];
        let pid = |c: &Connection| c.pid.map_or("–".into(), |pid| pid.to_string());
        let open = rows.iter().filter(|c| c.state == "ESTABLISHED").count();
        let left = format!(
            "{} {} · {open} {}",
            rows.len(),
            self.t("connexions", "connections"),
            self.t("établies", "established")
        );
        let right = self.t(
            "Les processus des autres utilisateurs ne sont pas nommés.",
            "Other users' processes are not named.",
        );
        page(ui, &left, right, |ui| {
            table::show(
                ui,
                "connections",
                &columns,
                &[],
                &mut self.sorts[2],
                rows.len(),
                |_| false,
                |row| {
                    let c = rows[row];
                    let (name, protocol, state) = (name(c), c.protocol, c.state);
                    format!("{name}, {protocol}, {state}, {}, {}", c.local, c.remote)
                },
                |ui, row, cells| {
                    let c = rows[row];
                    let state = if c.state == "ESTABLISHED" {
                        p.network
                    } else {
                        p.ink_2
                    };
                    let put = |cell: usize, text: &str, right, font, color| {
                        table::put(ui, cells[cell], text, right, font, color);
                    };
                    put(0, name(c), false, theme::body(), p.ink);
                    put(1, &pid(c), true, theme::body(), p.ink_3);
                    put(2, c.protocol, false, theme::body(), p.ink_2);
                    put(3, c.state, false, theme::small(), state);
                    put(4, &c.local.to_string(), false, theme::mono(), p.ink_2);
                    put(5, &c.remote.to_string(), false, theme::mono(), p.ink_2);
                },
            )
        });
    }

    pub fn startup_list(&mut self, ui: &mut Ui) {
        let (lang, p) = (self.lang, palette(ui));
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
            column(self.t("Nom", "Name"), 300., false),
            column(self.t("État", "Status"), 150., false),
            column(self.t("Portée", "Scope"), 130., false),
            column(self.t("Commande", "Command"), 0., false),
        ];
        let state = |on| {
            if on {
                lang.t("Activé", "Enabled")
            } else {
                lang.t("Désactivé", "Disabled")
            }
        };
        let left = format!(
            "{} {} {} {}",
            self.startup.iter().filter(|app| app.enabled).count(),
            self.t("sur", "of"),
            self.startup.len(),
            self.t("activés", "enabled")
        );
        let right = self.t(
            "Entrées XDG. Les programmes lancés par la configuration de Hyprland ou de Sway n’y figurent pas.",
            "XDG entries. Programs started by the Hyprland or Sway configuration are not among them.",
        );
        let mut switch = None;
        page(ui, &left, right, |ui| {
            table::show(
                ui,
                "startup",
                &columns,
                &[],
                &mut self.sorts[3],
                rows.len(),
                |_| false,
                |row| format!("{}, {}", rows[row].name, state(rows[row].enabled)),
                |ui, row, cells| {
                    let app = rows[row];
                    let color = if app.enabled { p.ink } else { p.ink_2 };
                    let place = table::inner(cells[0]);
                    let icon = pos2(place.left() + 8., place.center().y);
                    Icon::AppWindow.paint(ui, icon, 15., p.ink_2);
                    let place = place.with_min_x(icon.x + 16.);
                    text(
                        ui,
                        place,
                        Align2::LEFT_CENTER,
                        &app.name,
                        theme::body(),
                        color,
                    );
                    let place = table::inner(cells[1]);
                    let center = pos2(place.left() + 14., place.center().y);
                    let id = ui.scope_id().with(("startup", &app.file));
                    if toggle_at(ui, center, id, app.enabled, &app.name) {
                        switch = Some(app.clone());
                    }
                    let place: Rect = place.with_min_x(center.x + 22.);
                    let shown = state(app.enabled);
                    text(ui, place, Align2::LEFT_CENTER, shown, theme::body(), color);
                    let scope = if app.system {
                        lang.t("Système", "System")
                    } else {
                        lang.t("Utilisateur", "User")
                    };
                    table::put(ui, cells[2], scope, false, theme::body(), p.ink_2);
                    table::put(ui, cells[3], &app.command, false, theme::mono(), p.ink_3);
                },
            )
        });
        if let Some(app) = switch {
            let enabled = !app.enabled;
            self.send(Job::Startup(app, enabled));
        }
    }
}
