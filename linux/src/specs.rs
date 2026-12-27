//! The computer's specifications: shown on their page, copied, saved, or
//! printed with `vigie --specs`. No serial number and no address is read.

use crate::i18n::Lang;
use crate::linux::{Gpu, read};
use std::path::Path;
use sysinfo::{Disks, System};

pub struct Section {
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

pub fn collect(system: &System, disks: &Disks, gpus: &[Gpu], lang: Lang) -> Vec<Section> {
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
        title: t("Stockage", "Storage"),
        rows: disks
            .iter()
            .filter(|disk| seen.insert(disk.name().to_owned()))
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
    let battery = std::fs::read_dir("/sys/class/power_supply")
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| read(path.join("type")).as_deref() == Some("Battery"));
    if let Some(path) = battery {
        let number = |file: &str| read(path.join(file))?.parse::<f64>().ok();
        let pair = |now, design| Some(number(now)? / number(design)? * 100.);
        let health = pair("energy_full", "energy_full_design")
            .or_else(|| pair("charge_full", "charge_full_design"))
            .filter(|health| health.is_finite());
        sections.push(Section {
            title: t("Batterie", "Battery"),
            rows: some(vec![
                (
                    "Charge",
                    number("capacity").map(|n| format!("{} %", lang.number(n, 0))),
                ),
                (
                    t("Santé", "Health"),
                    health.map(|n| format!("{} %", lang.number(n, 0))),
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
