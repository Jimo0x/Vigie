//! The thread that reads the system and carries out what the user asks, so
//! that neither a slow driver nor a password prompt holds the window.

use crate::i18n::Lang;
use crate::linux::{
    self, App, Battery, Cards, Connection, Gpu, Service, ServiceAction, StartupApp,
};
use crate::record::{self, Frame, RECENT, Recorder};
use crate::settings::Settings;
use crate::specs::{self, Section};
use crate::usage::Usage;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use sysinfo::{
    Components, Disks, Networks, Pid, ProcessRefreshKind, ProcessesToUpdate, Signal, System,
    UpdateKind, Users,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Processes,
    Performance,
    Services,
    Connections,
    History,
    Startup,
    Specs,
    Settings,
    About,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Process {
    pub pid: u32,
    pub parent: Option<u32>,
    pub name: String,
    pub user: String,
    /// Percent of the whole processor, as the total is.
    pub cpu: f32,
    pub memory: u64,
    /// Bytes per second.
    pub read: u64,
    pub written: u64,
    pub received: u64,
    pub sent: u64,
    /// Percent of the graphics card it uses most.
    pub gpu: f32,
    pub status: String,
    pub threads: usize,
    pub command: String,
    pub exe: String,
    pub started: u64,
    pub run_time: u64,
}

#[derive(Clone, Default, Serialize)]
pub struct Disk {
    pub name: String,
    pub model: String,
    pub kind: &'static str,
    pub size: u64,
    /// Bytes per second.
    pub read: u64,
    pub written: u64,
    /// Percent of the time with a request under way.
    pub active: f32,
}

#[derive(Clone, Default, Serialize)]
pub struct Network {
    pub name: String,
    pub model: String,
    /// Bytes per second.
    pub received: u64,
    pub sent: u64,
}

#[derive(Clone, Default, Serialize)]
pub struct Snapshot {
    /// Whose session this is, and whether it has every right.
    pub user: String,
    pub admin: bool,
    pub uptime: u64,
    pub cpu: f32,
    pub cpu_mhz: u64,
    pub cores: Vec<f32>,
    pub load: [f64; 3],
    pub memory_used: u64,
    pub memory_total: u64,
    pub cached: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    pub disk_read: u64,
    pub disk_written: u64,
    pub received: u64,
    pub sent: u64,
    pub disks: Vec<Disk>,
    pub networks: Vec<Network>,
    pub battery: Option<Battery>,
    pub temperatures: Vec<(String, f32)>,
    /// The processor's own sensor, None where there is none.
    pub cpu_temperature: Option<f32>,
    pub gpus: Vec<Gpu>,
    pub processes: Vec<Process>,
}

impl Snapshot {
    /// The card at work: a laptop has one that sleeps.
    pub fn busiest_gpu(&self) -> Option<&Gpu> {
        let known = self.gpus.iter().filter(|gpu| gpu.usage.is_some());
        known.max_by(|a, b| {
            let usage = |gpu: &Gpu| gpu.usage.unwrap_or(0.);
            usage(a).total_cmp(&usage(b))
        })
    }
}

pub enum Job {
    /// The page in view: only its lists are read.
    Show(Page),
    Configure(Settings),
    Signal {
        pid: u32,
        /// When the process began: a number used again names another one.
        started: u64,
        signal: Signal,
    },
    Renice {
        pid: u32,
        started: u64,
        nice: i32,
    },
    Service(Service, ServiceAction),
    Startup(StartupApp, bool),
    /// The history between two moments, in seconds since 1970.
    Past(u64, u64),
    /// Deletes the history.
    Forget,
}

pub enum News {
    Snapshot(Box<Snapshot>),
    Services(Result<Vec<Service>, String>),
    Connections(Vec<Connection>),
    Startup(Vec<StartupApp>),
    Specs(Vec<Section>),
    Applications(HashMap<String, App>),
    /// The moments asked for, and what was recorded between them.
    Past(u64, u64, Vec<Frame>),
    /// What an action came to; an error in the tool's own words.
    Done(Result<(), String>),
}

pub struct Sampler {
    system: System,
    disks: Disks,
    networks: Networks,
    components: Components,
    users: Users,
    cards: Cards,
    usage: Usage,
    /// Bytes read, bytes written and busy milliseconds of each disk.
    counted: HashMap<String, (u64, u64, u64)>,
    /// The physical network interfaces met, with their card's name.
    adapters: HashMap<String, String>,
    last: Instant,
}

fn per_second(bytes: u64, seconds: f64) -> u64 {
    (bytes as f64 / seconds.max(0.001)) as u64
}

/// Loopback and virtual adapters carry the same bytes again.
fn is_physical(interface: &str) -> bool {
    std::path::Path::new("/sys/class/net")
        .join(interface)
        .join("device")
        .exists()
}

/// Whether a sensor's label is the processor's (coretemp, k10temp, zenpower, ARM).
fn is_cpu_sensor(label: &str) -> bool {
    let label = label.to_lowercase();
    ["package id", "tctl", "tdie", "cpu"]
        .iter()
        .any(|name| label.contains(name))
}

impl Sampler {
    pub fn new() -> Result<Self, sysinfo::Error> {
        let mut system = System::new_all()?;
        let disks = Disks::new_with_refreshed_list()?;
        let components = Components::new_with_refreshed_list()?;
        let users = Users::new_with_refreshed_list()?;
        let cards = Cards::find();
        let usage = Usage::new();
        // The counters last, beside the clock: the first rates are true too.
        system.refresh_cpu_usage();
        let counted = linux::disks()
            .into_iter()
            .map(|disk| (disk.name, (disk.read, disk.written, disk.busy)))
            .collect();
        Ok(Self {
            counted,
            adapters: HashMap::new(),
            system,
            disks,
            networks: Networks::new_with_refreshed_list()?,
            components,
            users,
            cards,
            usage,
            last: Instant::now(),
        })
    }

    pub fn specs(&self, lang: Lang) -> Vec<Section> {
        let mut names: Vec<_> = self
            .networks
            .keys()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| is_physical(name))
            .collect();
        names.sort();
        let networks: Vec<_> = names
            .into_iter()
            .map(|name| {
                let known = self.adapters.get(&name).cloned();
                let model = known.unwrap_or_else(|| linux::network_model(&name));
                (name, model)
            })
            .collect();
        specs::collect(
            &self.system,
            &self.disks,
            &self.cards.read(),
            &networks,
            lang,
        )
    }

    pub fn snapshot(&mut self) -> Snapshot {
        self.system.refresh_cpu_usage();
        self.system.refresh_cpu_frequency();
        self.system.refresh_memory();
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_disk_usage()
                .with_tasks()
                .with_cmd(UpdateKind::OnlyIfNotSet)
                .with_exe(UpdateKind::OnlyIfNotSet)
                .with_user(UpdateKind::OnlyIfNotSet),
        );
        self.disks.refresh(true);
        self.networks.refresh(true);
        self.components.refresh(true);
        let seconds = self.last.elapsed().as_secs_f64();
        self.last = Instant::now();

        let disks: Vec<_> = linux::disks()
            .into_iter()
            .map(|disk| {
                let now = (disk.read, disk.written, disk.busy);
                let before = self.counted.insert(disk.name.clone(), now).unwrap_or(now);
                let busy = now.2.saturating_sub(before.2) as f64 / seconds.max(0.001) / 10.;
                Disk {
                    read: per_second(now.0.saturating_sub(before.0), seconds),
                    written: per_second(now.1.saturating_sub(before.1), seconds),
                    active: busy.min(100.) as f32,
                    name: disk.name,
                    model: disk.model,
                    kind: disk.kind,
                    size: disk.size,
                }
            })
            .collect();
        let mut networks: Vec<_> = self
            .networks
            .iter()
            .map(|(name, data)| (name.to_string_lossy().into_owned(), data))
            .filter(|(name, _)| is_physical(name))
            .map(|(name, data)| Network {
                model: self
                    .adapters
                    .entry(name.clone())
                    .or_insert_with(|| linux::network_model(&name))
                    .clone(),
                name,
                received: per_second(data.received(), seconds),
                sent: per_second(data.transmitted(), seconds),
            })
            .collect();
        networks.sort_by(|a, b| a.name.cmp(&b.name));
        let mut temperatures: Vec<_> = self
            .components
            .iter()
            .filter_map(|c| Some((c.label().to_owned(), c.temperature()?)))
            .filter(|(_, t)| t.is_finite() && *t > 0.)
            .collect();
        temperatures.sort_by(|a, b| a.0.cmp(&b.0));
        let cpu_temperature = temperatures
            .iter()
            .filter(|(label, _)| is_cpu_sensor(label))
            .map(|(_, t)| *t)
            .reduce(f32::max);
        let mut gpus = self.cards.read();
        let shares = self.usage.read(&mut gpus);
        let share = |pid: Pid| shares.get(&pid.as_u32()).copied().unwrap_or_default();
        let threads = self.system.cpus().len().max(1) as f32;
        let processes: Vec<Process> = self
            .system
            .processes()
            .values()
            .filter(|process| process.thread_kind().is_none())
            .map(|process| Process {
                pid: process.pid().as_u32(),
                parent: process.parent().map(Pid::as_u32),
                name: process.name().to_string_lossy().into_owned(),
                user: process
                    .user_id()
                    .and_then(|id| self.users.get_user_by_id(id))
                    .map(|user| user.name().to_owned())
                    .unwrap_or_default(),
                cpu: process.cpu_usage() / threads,
                memory: process.memory(),
                read: per_second(process.disk_usage().read_bytes, seconds),
                written: per_second(process.disk_usage().written_bytes, seconds),
                received: share(process.pid()).received,
                sent: share(process.pid()).sent,
                gpu: share(process.pid()).gpu,
                status: process.status().to_string(),
                threads: process.tasks().map_or(1, |tasks| tasks.len().max(1)),
                command: process
                    .cmd()
                    .iter()
                    .map(|part| part.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(" "),
                exe: process
                    .exe()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default(),
                started: process.start_time(),
                run_time: process.run_time(),
            })
            .collect();
        let load = System::load_average().map_or([0.; 3], |l| [l.one, l.five, l.fifteen]);
        let own = std::process::id();
        let user = processes
            .iter()
            .find(|process| process.pid == own)
            .map(|process| process.user.clone())
            .unwrap_or_default();
        let cpus = self.system.cpus();
        let mhz: u64 = cpus.iter().map(|cpu| cpu.frequency()).sum();
        Snapshot {
            admin: user == "root",
            user,
            uptime: System::uptime().unwrap_or(0),
            cpu_mhz: mhz / cpus.len().max(1) as u64,
            cached: linux::cached_memory(),
            battery: linux::battery(),
            cpu: self.system.global_cpu_usage(),
            cores: self.system.cpus().iter().map(|c| c.usage()).collect(),
            load,
            memory_used: self.system.used_memory(),
            memory_total: self.system.total_memory(),
            swap_used: self.system.used_swap(),
            swap_total: self.system.total_swap(),
            disk_read: disks.iter().map(|disk| disk.read).sum(),
            disk_written: disks.iter().map(|disk| disk.written).sum(),
            received: networks.iter().map(|network| network.received).sum(),
            sent: networks.iter().map(|network| network.sent).sum(),
            disks,
            networks,
            temperatures,
            cpu_temperature,
            gpus,
            processes,
        }
    }

    /// The process `pid`, if it is still the one that began at `started`.
    fn same(&mut self, pid: u32, started: u64) -> Option<&sysinfo::Process> {
        let pid = Pid::from_u32(pid);
        self.system
            .refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
        self.system
            .process(pid)
            .filter(|process| process.start_time() == started)
    }
}

/// Says once that a reading passed its limit, and again only after it fell
/// well below: a value that hovers at the limit does not repeat itself.
#[derive(Default)]
struct Alarm {
    over: u8,
    raised: bool,
}

impl Alarm {
    /// Samples in a row above the limit before it counts.
    const HELD: u8 = 5;

    fn passes(&mut self, value: f32, limit: f32) -> bool {
        if value < limit {
            self.over = 0;
            self.raised &= value > limit - 5.;
            return false;
        }
        self.over = self.over.saturating_add(1);
        let now = self.over >= Self::HELD && !self.raised;
        self.raised |= now;
        now
    }
}

/// Starts the thread; `wake` asks the window to look at the news.
pub fn start(
    mut settings: Settings,
    mut page: Page,
    wake: impl Fn() + Send + Clone + 'static,
) -> Result<(Sender<Job>, Receiver<News>), Box<dyn std::error::Error>> {
    let mut sampler = Sampler::new()?;
    let (jobs, asked) = channel();
    let (tell, news) = channel();
    std::thread::Builder::new()
        .name("vigie-sampler".into())
        .spawn(move || {
            let mut recorder = Recorder::new(record::folder());
            let mut alarms: [Alarm; 3] = Default::default();
            let mut lists_due = Instant::now();
            // The language the names below were read in.
            let mut told = None;
            let mut next = Instant::now();
            loop {
                let now = Instant::now();
                if now >= next {
                    next = now + Duration::from_millis(settings.interval_ms);
                    let snapshot = sampler.snapshot();
                    if settings.alerts {
                        alert(&settings, &snapshot, &mut alarms);
                    }
                    let keep = settings.record.then_some(settings.keep_days);
                    if let Err(error) = recorder.take(&snapshot, keep) {
                        let lang = settings.lang.unwrap_or_else(Lang::system);
                        let text = lang.t("Historique non enregistré : ", "History not saved: ");
                        let _ = tell.send(News::Done(Err(format!("{text}{error}"))));
                    }
                    if tell.send(News::Snapshot(Box::new(snapshot))).is_err() {
                        return;
                    }
                    let lang = settings.lang.unwrap_or_else(Lang::system);
                    if told != Some(lang) {
                        told = Some(lang);
                        let apps = linux::applications(lang.t("fr", "en"));
                        let _ = tell.send(News::Specs(sampler.specs(lang)));
                        let _ = tell.send(News::Applications(apps));
                    }
                    if now >= lists_due {
                        lists_due = now + Duration::from_secs(4);
                        let list = match page {
                            Page::Services => Some(News::Services(linux::services())),
                            Page::Connections => Some(News::Connections(linux::connections())),
                            Page::Startup => {
                                Some(News::Startup(linux::startup_apps(lang.t("fr", "en"))))
                            }
                            Page::Specs => Some(News::Specs(sampler.specs(lang))),
                            _ => None,
                        };
                        if let Some(list) = list
                            && tell.send(list).is_err()
                        {
                            return;
                        }
                    }
                    wake();
                }
                let job = match asked.recv_timeout(next.saturating_duration_since(Instant::now())) {
                    Ok(job) => job,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                let lang = settings.lang.unwrap_or_else(Lang::system);
                let gone = || {
                    Err(lang
                        .t(
                            "Ce processus est déjà terminé",
                            "This process has already ended",
                        )
                        .to_owned())
                };
                let result = match job {
                    Job::Show(shown) => {
                        page = shown;
                        lists_due = Instant::now();
                        next = lists_due.min(next);
                        continue;
                    }
                    Job::Configure(changed) => {
                        settings = changed;
                        recorder.reopen();
                        lists_due = Instant::now();
                        continue;
                    }
                    Job::Signal {
                        pid,
                        started,
                        signal,
                    } => match sampler.same(pid, started) {
                        Some(process) if process.kill_with(signal) == Some(true) => Ok(()),
                        Some(_) => Err(std::io::Error::last_os_error().to_string()),
                        None => gone(),
                    },
                    Job::Renice { pid, started, nice } => match sampler.same(pid, started) {
                        Some(_) => linux::renice(pid, nice),
                        None => gone(),
                    },
                    // May wait for a password: not on this thread.
                    Job::Service(service, action) => {
                        let (tell, wake) = (tell.clone(), wake.clone());
                        std::thread::spawn(move || {
                            let done = linux::control_service(&service, action);
                            let _ = tell.send(News::Done(done));
                            let _ = tell.send(News::Services(linux::services()));
                            wake();
                        });
                        continue;
                    }
                    Job::Past(from, to) => {
                        // The last minutes are in memory; the rest may take
                        // a while to read.
                        if to.saturating_sub(from) <= RECENT && from + RECENT + 30 >= record::now()
                        {
                            let within = |frame: &&Frame| (from..=to).contains(&frame.time);
                            let frames = recorder.recent.iter().filter(within).cloned();
                            let _ = tell.send(News::Past(from, to, frames.collect()));
                            wake();
                            continue;
                        }
                        let (tell, wake) = (tell.clone(), wake.clone());
                        std::thread::spawn(move || {
                            let frames = record::folder().map(|dir| record::read(&dir, from, to));
                            let _ = tell.send(News::Past(from, to, frames.unwrap_or_default()));
                            wake();
                        });
                        continue;
                    }
                    Job::Forget => recorder.forget().map_err(|error| error.to_string()),
                    Job::Startup(app, enabled) => {
                        lists_due = Instant::now();
                        linux::set_startup(&app, enabled).map_err(|error| error.to_string())
                    }
                };
                next = Instant::now();
                let _ = tell.send(News::Done(result));
            }
        })?;
    Ok((jobs, news))
}

fn alert(settings: &Settings, snapshot: &Snapshot, alarms: &mut [Alarm; 3]) {
    let lang = settings.lang.unwrap_or_else(Lang::system);
    let memory = snapshot.memory_used as f32 / snapshot.memory_total.max(1) as f32 * 100.;
    let readings = [
        (
            lang.t("Processeur", "Processor"),
            snapshot.cpu,
            settings.alert_cpu,
            "%",
        ),
        (
            lang.t("Mémoire", "Memory"),
            memory,
            settings.alert_memory,
            "%",
        ),
        (
            lang.t("Température", "Temperature"),
            snapshot.cpu_temperature.unwrap_or(0.),
            settings.alert_temperature,
            "°C",
        ),
    ];
    for ((name, value, limit, unit), alarm) in readings.into_iter().zip(alarms) {
        if alarm.passes(value, limit) {
            let text = format!("{name} : {} {unit}", lang.number(value.into(), 0));
            linux::notify(
                lang.t("Vigie : seuil dépassé", "Vigie: limit passed"),
                &text,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alarm_rings_once_until_the_value_falls_back() {
        let mut alarm = Alarm::default();
        let mut rings = |values: &[f32]| values.iter().filter(|v| alarm.passes(**v, 90.)).count();
        assert_eq!(rings(&[95.; 4]), 0);
        assert_eq!(rings(&[95.; 20]), 1);
        assert_eq!(rings(&[88., 95., 95., 95., 95., 95., 95.]), 0);
        assert_eq!(rings(&[50., 95., 95., 95., 95., 95., 95.]), 1);
    }

    /// The machine the test runs on: this process is among those read, and a
    /// signal meant for an earlier process of the same number is not sent.
    #[test]
    fn this_process_is_read_and_a_reused_number_is_refused() {
        let mut sampler = Sampler::new().unwrap();
        let snapshot = sampler.snapshot();
        let own = snapshot
            .processes
            .iter()
            .find(|process| process.pid == std::process::id())
            .unwrap();
        assert!(own.memory > 0 && own.threads >= 1);
        assert!(snapshot.memory_total >= snapshot.memory_used);
        let (pid, started) = (own.pid, own.started);
        assert!(sampler.same(pid, started).is_some());
        assert!(sampler.same(pid, started + 1).is_none());
        assert!(!sampler.specs(Lang::En).is_empty());
    }
}
