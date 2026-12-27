//! The Specifications, Settings and About pages.

use crate::app::{INTERVALS, Question, Vigie};
use crate::i18n::Lang;
use crate::sampler::Job;
use crate::settings::Theme;
use crate::specs::{self, Part};
use crate::theme::{self, palette};
use crate::widgets::{
    Icon, card, combo, fact, icon_button, logo, rail_item, segmented, text, toggle,
};
use eframe::egui::{
    self, Align, Align2, Id, Layout, Margin, Rect, RichText, ScrollArea, Sense, Slider, Ui,
    UiBuilder, pos2, vec2,
};

/// A setting: what it is at the left of its card, its control at the right.
fn setting(ui: &mut Ui, icon: Icon, name: &str, about: &str, control: impl FnOnce(&mut Ui)) {
    let p = palette(ui);
    card(p)
        .inner_margin(Margin::symmetric(16, 0))
        .show(ui, |ui| {
            let size = vec2(ui.available_width(), 66.);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            Icon::paint(icon, ui, rect.left_center() + vec2(10., 0.), 18., p.ink);
            let builder = UiBuilder::new()
                .max_rect(rect.with_min_x(rect.left() + 36.))
                .layout(Layout::right_to_left(Align::Center));
            let used = ui.scope_builder(builder, |ui| {
                control(ui);
                ui.min_rect().left()
            });
            let words = Rect::from_min_max(
                pos2(rect.left() + 36., rect.top()),
                pos2(used.inner - 12., rect.bottom()),
            );
            if about.is_empty() {
                text(ui, words, Align2::LEFT_CENTER, name, theme::body(), p.ink);
            } else {
                let (above, below) = words.split_top_bottom_at_y(words.center().y);
                text(ui, above, Align2::LEFT_BOTTOM, name, theme::body(), p.ink);
                let below = below.translate(vec2(0., 2.));
                text(ui, below, Align2::LEFT_TOP, about, theme::small(), p.ink_2);
            }
        });
}

impl Vigie {
    /// The buttons beside the tabs, from the right.
    pub fn specs_tools(&mut self, ui: &mut Ui) {
        let save = self.t("Enregistrer en Markdown", "Save as Markdown");
        if icon_button(ui, Icon::Download, save, false).clicked() {
            let text = specs::markdown(&self.specs, self.lang);
            self.export("specs", "md", &text);
        }
        let copy = self.t("Copier", "Copy");
        if icon_button(ui, Icon::Copy, copy, false).clicked() {
            ui.ctx().copy_text(specs::markdown(&self.specs, self.lang));
            let done = self.t("Copié", "Copied");
            self.say(done.to_owned(), false);
        }
    }

    pub fn specifications(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        if self.specs.is_empty() {
            ui.spinner();
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let count = if ui.available_width() > 820. { 2 } else { 1 };
            ui.columns(count, |columns| {
                // Each card goes to the shorter column.
                let mut heights = vec![0; count];
                for section in &self.specs {
                    let at = (0..count).min_by_key(|i| heights[*i]).unwrap_or(0);
                    heights[at] += section.rows.len() + 2;
                    let ui = &mut columns[at];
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
                    card(p)
                        .inner_margin(Margin::symmetric(16, 12))
                        .show(ui, |ui| {
                            let size = vec2(ui.available_width(), 34.);
                            let (head, _) = ui.allocate_exact_size(size, Sense::hover());
                            let tile = Rect::from_min_size(head.min, vec2(28., 28.));
                            ui.painter()
                                .rect_filled(tile, 6., color.gamma_multiply(0.2));
                            icon.paint(ui, tile.center(), 15., color);
                            let name = Rect::from_min_max(
                                pos2(tile.right() + 10., tile.top()),
                                pos2(head.right(), tile.bottom()),
                            );
                            let font = theme::semibold(14.);
                            text(ui, name, Align2::LEFT_CENTER, section.title, font, p.ink);
                            ui.spacing_mut().item_spacing.y = 0.;
                            for (name, value) in &section.rows {
                                fact(ui, name, value);
                            }
                        });
                    ui.add_space(4.);
                }
            });
            let note = self.t(
                "Ni numéro de série ni adresse n’est lu.",
                "No serial number and no address is read.",
            );
            ui.label(RichText::new(note).font(theme::small()).color(p.ink_3));
        });
    }

    pub fn preferences(&mut self, ui: &mut Ui) {
        let before = self.settings.clone();
        let p = palette(ui);
        let whole = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(whole);
        // Argus keeps this page at a readable width, in the middle.
        let middle = Rect::from_center_size(
            whole.center(),
            vec2(whole.width().min(1130.), whole.height()),
        );
        let sections = [
            (
                Icon::Globe,
                self.t("Langue et apparence", "Language and appearance"),
            ),
            (Icon::Timer, self.t("Données", "Data")),
            self.history_section(),
            (Icon::Bell, self.t("Alertes", "Alerts")),
        ];
        let current = Id::unique("settings-section");
        let mut place: usize = ui.data(|d| d.get_temp(current).unwrap_or(0));
        let mut asked = None;
        let mut page = middle;
        if middle.width() > 700. {
            let (rail, rest) = middle.split_left_right_at_x(middle.left() + 204.);
            page = rest.with_min_x(rest.left() + 32.);
            ui.scope_builder(UiBuilder::new().max_rect(rail), |ui| {
                ui.spacing_mut().item_spacing.y = 2.;
                for (index, (icon, name)) in sections.iter().enumerate() {
                    let on = index == place;
                    let (rect, response) = rail_item(ui, 36., on, name);
                    let color = if on { p.ink } else { p.ink_2 };
                    icon.paint(ui, rect.left_center() + vec2(22., 0.), 16., color);
                    let words = rect.with_min_x(rect.left() + 40.);
                    text(ui, words, Align2::LEFT_CENTER, name, theme::body(), color);
                    if response.clicked() {
                        place = index;
                        asked = Some(index);
                    }
                }
            });
            ui.data_mut(|d| d.insert_temp(current, place));
        }
        ui.scope_builder(UiBuilder::new().max_rect(page), |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                let heading = |ui: &mut Ui, index: usize| {
                    if index > 0 {
                        ui.add_space(14.);
                    }
                    let name = RichText::new(sections[index].1).font(theme::semibold(14.));
                    let response = ui.label(name.color(p.ink));
                    if asked == Some(index) {
                        response.scroll_to_me(Some(Align::TOP));
                    }
                    ui.add_space(4.);
                };

                heading(ui, 0);
                let mut lang = self.lang;
                let name = self.t("Langue d’affichage", "Display language");
                setting(ui, Icon::Globe, name, "", |ui| {
                    combo("language")
                        .width(140.)
                        .selected_text(self.t("Français", "English"))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut lang, Lang::Fr, "Français");
                            ui.selectable_value(&mut lang, Lang::En, "English");
                        });
                });
                if lang != self.lang {
                    self.set_lang(lang);
                }
                let name = self.t("Demander la langue", "Ask for the language");
                let about = self.t(
                    "Français ou anglais, à chaque lancement.",
                    "French or English, at every start.",
                );
                setting(ui, Icon::Languages, name, about, |ui| {
                    toggle(ui, &mut self.settings.ask_lang, name);
                });
                let themes = [
                    (
                        Theme::System,
                        None,
                        self.t("Comme le système", "Same as system"),
                    ),
                    (Theme::Light, None, self.t("Clair", "Light")),
                    (Theme::Dark, None, self.t("Sombre", "Dark")),
                ];
                setting(ui, Icon::Contrast, self.t("Thème", "Theme"), "", |ui| {
                    segmented(ui, &mut self.settings.theme, &themes);
                });

                heading(ui, 1);
                let lang = self.lang;
                let seconds = |ms: u64| {
                    let digits = usize::from(!ms.is_multiple_of(1000));
                    format!("{} s", lang.number(ms as f64 / 1000., digits))
                };
                let name = self.t("Actualisation", "Refresh");
                let about = self.t(
                    "Temps entre deux relevés des processus et du matériel.",
                    "Time between two readings of the processes and the hardware.",
                );
                setting(ui, Icon::Timer, name, about, |ui| {
                    combo("refresh")
                        .width(110.)
                        .selected_text(seconds(self.settings.interval_ms))
                        .show_ui(ui, |ui| {
                            for ms in INTERVALS {
                                let interval = &mut self.settings.interval_ms;
                                ui.selectable_value(interval, ms, seconds(ms));
                            }
                        });
                });

                heading(ui, 2);
                let name = self.t("Enregistrer l’historique", "Record the history");
                let about = self.t(
                    "Tant que Vigie est ouverte : mesures et noms des programmes, sur ce disque seulement.",
                    "While Vigie is open: readings and names of programs, on this disk only.",
                );
                setting(ui, Icon::History, name, about, |ui| {
                    toggle(ui, &mut self.settings.record, name);
                });
                let days = |days: u64| {
                    let unit = if days > 1 {
                        lang.t("jours", "days")
                    } else {
                        lang.t("jour", "day")
                    };
                    format!("{days} {unit}")
                };
                let name = self.t("Durée de conservation", "Keep for");
                let about = self.t(
                    "Les jours plus anciens sont supprimés.",
                    "Older days are deleted.",
                );
                setting(ui, Icon::Timer, name, about, |ui| {
                    combo("keep-days")
                        .width(110.)
                        .selected_text(days(self.settings.keep_days))
                        .show_ui(ui, |ui| {
                            for count in [1, 3, 7, 30] {
                                let kept = &mut self.settings.keep_days;
                                ui.selectable_value(kept, count, days(count));
                            }
                        });
                });
                let used = lang.bytes(self.past.size());
                let about = format!("{} {used}", self.t("Taille :", "Size:"));
                let name = self.t("Fichiers de l’historique", "History files");
                let delete = self.t("Supprimer", "Delete");
                setting(ui, Icon::Trash, name, &about, |ui| {
                    if ui.button(delete).clicked() {
                        let text = self.t(
                            "Supprimer tout l’historique enregistré ? Il ne pourra pas être retrouvé.",
                            "Delete the whole recorded history? It cannot be recovered.",
                        );
                        self.question = Some(Question {
                            text: text.to_owned(),
                            yes: delete,
                            job: Job::Forget,
                        });
                    }
                });

                heading(ui, 3);
                let name = self.t("Notifications d’alerte", "Alert notifications");
                let about = self.t(
                    "Prévenir quand une mesure reste au-dessus de son seuil.",
                    "Notify when a reading stays above its limit.",
                );
                setting(ui, Icon::Bell, name, about, |ui| {
                    toggle(ui, &mut self.settings.alerts, name);
                });
                let names = [
                    self.t("Seuil du processeur", "Processor limit"),
                    self.t("Seuil de la mémoire", "Memory limit"),
                    self.t("Seuil de la température", "Temperature limit"),
                ];
                let percent = self.t(" %", "%");
                let on = self.settings.alerts;
                let s = &mut self.settings;
                for (icon, name, value, unit) in [
                    (Icon::Cpu, names[0], &mut s.alert_cpu, percent),
                    (Icon::MemoryStick, names[1], &mut s.alert_memory, percent),
                    (Icon::Thermometer, names[2], &mut s.alert_temperature, " °C"),
                ] {
                    setting(ui, icon, name, "", |ui| {
                        let slider = Slider::new(value, 40.0..=100.)
                            .suffix(unit)
                            .step_by(1.)
                            .fixed_decimals(0);
                        ui.add_enabled(on, slider);
                    });
                }
                ui.add_space(12.);
            });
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

    pub fn about(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        ui.vertical_centered(|ui| {
            ui.set_max_width(560.);
            ui.add_space(36.);
            let (place, _) = ui.allocate_exact_size(vec2(88., 88.), Sense::hover());
            logo(ui, place.center(), 88.);
            ui.add_space(8.);
            ui.label(RichText::new("Vigie").font(theme::semibold(26.)).color(p.ink));
            let version = concat!("Version ", env!("CARGO_PKG_VERSION"), " · Linux");
            ui.label(RichText::new(version).color(p.ink_2));
            ui.add_space(16.);
            ui.add(
                egui::Label::new(self.t(
                    "Processus, performances, services, démarrage, connexions et spécifications de votre ordinateur, en français ou en anglais.",
                    "Your computer's processes, performance, services, startup apps, connections and specifications, in French or English.",
                ))
                .wrap(),
            );
            ui.add_space(12.);
            ui.add(
                egui::Label::new(RichText::new(self.t(
                    "Vigie est un logiciel libre (AGPL-3.0-or-later). Il dérive d’Argus, de Ray-lea et de ses contributeurs, dont il reprend le design.",
                    "Vigie is free software (AGPL-3.0-or-later). It derives from Argus, by Ray-lea and its contributors, and keeps its design.",
                )).color(p.ink_2))
                .wrap(),
            );
            ui.add_space(12.);
            ui.hyperlink_to("github.com/Jimo0x/Vigie", "https://github.com/Jimo0x/Vigie");
            ui.hyperlink_to("github.com/Ray-lea/Argus", "https://github.com/Ray-lea/Argus");
            ui.add_space(12.);
            let fonts = "Selawik, Cascadia Mono (OFL-1.1) · Lucide (ISC) · egui (MIT, Apache-2.0)";
            ui.label(RichText::new(fonts).font(theme::small()).color(p.ink_3));
        });
    }
}
