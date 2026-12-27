//! The computer's specifications: shown on their page, copied, saved, or
//! printed with `vigie --specs`. No serial number and no address is read.

use crate::i18n::Lang;
use crate::linux::{self, Gpu, read};
use std::path::Path;
use sysinfo::{Disks, System};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    System,
    Computer,
    Processor,
    Memory,
    Graphics,
    Storage,
    Network,
    Battery,
}

pub struct Section {
    pub part: Part,
    pub title: &'static str,
    pub rows: Vec<(&'static str, String)>,
}

/// Machine-readable values some makers leave as they came.
fn board(file: &str) -> Option<String> {
    read(Path::new("/sys/class/dmi/id").join(file)).filter(|text| {
        ![
            "To Be Filled By O.E.M.",
            "Default string",
            "System Product Name",
        ]
        .contains(&text.as_str())
    })
}

fn join(parts: [Option<String>; 2]) -> Option<String> {
    let text = parts.into_iter().flatten().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// systemd names wireless interfaces `wl…`, wired ones `en…` or `eth…`.
pub fn adapter(interface: &str, lang: Lang) -> &'static str {
    match interface.get(..2) {
        Some("wl") => "Wi-Fi",
        Some("en" | "et") => "Ethernet",
        Some("ww") => lang.t("Mobile", "Cellular"),
        _ => lang.t("Interface", "Interface"),
    }
}

pub fn collect(
    system: &System,
    disks: &Disks,
    gpus: &[Gpu],
    networks: &[(String, String)],
    lang: Lang,
) -> Vec<Section> {
    let t = |fr, en| lang.t(fr, en);
    let some = |rows: Vec<(&'static str, Option<String>)>| {
        rows.into_iter()
            .filter_map(|(name, value)| Some((name, value.filter(|v| !v.is_empty())?)))
            .collect()
    };
    let env = |name| std::env::var(name).ok();
    let cpu = system.cpus().first();
    let threads = system.cpus().len();
    let cores = System::physical_core_count().ok();
    let max_mhz = read("/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq")
        .and_then(|khz| khz.parse::<f64>().ok())
        .map(|khz| format!("{} GHz", lang.number(khz / 1e6, 2)));
    let mut sections = vec![
        Section {
            part: Part::System,
            title: t("Système", "System"),
            rows: some(vec![
                (
                    t("Distribution", "Distribution"),
                    System::long_os_version().ok(),
                ),
                (t("Noyau", "Kernel"), System::kernel_version().ok()),
                ("Architecture", Some(System::cpu_arch())),
                (t("Bureau", "Desktop"), env("XDG_CURRENT_DESKTOP")),
                (t("Session", "Session"), env("XDG_SESSION_TYPE")),
                (
                    t("Démarré depuis", "Up for"),
                    System::uptime().ok().map(|s| lang.duration(s)),
                ),
            ]),
        },
        Section {
            part: Part::Computer,
            title: t("Ordinateur", "Computer"),
            rows: some(vec![
                (
                    t("Modèle", "Model"),
                    join([board("sys_vendor"), board("product_name")]),
                ),
                (
                    t("Carte mère", "Motherboard"),
                    join([board("board_vendor"), board("board_name")]),
                ),
                ("BIOS", join([board("bios_version"), board("bios_date")])),
            ]),
        },
        Section {
            part: Part::Processor,
            title: t("Processeur", "Processor"),
            rows: some(vec![
                (
                    t("Modèle", "Model"),
                    cpu.map(|cpu| cpu.brand().trim().to_owned()),
                ),
                (
                    t("Cœurs / threads", "Cores / threads"),
                    Some(match cores {
                        Some(cores) => format!("{cores} / {threads}"),
                        None => threads.to_string(),
                    }),
                ),
                (t("Fréquence maximale", "Maximum clock"), max_mhz),
                (
                    t("Gouverneur", "Governor"),
                    read("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor"),
                ),
            ]),
        },
        Section {
            part: Part::Memory,
            title: t("Mémoire", "Memory"),
            rows: some(vec![
                ("RAM", Some(lang.bytes(system.total_memory()))),
                (
                    "Swap",
                    (system.total_swap() > 0).then(|| lang.bytes(system.total_swap())),
                ),
            ]),
        },
    ];
    sections.push(Section {
        part: Part::Graphics,
        title: t("Graphismes", "Graphics"),
        rows: gpus
            .iter()
            .map(|gpu| {
                let memory = gpu.memory_total.map(|n| format!(" · {}", lang.bytes(n)));
                ("GPU", format!("{}{}", gpu.name, memory.unwrap_or_default()))
            })
            .collect(),
    });
    // One line per device: btrfs subvolumes are the same disk mounted again.
    let mut seen = std::collections::HashSet::new();
    sections.push(Section {
        part: Part::Storage,
        title: t("Stockage", "Storage"),
        rows: disks
            .iter()
            // Containers mount their layers as volumes without a size.
            .filter(|disk| disk.total_space() > 0 && seen.insert(disk.name().to_owned()))
            .map(|disk| {
                (
                    t("Volume", "Volume"),
                    format!(
                        "{} · {} · {}",
                        disk.mount_point().display(),
                        disk.file_system().to_string_lossy(),
                        lang.bytes(disk.total_space())
                    ),
                )
            })
            .collect(),
    });
    sections.push(Section {
        part: Part::Network,
        title: t("Réseau", "Network"),
        rows: networks
            .iter()
            .map(|(interface, model)| (adapter(interface, lang), model.clone()))
            .collect(),
    });
    // The disks themselves, before the volumes on them.
    if let Some(storage) = sections.iter_mut().find(|s| s.part == Part::Storage) {
        let found = linux::disks().into_iter().map(|disk| {
            let size = lang.bytes(disk.size);
            let text = format!("{} · {} · {size}", disk.model, disk.kind);
            (t("Disque", "Disk"), text)
        });
        storage.rows.splice(0..0, found);
    }
    if let Some(path) = linux::battery_dir() {
        let number = |file: &str| read(path.join(file))?.parse::<f64>().ok();
        let pair = |now, design| Some(number(now)? / number(design)? * 100.);
        let health = pair("energy_full", "energy_full_design")
            .or_else(|| pair("charge_full", "charge_full_design"))
            .filter(|health| health.is_finite());
        sections.push(Section {
            part: Part::Battery,
            title: t("Batterie", "Battery"),
            rows: some(vec![
                (
                    "Charge",
                    number("capacity").map(|n| lang.percent(n as f32, 0)),
                ),
                (
                    t("Santé", "Health"),
                    health.map(|n| lang.percent(n as f32, 0)),
                ),
                (
                    "Cycles",
                    read(path.join("cycle_count")).filter(|n| n != "0"),
                ),
            ]),
        });
    }
    sections.retain(|section| !section.rows.is_empty());
    sections
}

pub fn markdown(sections: &[Section], lang: Lang) -> String {
    let mut out = format!("# {}\n", lang.t("Spécifications", "Specifications"));
    for section in sections {
        out += &format!("\n## {}\n\n", section.title);
        for (name, value) in &section.rows {
            out += &format!("- **{name}** : {value}\n");
        }
    }
    if lang == Lang::En {
        out = out.replace("** : ", "**: ");
    }
    out
}
