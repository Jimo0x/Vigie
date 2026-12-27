//! What sysinfo does not give: sockets, systemd units, startup apps and the
//! graphics cards, read from /proc, /sys and the distribution's own tools.

use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::{fs, io};

/// A file of /sys or /proc without its line end; None when absent or empty.
pub fn read(path: impl AsRef<Path>) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The output of a program that succeeded; its error text otherwise.
pub fn output(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .env("LC_ALL", "C.UTF-8")
        .output()
        .map_err(|error| format!("{program}: {error}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let text = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        Err(if text.is_empty() {
            format!("{program}: {}", out.status)
        } else {
            text
        })
    }
}

// ---- Connections -----------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Connection {
    pub protocol: &'static str,
    pub local: SocketAddr,
    pub remote: SocketAddr,
    pub state: &'static str,
    /// None when the socket belongs to another user's process.
    pub pid: Option<u32>,
}

/// `0100007F:1F90`: each 32-bit word of the address is in the machine's order.
fn socket_address(text: &str) -> Option<SocketAddr> {
    let (address, port) = text.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let mut bytes = Vec::with_capacity(16);
    for word in address.as_bytes().chunks(8) {
        let word = u32::from_str_radix(std::str::from_utf8(word).ok()?, 16).ok()?;
        bytes.extend(word.to_ne_bytes());
    }
    let ip = match bytes.len() {
        4 => IpAddr::V4(Ipv4Addr::from(<[u8; 4]>::try_from(bytes).ok()?)),
        16 => IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?)),
        _ => return None,
    };
    Some(SocketAddr::new(ip, port))
}

fn socket_state(protocol: &str, code: &str) -> &'static str {
    if protocol.starts_with("UDP") {
        return "";
    }
    match code {
        "01" => "ESTABLISHED",
        "02" => "SYN_SENT",
        "03" => "SYN_RECV",
        "04" => "FIN_WAIT1",
        "05" => "FIN_WAIT2",
        "06" => "TIME_WAIT",
        "07" => "CLOSE",
        "08" => "CLOSE_WAIT",
        "09" => "LAST_ACK",
        "0A" => "LISTEN",
        "0B" => "CLOSING",
        _ => "?",
    }
}

fn parse_sockets(
    text: &str,
    protocol: &'static str,
    owners: &HashMap<u64, u32>,
) -> Vec<Connection> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            Some(Connection {
                protocol,
                local: socket_address(fields.get(1)?)?,
                remote: socket_address(fields.get(2)?)?,
                state: socket_state(protocol, fields.get(3)?),
                pid: owners.get(&fields.get(9)?.parse().ok()?).copied(),
            })
        })
        .collect()
}

/// What the processes this user may look into hold open.
#[derive(Default)]
pub struct OpenFiles {
    /// Socket inode to process.
    pub sockets: HashMap<u64, u32>,
    /// The kernel's account of each graphics card a process opened.
    pub cards: Vec<(u32, PathBuf)>,
}

pub fn open_files() -> OpenFiles {
    let mut open = OpenFiles::default();
    for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse().ok()) else {
            continue;
        };
        let files = fs::read_dir(entry.path().join("fd"));
        for file in files.into_iter().flatten().flatten() {
            let Ok(link) = fs::read_link(file.path()) else {
                continue;
            };
            let link = link.to_string_lossy();
            if let Some(inode) = link.strip_prefix("socket:[") {
                if let Ok(inode) = inode.trim_end_matches(']').parse() {
                    open.sockets.insert(inode, pid);
                }
            } else if link.starts_with("/dev/dri/") {
                let info = entry.path().join("fdinfo").join(file.file_name());
                open.cards.push((pid, info));
            }
        }
    }
    open
}

pub fn connections() -> Vec<Connection> {
    let owners = open_files().sockets;
    [
        ("tcp", "TCP"),
        ("tcp6", "TCPv6"),
        ("udp", "UDP"),
        ("udp6", "UDPv6"),
    ]
    .into_iter()
    .flat_map(|(file, protocol)| {
        let text = fs::read_to_string(format!("/proc/net/{file}")).unwrap_or_default();
        parse_sockets(&text, protocol, &owners)
    })
    .collect()
}

// ---- Services ----------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Service {
    pub name: String,
    pub active: String,
    pub sub: String,
    pub description: String,
    /// A unit of the user's own manager, not the system's.
    pub user: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceAction {
    Start,
    Stop,
    Restart,
}

/// `systemctl list-units --plain --no-legend`: UNIT LOAD ACTIVE SUB DESCRIPTION.
/// The plain form, since `--output=json` needs systemd 246 or later.
fn parse_units(text: &str, user: bool) -> Vec<Service> {
    text.lines()
        .filter_map(|line| {
            let mut rest = line.trim();
            let mut field = || {
                let (head, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                rest = tail.trim_start();
                head.to_owned()
            };
            let (name, load, active, sub) = (field(), field(), field(), field());
            (name.ends_with(".service") && load != "not-found").then(|| Service {
                name,
                active,
                sub,
                description: rest.to_owned(),
                user,
            })
        })
        .collect()
}

pub fn services() -> Result<Vec<Service>, String> {
    let list = [
        "list-units",
        "--type=service",
        "--all",
        "--plain",
        "--no-legend",
        "--no-pager",
        "--full",
    ];
    let mut all = parse_units(&output("systemctl", &list)?, false);
    // A session without a user manager still shows the system's units.
    let own = [&["--user"][..], &list[..]].concat();
    if let Ok(text) = output("systemctl", &own) {
        all.extend(parse_units(&text, true));
    }
    Ok(all)
}

/// systemd asks for the password through polkit where one is needed.
pub fn control_service(service: &Service, action: ServiceAction) -> Result<(), String> {
    let verb = match action {
        ServiceAction::Start => "start",
        ServiceAction::Stop => "stop",
        ServiceAction::Restart => "restart",
    };
    let scope = if service.user { "--user" } else { "--system" };
    output("systemctl", &[scope, verb, "--", &service.name]).map(drop)
}

// ---- Startup apps --------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StartupApp {
    /// The desktop file's name, which a user's copy shares with the system's.
    pub file: String,
    pub name: String,
    pub command: String,
    pub enabled: bool,
    pub system: bool,
}

/// The keys of the `[Desktop Entry]` group.
fn desktop_entry(text: &str) -> HashMap<&str, &str> {
    text.lines()
        .skip_while(|line| line.trim() != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        .collect()
}

fn startup_app(file: &str, text: &str, system: bool, lang: &str) -> StartupApp {
    let keys = desktop_entry(text);
    let localized = format!("Name[{lang}]");
    let get = |key: &str| keys.get(key).copied();
    StartupApp {
        file: file.to_owned(),
        name: get(&localized)
            .or_else(|| get("Name"))
            .unwrap_or(file)
            .to_owned(),
        command: get("Exec").unwrap_or_default().to_owned(),
        enabled: get("Hidden") != Some("true") && get("X-GNOME-Autostart-enabled") != Some("false"),
        system,
    }
}

fn autostart_dirs() -> (PathBuf, Option<PathBuf>) {
    (
        PathBuf::from("/etc/xdg/autostart"),
        crate::settings::config_dir().map(|dir| dir.join("autostart")),
    )
}

/// The XDG autostart entries; the user's file stands in for the system's.
pub fn startup_apps(lang: &str) -> Vec<StartupApp> {
    let (system, own) = autostart_dirs();
    let mut apps = BTreeMap::new();
    for (dir, is_system) in std::iter::once((system, true)).chain(own.map(|dir| (dir, false))) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            if !file.ends_with(".desktop") {
                continue;
            }
            if let Ok(text) = fs::read_to_string(entry.path()) {
                apps.insert(file.clone(), startup_app(&file, &text, is_system, lang));
            }
        }
    }
    apps.into_values().collect()
}

/// `text` with its entry switched on or off, every other line as it was.
fn with_enabled(text: &str, enabled: bool) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut inside = false;
    for line in text.lines() {
        let key = line.split('=').next().unwrap_or_default().trim();
        if inside && matches!(key, "Hidden" | "X-GNOME-Autostart-enabled") {
            continue;
        }
        out.push_str(line);
        out.push('\n');
        if line.starts_with('[') {
            inside = line.trim() == "[Desktop Entry]";
            if inside && !enabled {
                out.push_str("Hidden=true\n");
            }
        }
    }
    out
}

/// Writes the user's own copy, so the system's file needs no administrator.
pub fn set_startup(app: &StartupApp, enabled: bool) -> io::Result<()> {
    let (system, own) = autostart_dirs();
    let own = own.ok_or_else(|| io::Error::other("HOME"))?;
    let target = own.join(&app.file);
    let text =
        fs::read_to_string(&target).or_else(|_| fs::read_to_string(system.join(&app.file)))?;
    fs::create_dir_all(&own)?;
    // Written in place: a link (dotfiles kept elsewhere) stays a link.
    fs::write(target, with_enabled(&text, enabled))
}

// ---- Graphics cards --------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Gpu {
    pub name: String,
    pub usage: Option<f32>,
    pub memory_used: Option<u64>,
    pub memory_total: Option<u64>,
    pub temperature: Option<f32>,
    /// Powered down by the kernel: asking its driver would wake it.
    pub asleep: bool,
    /// Its place on the bus.
    #[serde(skip)]
    pub slot: String,
    #[serde(skip)]
    pub nvidia: bool,
}

/// `name, utilization.gpu, memory.used, memory.total, temperature.gpu`, in MiB.
fn parse_nvidia(line: &str) -> Option<Gpu> {
    let fields: Vec<_> = line.split(',').map(str::trim).collect();
    let mib = |text: &str| text.parse::<u64>().ok().map(|n| n << 20);
    Some(Gpu {
        name: (*fields.first()?).to_owned(),
        usage: fields.get(1)?.parse().ok(),
        memory_used: mib(fields.get(2)?),
        memory_total: mib(fields.get(3)?),
        temperature: fields.get(4)?.parse().ok(),
        ..Default::default()
    })
}

pub fn pci_name(slot: &str) -> Option<String> {
    let text = output("lspci", &["-s", slot]).ok()?;
    let name = text.trim().split_once(": ")?.1;
    Some(name.split(" (rev ").next().unwrap_or(name).to_owned())
}

/// The cards found once, with their names: `lspci` need not run every time.
pub struct Cards(Vec<Card>);

struct Card {
    device: PathBuf,
    nvidia: bool,
    slot: String,
    name: String,
}

impl Cards {
    pub fn find() -> Self {
        let mut cards = Vec::new();
        for entry in fs::read_dir("/sys/class/drm")
            .into_iter()
            .flatten()
            .flatten()
        {
            let file = entry.file_name().to_string_lossy().into_owned();
            let is_card = file
                .strip_prefix("card")
                .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
            let Some(device) = is_card
                .then(|| fs::canonicalize(entry.path().join("device")).ok())
                .flatten()
            else {
                continue;
            };
            let slot = device
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            cards.push(Card {
                nvidia: read(device.join("vendor")).as_deref() == Some("0x10de"),
                name: pci_name(&slot).unwrap_or(file),
                device,
                slot,
            });
        }
        cards.sort_by(|a, b| a.slot.cmp(&b.slot));
        Self(cards)
    }

    pub fn read(&self) -> Vec<Gpu> {
        let read = |card: &Card| Gpu {
            slot: card.slot.clone(),
            nvidia: card.nvidia,
            ..card.read()
        };
        self.0.iter().map(read).collect()
    }
}

impl Card {
    fn read(&self) -> Gpu {
        let number = |file: &str| read(self.device.join(file))?.parse::<u64>().ok();
        let asleep = read(self.device.join("power/runtime_status")).as_deref() == Some("suspended");
        if self.nvidia && !asleep {
            let query = "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu";
            let id = format!("--id={}", self.slot);
            let found = output("nvidia-smi", &[&id, query, "--format=csv,noheader,nounits"])
                .ok()
                .and_then(|text| parse_nvidia(text.lines().next()?));
            if let Some(gpu) = found {
                return gpu;
            }
        }
        // amdgpu's files; Intel's driver has none of them.
        let temperature = fs::read_dir(self.device.join("hwmon"))
            .into_iter()
            .flatten()
            .flatten()
            .find_map(|dir| read(dir.path().join("temp1_input"))?.parse::<f32>().ok());
        Gpu {
            name: self.name.clone(),
            usage: number("gpu_busy_percent").map(|n| n as f32),
            memory_used: number("mem_info_vram_used"),
            memory_total: number("mem_info_vram_total"),
            temperature: temperature.map(|t| t / 1000.),
            asleep,
            ..Default::default()
        }
    }
}

// ---- Disks, battery, memory -----------------------------------------------------

/// A physical disk and its counters since the start.
pub struct DiskCounters {
    pub name: String,
    pub model: String,
    pub size: u64,
    pub kind: &'static str,
    pub read: u64,
    pub written: u64,
    /// Milliseconds with at least one request under way.
    pub busy: u64,
}

/// `/sys/block/*/stat`: sectors read, sectors written, milliseconds busy.
fn parse_disk_stat(text: &str) -> Option<(u64, u64, u64)> {
    let fields: Vec<u64> = text
        .split_whitespace()
        .map_while(|field| field.parse().ok())
        .collect();
    // The kernel counts in 512 bytes whatever the disk's own sector.
    Some((
        *fields.get(2)? * 512,
        *fields.get(6)? * 512,
        *fields.get(9)?,
    ))
}

pub fn disks() -> Vec<DiskCounters> {
    let mut disks = Vec::new();
    for entry in fs::read_dir("/sys/block").into_iter().flatten().flatten() {
        let (dir, name) = (entry.path(), entry.file_name());
        // Loop, zram and mapped devices have no hardware behind them.
        if !dir.join("device").exists() {
            continue;
        }
        let name = name.to_string_lossy().into_owned();
        let size = read(dir.join("size")).and_then(|n| n.parse::<u64>().ok());
        let stat = read(dir.join("stat")).and_then(|text| parse_disk_stat(&text));
        let (Some(size @ 1..), Some((read_bytes, written, busy))) = (size, stat) else {
            continue;
        };
        let rotates = read(dir.join("queue/rotational")).as_deref() == Some("1");
        disks.push(DiskCounters {
            kind: match (name.starts_with("nvme"), rotates) {
                (true, _) => "SSD (NVMe)",
                (_, true) => "HDD",
                _ => "SSD",
            },
            model: read(dir.join("device/model")).unwrap_or_else(|| name.clone()),
            size: size * 512,
            read: read_bytes,
            written,
            busy,
            name,
        });
    }
    disks.sort_by(|a, b| a.name.cmp(&b.name));
    disks
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Battery {
    pub percent: f32,
    /// In the kernel's words: Charging, Discharging, Full, Not charging.
    pub status: String,
}

pub fn battery_dir() -> Option<PathBuf> {
    let mut supplies = fs::read_dir("/sys/class/power_supply").ok()?.flatten();
    supplies.find_map(|entry| {
        let path = entry.path();
        // A mouse's or a headset's battery has the scope "Device".
        (read(path.join("type")).as_deref() == Some("Battery")
            && read(path.join("scope")).as_deref() != Some("Device"))
        .then_some(path)
    })
}

pub fn battery() -> Option<Battery> {
    let dir = battery_dir()?;
    Some(Battery {
        percent: read(dir.join("capacity"))?.parse().ok()?,
        status: read(dir.join("status")).unwrap_or_default(),
    })
}

/// File contents the kernel keeps in memory and gives back when it is needed.
pub fn cached_memory() -> u64 {
    let text = read("/proc/meminfo").unwrap_or_default();
    let line = text.lines().find_map(|line| line.strip_prefix("Cached:"));
    line.and_then(|rest| rest.split_whitespace().next()?.parse::<u64>().ok())
        .unwrap_or(0)
        * 1024
}

/// The card behind a network interface, or the interface's own name.
pub fn network_model(interface: &str) -> String {
    let device = Path::new("/sys/class/net").join(interface).join("device");
    let slot = fs::canonicalize(device).ok();
    slot.and_then(|path| pci_name(&path.file_name()?.to_string_lossy()))
        .unwrap_or_else(|| interface.to_owned())
}

// ---- Installed applications -------------------------------------------------------

/// What a desktop file says of a program: its name, and its icon as a file.
#[derive(Clone)]
pub struct App {
    pub name: String,
    pub icon: Option<(String, Arc<[u8]>)>,
}

/// The program a desktop entry starts and how many words its command has.
/// None where the command is a launcher that says nothing of what it starts.
fn started_program(exec: &str) -> Option<(String, usize)> {
    let words: Vec<_> = exec.split_whitespace().collect();
    let file = words.first()?.trim_matches('"').rsplit('/').next()?;
    let launchers = [
        "bash",
        "env",
        "flatpak",
        "gapplication",
        "gtk-launch",
        "python",
        "python3",
        "sh",
        "snap",
        "uwsm",
        "uwsm-app",
        "xdg-open",
    ];
    (!file.is_empty() && !launchers.contains(&file)).then(|| (file.to_lowercase(), words.len()))
}

fn icon_file(name: &str, roots: &[PathBuf]) -> Option<PathBuf> {
    if name.starts_with('/') {
        return Some(PathBuf::from(name)).filter(|path| path.is_file());
    }
    // The name comes from a file: it may not lead out of the icon folders.
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let mut themes = vec![PathBuf::from("hicolor")];
    for root in roots {
        let entries = fs::read_dir(root).into_iter().flatten().flatten();
        themes.extend(entries.map(|entry| PathBuf::from(entry.file_name())));
    }
    let sizes = [
        "scalable/apps",
        "64x64/apps",
        "48x48/apps",
        "128x128/apps",
        "256x256/apps",
        "512x512/apps",
        "32x32/apps",
        "apps/64",
        "apps/48",
    ];
    let named = |dir: PathBuf| {
        ["svg", "png"]
            .map(|extension| dir.join(format!("{name}.{extension}")))
            .into_iter()
            .find(|path| path.is_file())
    };
    themes
        .iter()
        .flat_map(|theme| roots.iter().map(move |root| root.join(theme)))
        .flat_map(|theme| sizes.map(|size| theme.join(size)))
        .find_map(named)
        .or_else(|| named(PathBuf::from("/usr/share/pixmaps")))
}

/// The applications the menus show, by the name of the program they start.
pub fn applications(lang: &str) -> HashMap<String, App> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut data: Vec<PathBuf> = home.iter().map(|home| home.join(".local/share")).collect();
    data.extend(["/usr/local/share", "/usr/share"].map(PathBuf::from));
    data.push("/var/lib/flatpak/exports/share".into());
    let icons: Vec<_> = data.iter().map(|dir| dir.join("icons")).collect();
    let localized = format!("Name[{lang}]");
    let mut found: HashMap<String, (usize, String, String)> = HashMap::new();
    for dir in &data {
        let entries = fs::read_dir(dir.join("applications"));
        for entry in entries.into_iter().flatten().flatten() {
            let Ok(text) = fs::read_to_string(entry.path()) else {
                continue;
            };
            let keys = desktop_entry(&text);
            let get = |key: &str| keys.get(key).copied();
            let shown = get("Type") == Some("Application") && get("NoDisplay") != Some("true");
            let (true, Some(name), Some((program, words))) = (
                shown,
                get(&localized).or_else(|| get("Name")),
                get("Exec").and_then(started_program),
            ) else {
                continue;
            };
            // `browser --app=…` is a page of the browser: the plainest command names it.
            if found.get(&program).is_none_or(|(best, ..)| words < *best) {
                let icon = get("Icon").unwrap_or_default().to_owned();
                found.insert(program, (words, name.to_owned(), icon));
            }
        }
    }
    found
        .into_iter()
        .map(|(program, (_, name, icon))| {
            let icon = icon_file(&icon, &icons).and_then(|path| {
                // The end of the address tells the format.
                let address = format!("bytes://{}", path.display());
                Some((address, fs::read(path).ok()?.into()))
            });
            (program, App { name, icon })
        })
        .collect()
}

// ---- Processes ----------------------------------------------------------------------

/// Sets a process's niceness. Raising the priority needs administrator rights.
pub fn renice(pid: u32, nice: i32) -> Result<(), String> {
    output("renice", &["-n", &nice.to_string(), "-p", &pid.to_string()]).map(drop)
}

/// The niceness in /proc/<pid>/stat: the 19th field, counted after the name,
/// which may itself hold spaces and parentheses.
fn parse_nice(stat: &str) -> Option<i32> {
    let (_, rest) = stat.rsplit_once(')')?;
    rest.split_whitespace().nth(16)?.parse().ok()
}

pub fn nice(pid: u32) -> Option<i32> {
    parse_nice(&fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

pub fn notify(title: &str, body: &str) {
    // Reaped on a thread of its own; a desktop without notify-send shows none.
    if let Ok(mut child) = Command::new("notify-send")
        .args(["--app-name=Vigie", "--icon=vigie", "--", title, body])
        .spawn()
    {
        std::thread::spawn(move || child.wait());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_counters_and_desktop_commands() {
        let stat = "  10 0 4 5 20 0 6 7 0 321 9 0 0 0 0 0 0";
        assert_eq!(parse_disk_stat(stat), Some((2048, 3072, 321)));
        assert_eq!(parse_disk_stat("1 2 3"), None);
        let started = |exec| started_program(exec);
        assert_eq!(started("/usr/bin/Brave %U"), Some(("brave".into(), 2)));
        assert_eq!(started("sh -c x"), None);
        assert_eq!(started(""), None);
        assert_eq!(icon_file("../../secret", &[PathBuf::from("/")]), None);
    }

    #[test]
    fn sockets_are_read_with_their_owner() {
        let text = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4242 1 0 100 0 0 10 0\n   bad line\n";
        let found = parse_sockets(text, "TCP", &HashMap::from([(4242, 7)]));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].local.to_string(), "127.0.0.1:8080");
        assert_eq!((found[0].state, found[0].pid), ("LISTEN", Some(7)));
        let v6 = socket_address("00000000000000000000000001000000:0016").unwrap();
        assert_eq!(v6.to_string(), "[::1]:22");
        assert_eq!(socket_address("XYZ:1"), None);
    }

    #[test]
    fn units_keep_their_description() {
        let text = "sshd.service loaded active running OpenSSH server daemon\ngone.service not-found inactive dead gone.service\na.timer loaded active waiting x\n";
        let units = parse_units(text, false);
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].sub, "running");
        assert_eq!(units[0].description, "OpenSSH server daemon");
    }

    /// Needs a systemd user manager: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn a_user_service_is_started_and_stopped() {
        let name = format!("vigie-test-{}.service", std::process::id());
        let dir = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap()).join("systemd/user");
        let file = dir.join(&name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(&file, "[Service]\nExecStart=sleep 60\n").unwrap();
        let service = Service {
            name: name.clone(),
            active: String::new(),
            sub: String::new(),
            description: String::new(),
            user: true,
        };
        let running = || {
            let all = services().unwrap();
            all.iter()
                .any(|s| s.name == name && s.user && s.sub == "running")
        };
        let started = control_service(&service, ServiceAction::Start).map(|()| running());
        let restarted = control_service(&service, ServiceAction::Restart).map(|()| running());
        let stopped = control_service(&service, ServiceAction::Stop).map(|()| running());
        fs::remove_file(&file).unwrap();
        output("systemctl", &["--user", "daemon-reload"]).unwrap();
        assert_eq!(
            (started, restarted, stopped),
            (Ok(true), Ok(true), Ok(false))
        );
        assert!(control_service(&service, ServiceAction::Start).is_err());
    }

    #[test]
    fn a_startup_app_is_switched_without_losing_its_lines() {
        let text = "[Desktop Entry]\nName=Tool\nName[fr]=Outil\nExec=tool --tray\n\n[Desktop Action x]\nHidden=true\nName=Other\n";
        let app = |text: &str| startup_app("tool.desktop", text, false, "fr");
        assert_eq!(app(text).name, "Outil");
        assert!(app(text).enabled);
        let off = with_enabled(text, false);
        assert!(!app(&off).enabled);
        assert_eq!(app(&off).command, "tool --tray");
        assert_eq!(with_enabled(&off, true), text);
    }

    #[test]
    fn graphics_and_niceness_lines() {
        let gpu = parse_nvidia("NVIDIA GeForce RTX 4060, 12, 1024, 8188, 47").unwrap();
        assert_eq!((gpu.usage, gpu.memory_used), (Some(12.), Some(1 << 30)));
        assert_eq!(parse_nvidia("X, [N/A], 1, 2, 3").unwrap().usage, None);
        let stat = "12 (a) b) S 1 12 12 0 -1 4194560 1 2 3 4 5 6 7 8 20 -5 1 0 99";
        assert_eq!(parse_nice(stat), Some(-5));
    }
}
