//! What each process does on the network and on the graphics cards. The kernel
//! counts neither by process: the first is read from its TCP sockets, the
//! second from its graphics clients. Both are open to a process's own user.

use crate::linux::{self, Gpu, output};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Share {
    /// Bytes per second.
    pub received: u64,
    pub sent: u64,
    /// Percent of the busiest engine of the busiest card.
    pub gpu: f32,
}

/// A graphics client: one opening of a card by a program.
#[derive(Debug, Default, PartialEq)]
struct Client {
    card: String,
    id: String,
    /// Each engine's busy count, and what it is out of; 0 for nanoseconds.
    engines: Vec<(String, u64, u64)>,
}

/// `/proc/*/fdinfo/*` of a graphics card, in the kernel's drm-usage-stats
/// form: nanoseconds for i915 and amdgpu, cycles for xe.
fn parse_client(text: &str) -> Option<Client> {
    let mut client = Client::default();
    let mut totals = HashMap::new();
    let mut capacities = HashMap::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        let number = || value.split(' ').next()?.parse::<u64>().ok();
        if key == "drm-pdev" {
            client.card = value.to_owned();
        } else if key == "drm-client-id" {
            client.id = value.to_owned();
        } else if let Some(engine) = key.strip_prefix("drm-engine-capacity-") {
            capacities.insert(engine.to_owned(), number()?);
        } else if let Some(engine) = key.strip_prefix("drm-total-cycles-") {
            totals.insert(engine.to_owned(), number()?);
        } else if let Some(engine) = key
            .strip_prefix("drm-engine-")
            .or_else(|| key.strip_prefix("drm-cycles-"))
        {
            client.engines.push((engine.to_owned(), number()?, 0));
        }
    }
    for (engine, busy, total) in &mut client.engines {
        *busy /= capacities.get(engine).copied().unwrap_or(1).max(1);
        *total = totals.get(engine).copied().unwrap_or(0);
    }
    (!client.card.is_empty() && !client.id.is_empty()).then_some(client)
}

/// A line of `ss -tineHO`: the socket's inode, bytes received and bytes sent.
/// None for a socket of this computer to itself, which no adapter carries.
fn parse_socket(line: &str) -> Option<(u64, u64, u64)> {
    let peer = line.split_whitespace().nth(4)?;
    if ["127.", "[::1]", "[::ffff:127."]
        .iter()
        .any(|own| peer.starts_with(own))
    {
        return None;
    }
    let field = |name: &str| {
        let mut words = line.split_whitespace();
        words.find_map(|word| word.strip_prefix(name)?.parse::<u64>().ok())
    };
    Some((
        field("ino:")?,
        field("bytes_received:").unwrap_or(0),
        field("bytes_acked:").unwrap_or(0),
    ))
}

/// `nvidia-smi pmon -s u`: `gpu pid type sm …`, `-` where nothing was measured.
fn parse_pmon(text: &str) -> HashMap<u32, f32> {
    let mut shares = HashMap::new();
    for line in text.lines().filter(|line| !line.starts_with('#')) {
        let fields: Vec<_> = line.split_whitespace().collect();
        if let (Some(Ok(pid)), Some(Ok(usage))) = (
            fields.get(1).map(|field| field.parse::<u32>()),
            fields.get(3).map(|field| field.parse::<f32>()),
        ) {
            let share = shares.entry(pid).or_insert(0_f32);
            *share = share.max(usage);
        }
    }
    shares
}

/// NVIDIA's driver says nothing in `/proc`, and its tool takes a second to
/// answer: it runs on a thread of its own, and only while a card is at work.
#[derive(Default)]
struct Nvidia {
    asking: Arc<AtomicBool>,
    shares: Arc<Mutex<HashMap<u32, f32>>>,
}

impl Nvidia {
    fn read(&self, at_work: bool) -> HashMap<u32, f32> {
        let lock = || self.shares.lock().unwrap_or_else(PoisonError::into_inner);
        if !at_work {
            lock().clear();
        } else if !self.asking.swap(true, Ordering::AcqRel) {
            let (asking, shares) = (self.asking.clone(), self.shares.clone());
            std::thread::spawn(move || {
                let text = output("nvidia-smi", &["pmon", "-c", "1", "-s", "u"]);
                let read = parse_pmon(&text.unwrap_or_default());
                *shares.lock().unwrap_or_else(PoisonError::into_inner) = read;
                asking.store(false, Ordering::Release);
            });
        }
        lock().clone()
    }
}

type Engine = (String, String, String);

pub struct Usage {
    last: Instant,
    /// Bytes received and sent by each socket; None before the first reading.
    sockets: Option<HashMap<u64, (u64, u64)>>,
    engines: HashMap<Engine, (u64, u64)>,
    nvidia: Nvidia,
    shares: HashMap<u32, Share>,
    /// The usage of the cards whose driver publishes no total.
    cards: HashMap<String, f32>,
}

impl Usage {
    pub fn new() -> Self {
        let mut usage = Self {
            last: Instant::now(),
            sockets: None,
            engines: HashMap::new(),
            nvidia: Nvidia::default(),
            shares: HashMap::new(),
            cards: HashMap::new(),
        };
        usage.count();
        usage
    }

    /// The share of each process. Fills in the usage of a card that has none
    /// with what the user's own processes make of it.
    pub fn read(&mut self, gpus: &mut [Gpu]) -> HashMap<u32, Share> {
        // Twice a second would cost more than it shows.
        if self.last.elapsed() >= Duration::from_millis(900) {
            self.count();
        }
        let mut at_work = false;
        for gpu in gpus.iter_mut().filter(|gpu| !gpu.asleep) {
            gpu.usage = gpu.usage.or_else(|| self.cards.get(&gpu.slot).copied());
            at_work |= gpu.nvidia && gpu.usage.is_some_and(|usage| usage >= 1.);
        }
        let mut shares = self.shares.clone();
        for (pid, usage) in self.nvidia.read(at_work) {
            let share = shares.entry(pid).or_default();
            share.gpu = share.gpu.max(usage);
        }
        shares
    }

    fn count(&mut self) {
        let seconds = self.last.elapsed().as_secs_f64().max(0.001);
        self.last = Instant::now();
        self.shares.clear();
        let open = linux::open_files();

        if let Ok(text) = output("ss", &["-tineHO"]) {
            let mut now = HashMap::new();
            for (inode, received, sent) in text.lines().filter_map(parse_socket) {
                now.insert(inode, (received, sent));
                // A socket not seen before opened since: all it carried is new.
                let (Some(before), Some(pid)) = (&self.sockets, open.sockets.get(&inode)) else {
                    continue;
                };
                let old = before.get(&inode).copied().unwrap_or_default();
                let rate = |now: u64, old: u64| (now.saturating_sub(old) as f64 / seconds) as u64;
                let share = self.shares.entry(*pid).or_default();
                share.received += rate(received, old.0);
                share.sent += rate(sent, old.1);
            }
            self.sockets = Some(now);
        }

        let mut seen = HashSet::new();
        let mut engines = HashMap::new();
        let mut busy: HashMap<(u32, String, String), f64> = HashMap::new();
        self.cards.clear();
        for (pid, info) in open.cards {
            let Some(client) = fs::read_to_string(info)
                .ok()
                .and_then(|text| parse_client(&text))
            else {
                continue;
            };
            // Several files may stand for one client.
            if client.engines.is_empty() || !seen.insert((client.card.clone(), client.id.clone())) {
                continue;
            }
            self.cards.entry(client.card.clone()).or_insert(0.);
            for (engine, count, total) in client.engines {
                let key = (client.card.clone(), client.id.clone(), engine);
                if let Some((old, old_total)) = self.engines.get(&key) {
                    let whole = if total > 0 {
                        total.saturating_sub(*old_total) as f64
                    } else {
                        seconds * 1e9
                    };
                    let part = count.saturating_sub(*old) as f64 / whole.max(1.) * 100.;
                    *busy.entry((pid, key.0.clone(), key.2.clone())).or_default() += part;
                }
                engines.insert(key, (count, total));
            }
        }
        self.engines = engines;
        let mut whole: HashMap<(String, String), f64> = HashMap::new();
        for ((pid, card, engine), part) in busy {
            let share = self.shares.entry(pid).or_default();
            share.gpu = share.gpu.max(part.min(100.) as f32);
            *whole.entry((card, engine)).or_default() += part;
        }
        for ((card, _), part) in whole {
            let usage = self.cards.entry(card).or_default();
            *usage = usage.max(part.min(100.) as f32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphics_clients_of_each_driver() {
        let i915 = "pos:\t0\ndrm-driver:\ti915\ndrm-client-id:\t7\ndrm-pdev:\t0000:00:02.0\ndrm-engine-render:\t900 ns\ndrm-engine-video:\t80 ns\ndrm-engine-capacity-video:\t2\n";
        let client = parse_client(i915).unwrap();
        assert_eq!(
            (client.card.as_str(), client.id.as_str()),
            ("0000:00:02.0", "7")
        );
        assert_eq!(
            client.engines,
            [("render".into(), 900, 0), ("video".into(), 40, 0)]
        );
        let xe = "drm-client-id: 1\ndrm-pdev: a\ndrm-total-cycles-rcs: 50\ndrm-cycles-rcs: 5\n";
        let client = parse_client(xe).unwrap();
        assert_eq!(client.engines, [("rcs".into(), 5, 50)]);
        assert_eq!(parse_client("pos:\t0\nflags:\t02\n"), None);
    }

    #[test]
    fn sockets_and_nvidia_processes() {
        let line = "ESTAB 0 0 10.0.0.2:4 9.9.9.9:443 uid:1000 ino:42 sk:1 <-> cubic bytes_sent:90 bytes_acked:80 bytes_received:700 segs_out:1";
        assert_eq!(parse_socket(line), Some((42, 700, 80)));
        assert_eq!(parse_socket(&line.replace("9.9.9.9", "127.0.0.1")), None);
        assert_eq!(parse_socket(&line.replace("9.9.9.9", "[::1]")), None);
        assert_eq!(parse_socket("ESTAB"), None);
        let pmon =
            "# gpu pid type sm\n# Idx # C/G %\n 0 12 G 30 5\n 1 12 C 40 5\n 0 13 G - -\n 0 - - -\n";
        assert_eq!(parse_pmon(pmon), HashMap::from([(12, 40.)]));
    }

    /// The machine the test runs on, whatever it has: tools may be missing.
    #[test]
    fn a_reading_does_not_fail_here() {
        let mut usage = Usage::new();
        usage.last -= Duration::from_secs(1);
        let shares = usage.read(&mut []);
        assert!(
            shares
                .values()
                .all(|share| (0. ..=100.).contains(&share.gpu))
        );
    }
}
