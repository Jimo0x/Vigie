//! The history: a frame every five seconds, one file a day in
//! `$XDG_DATA_HOME/vigie/history`, one JSON object a line.

use crate::sampler::Snapshot;
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds between two frames.
pub const STEP: u64 = 5;
/// The shortest range, kept in memory whether or not files are written.
pub const RECENT: u64 = 300;
const DAY: u64 = 86400;

/// The readings of a frame, in the order they are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    Cpu,
    Memory,
    DiskRead,
    DiskWritten,
    Received,
    Sent,
    Gpu,
    CpuTemperature,
    GpuTemperature,
    Battery,
}

const READINGS: usize = 10;

/// A program's part of a frame: all its processes together.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Program {
    #[serde(rename = "n")]
    pub name: String,
    #[serde(rename = "c", default)]
    pub cpu: f32,
    #[serde(rename = "m", default)]
    pub memory: f64,
    #[serde(rename = "d", default)]
    pub disk: f64,
    #[serde(rename = "w", default)]
    pub network: f64,
    #[serde(rename = "g", default)]
    pub gpu: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    /// When it begins, in seconds since 1970.
    #[serde(rename = "t")]
    pub time: u64,
    /// By `Reading`; None where there was no sensor.
    #[serde(rename = "v")]
    pub values: Vec<Option<f64>>,
    /// The processor's highest sample.
    #[serde(rename = "k", default)]
    pub peak: f32,
    #[serde(rename = "p", default)]
    pub programs: Vec<Program>,
}

impl Frame {
    pub fn get(&self, reading: Reading) -> Option<f64> {
        self.values.get(reading as usize).copied().flatten()
    }

    fn of(s: &Snapshot) -> Self {
        let mut programs: HashMap<&str, Program> = HashMap::new();
        for process in &s.processes {
            let program = programs.entry(&process.name).or_default();
            program.cpu += process.cpu;
            program.memory += process.memory as f64;
            program.disk += (process.read + process.written) as f64;
            program.network += (process.received + process.sent) as f64;
            program.gpu += process.gpu;
        }
        Self {
            time: 0,
            values: vec![
                Some(s.cpu.into()),
                Some(s.memory_used as f64 / s.memory_total.max(1) as f64 * 100.),
                Some(s.disk_read as f64),
                Some(s.disk_written as f64),
                Some(s.received as f64),
                Some(s.sent as f64),
                s.busiest_gpu().and_then(|gpu| gpu.usage).map(f64::from),
                s.cpu_temperature.map(f64::from),
                s.gpus.iter().find_map(|gpu| gpu.temperature).map(f64::from),
                s.battery.as_ref().map(|battery| battery.percent.into()),
            ],
            peak: s.cpu,
            programs: programs
                .into_iter()
                .map(|(name, program)| Program {
                    name: name.to_owned(),
                    ..program
                })
                .collect(),
        }
    }
}

/// Frames added up, to give their average.
#[derive(Default)]
struct Tally {
    frames: u32,
    values: [(f64, u32); READINGS],
    peak: f32,
    programs: HashMap<String, Program>,
}

impl Tally {
    fn add(&mut self, frame: Frame) {
        self.frames += 1;
        for (sum, value) in self.values.iter_mut().zip(&frame.values) {
            if let Some(value) = value {
                sum.0 += value;
                sum.1 += 1;
            }
        }
        self.peak = self.peak.max(frame.peak);
        for program in frame.programs {
            // Looked up first: most names are known, and need no copy.
            if let Some(sum) = self.programs.get_mut(&program.name) {
                sum.cpu += program.cpu;
                sum.memory += program.memory;
                sum.disk += program.disk;
                sum.network += program.network;
                sum.gpu += program.gpu;
            } else {
                self.programs.insert(program.name.clone(), program);
            }
        }
    }

    /// The average as a frame that begins at `time`, and an empty tally.
    fn finish(&mut self, time: u64) -> Option<Frame> {
        let Self {
            frames,
            values,
            peak,
            programs,
        } = std::mem::take(self);
        let count = f64::from(frames);
        // Three figures are enough, and make short lines.
        let short = |value: f32| (value / frames as f32 * 10.).round() / 10.;
        let programs = programs.into_values().map(|p| Program {
            cpu: short(p.cpu),
            memory: (p.memory / count).round(),
            disk: (p.disk / count).round(),
            network: (p.network / count).round(),
            gpu: short(p.gpu),
            name: p.name,
        });
        (frames > 0).then(|| Frame {
            time,
            values: values
                .map(|(sum, n)| (n > 0).then(|| (sum / f64::from(n) * 10.).round() / 10.))
                .into(),
            peak,
            programs: busiest(programs.collect()),
        })
    }
}

/// The first few of each measure: the rest of the list is idle.
fn busiest(programs: Vec<Program>) -> Vec<Program> {
    const EACH: usize = 6;
    let measures: [fn(&Program) -> f64; 5] = [
        |p| p.cpu.into(),
        |p| p.memory,
        |p| p.disk,
        |p| p.network,
        |p| p.gpu.into(),
    ];
    let mut kept: HashSet<usize> = HashSet::new();
    let mut order: Vec<usize> = (0..programs.len()).collect();
    for measure in measures {
        order.sort_by(|a, b| measure(&programs[*b]).total_cmp(&measure(&programs[*a])));
        let first = order.iter().take(EACH);
        kept.extend(first.filter(|index| measure(&programs[**index]) > 0.));
    }
    let programs = programs.into_iter().enumerate();
    let kept = programs.filter(|(index, _)| kept.contains(index));
    kept.map(|(_, program)| program).collect()
}

pub fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |time| time.as_secs())
}

/// `$XDG_DATA_HOME/vigie/history`, or the same under `~/.local/share`.
pub fn folder() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|path| path.is_absolute()).or_else(|| {
        let home = std::env::var_os("HOME")?;
        Some(PathBuf::from(home).join(".local/share"))
    })?;
    Some(data.join("vigie/history"))
}

/// The file of a day, counted from 1970 in universal time.
fn file(folder: &Path, day: u64) -> PathBuf {
    let date = DateTime::from_timestamp((day * DAY) as i64, 0).unwrap_or_default();
    folder.join(format!("{}.jsonl", date.format("%Y-%m-%d")))
}

/// The days' files in the folder, and nothing else that may be there.
fn files(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut found: Vec<_> = entries
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let date = name.strip_suffix(".jsonl").unwrap_or_default();
            chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok()
        })
        .collect();
    found.sort();
    found
}

pub fn size(folder: &Path) -> u64 {
    let sizes = files(folder).into_iter().map(fs::metadata);
    sizes.flatten().map(|data| data.len()).sum()
}

/// Seconds a point stands for, when `span` seconds are shown.
pub fn width(span: u64) -> u64 {
    [STEP, 10, 20, 60, 180, 600, 1200, 3600, 7200]
        .into_iter()
        .find(|width| span / width <= 600)
        .unwrap_or(DAY)
}

/// Frames averaged by `width` seconds, aligned to the clock so that a point
/// keeps its value as time goes by.
fn gather(frames: impl Iterator<Item = Frame>, width: u64) -> Vec<Frame> {
    if width <= STEP {
        return frames.collect();
    }
    let mut points = Vec::new();
    let mut tally = Tally::default();
    let mut start = 0;
    for frame in frames {
        let its = frame.time / width * width;
        if its != start {
            points.extend(tally.finish(start));
            start = its;
        }
        tally.add(frame);
    }
    points.extend(tally.finish(start));
    points
}

/// What was recorded from `from` to `to`. Lines cut short by a crash are left out.
pub fn read(folder: &Path, from: u64, to: u64) -> Vec<Frame> {
    let days = from / DAY..=to / DAY;
    let lines = days
        .filter_map(|day| File::open(file(folder, day)).ok())
        .flat_map(|file| BufReader::new(file).split(b'\n').map_while(Result::ok));
    let frames = lines.filter_map(|line| serde_json::from_slice::<Frame>(&line).ok());
    // A clock set back would draw the curve backwards.
    let mut last = 0;
    let frames = frames.filter(move |frame| {
        let good = (from..=to).contains(&frame.time) && frame.time > last;
        last = if good { frame.time } else { last };
        good
    });
    gather(frames, width(to.saturating_sub(from)))
}

pub struct Recorder {
    folder: Option<PathBuf>,
    /// Held while this window records: a second one would write everything twice.
    lock: Option<File>,
    /// The file being written, with its day.
    open: Option<(u64, File)>,
    tally: Tally,
    begun: u64,
    pub recent: VecDeque<Frame>,
    failed: bool,
}

impl Recorder {
    pub fn new(folder: Option<PathBuf>) -> Self {
        let now = now();
        let recent = folder.as_ref().map(|dir| read(dir, now - RECENT, now));
        Self {
            folder,
            lock: None,
            open: None,
            tally: Tally::default(),
            begun: now,
            recent: recent.unwrap_or_default().into(),
            failed: false,
        }
    }

    /// Takes a reading in; an error is given once, not every five seconds.
    pub fn take(&mut self, snapshot: &Snapshot, keep_days: Option<u64>) -> io::Result<()> {
        self.take_at(Frame::of(snapshot), now(), keep_days)
    }

    fn take_at(&mut self, frame: Frame, now: u64, keep_days: Option<u64>) -> io::Result<()> {
        // After a sleep, what came before is not averaged with what comes now.
        if now < self.begun || now - self.begun > 3 * STEP {
            self.tally = Tally::default();
            self.begun = now;
        }
        self.tally.add(frame);
        if now - self.begun < STEP {
            return Ok(());
        }
        let Some(frame) = self.tally.finish(self.begun) else {
            return Ok(());
        };
        self.begun = now;
        let done = match keep_days {
            Some(days) => self.write(&frame, days),
            None => {
                self.open = None;
                self.lock = None;
                Ok(())
            }
        };
        self.recent.push_back(frame);
        let old = now.saturating_sub(RECENT + 2 * STEP);
        while self.recent.front().is_some_and(|frame| frame.time < old) {
            self.recent.pop_front();
        }
        let again = std::mem::replace(&mut self.failed, done.is_err());
        if again { Ok(()) } else { done }
    }

    fn write(&mut self, frame: &Frame, keep_days: u64) -> io::Result<()> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        if self.lock.is_none() {
            // The names of the programs used are nobody else's business.
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)?;
            let lock = File::create(folder.join("lock"))?;
            if lock.try_lock().is_err() {
                return Ok(());
            }
            self.lock = Some(lock);
        }
        let day = frame.time / DAY;
        if self.open.as_ref().is_none_or(|(open, _)| *open != day) {
            let oldest = file(folder, day.saturating_sub(keep_days));
            for path in files(folder).into_iter().filter(|path| *path < oldest) {
                fs::remove_file(path)?;
            }
            let mut options = File::options();
            let options = options.create(true).append(true).mode(0o600);
            let mut opened = options.open(file(folder, day))?;
            // A line cut short by a crash does not take the next one with it.
            opened.write_all(b"\n")?;
            self.open = Some((day, opened));
        }
        let mut line = serde_json::to_vec(frame)?;
        line.push(b'\n');
        match &mut self.open {
            Some((_, file)) => file.write_all(&line),
            None => Ok(()),
        }
    }

    /// Applies a new limit at the next frame, not at midnight.
    pub fn reopen(&mut self) {
        self.open = None;
    }

    /// Deletes the days recorded, and what is in memory.
    pub fn forget(&mut self) -> io::Result<()> {
        self.open = None;
        self.recent.clear();
        self.tally = Tally::default();
        let folder = self.folder.iter();
        folder
            .flat_map(|folder| files(folder))
            .try_for_each(fs::remove_file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(time: u64, cpu: f64) -> Frame {
        let program = |name: &str, cpu, memory| Program {
            name: name.into(),
            cpu,
            memory,
            ..Default::default()
        };
        Frame {
            time,
            values: vec![Some(cpu), None],
            peak: cpu as f32,
            programs: vec![program("a", cpu as f32, 10.), program("idle", 0., 0.)],
        }
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("vigie-{name}-{}", std::process::id()));
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn frames_are_averaged_written_and_read_again() {
        let folder = Folder::new("record");
        let start = 100 * DAY - 10;
        let mut recorder = Recorder::new(Some(folder.0.clone()));
        recorder.begun = start;
        for second in 0..=25 {
            let cpu = (second % 5) as f64 * 10.;
            let taken = recorder.take_at(frame(0, cpu), start + second, Some(7));
            taken.unwrap();
        }
        // Midnight passed: two files, read as one.
        assert_eq!(files(&folder.0).len(), 2);
        let read = read(&folder.0, start, start + 100);
        assert_eq!(read.len(), 5);
        assert_eq!(read[0].time, start);
        assert_eq!(read[1].get(Reading::Cpu), Some(20.));
        assert_eq!((read[1].peak, read[1].get(Reading::Memory)), (40., None));
        // The idle program is not written.
        assert_eq!(read[1].programs.len(), 1);
        assert_eq!(recorder.recent.len(), 5);

        // A second window reads, and writes nothing.
        let mut second = Recorder::new(Some(folder.0.clone()));
        second.begun = start + 30;
        second.take_at(frame(0, 1.), start + 35, Some(7)).unwrap();
        assert_eq!(super::read(&folder.0, start, start + 100).len(), 5);
    }

    #[test]
    fn old_days_and_only_they_are_deleted() {
        let folder = Folder::new("keep");
        fs::create_dir_all(&folder.0).unwrap();
        for name in ["1970-01-02.jsonl", "1970-02-09.jsonl", "notes.txt"] {
            fs::write(folder.0.join(name), "{\"t\":1,\"v\":[1").unwrap();
        }
        let mut recorder = Recorder::new(Some(folder.0.clone()));
        let day = 40 * DAY;
        recorder.begun = day;
        recorder.take_at(frame(0, 1.), day + 5, Some(2)).unwrap();
        assert!(!folder.0.join("1970-01-02.jsonl").exists());
        assert!(folder.0.join("1970-02-09.jsonl").exists());
        assert!(folder.0.join("notes.txt").exists());
        assert!(size(&folder.0) > 0);
        recorder.forget().unwrap();
        assert!(files(&folder.0).is_empty() && folder.0.join("notes.txt").exists());
        // Off, nothing is written and the last minutes still show.
        recorder.begun = day + 10;
        recorder.take_at(frame(0, 1.), day + 15, None).unwrap();
        assert!(files(&folder.0).is_empty() && recorder.recent.len() == 1);
    }

    #[test]
    fn long_ranges_have_few_points_aligned_to_the_clock() {
        for span in [300, 3 * 3600, DAY, 3 * DAY, 7 * DAY, 30 * DAY] {
            assert!(span / width(span) <= 600, "{span}");
        }
        assert_eq!(width(RECENT), STEP);
        let frames = [(100, 10.), (110, 20.), (130, 50.)];
        let points = gather(frames.map(|(t, cpu)| frame(t, cpu)).into_iter(), 60);
        assert_eq!(points.len(), 2);
        assert_eq!((points[0].time, points[1].time), (60, 120));
        assert_eq!(points[0].get(Reading::Cpu), Some(15.));
        assert_eq!(points[0].programs[0].memory, 10.);
    }
}
