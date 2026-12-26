//! What each program used in total, kept over restarts of the app.
//!
//! Windows keeps its own app history in a database that only administrators can open. This one counts every
//! program that runs while the app is open, including what it used before that.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use super::{exe, process::Process};

#[derive(Clone, Default)]
pub struct Usage {
    /// 100 ns units.
    pub cpu_time: u64,
    pub disk: u64,
    pub network: u64,
    pub peak_memory: u64,
}

#[derive(Default)]
pub struct History {
    /// Unix seconds of the first record.
    pub since: u64,
    pub programs: HashMap<Arc<str>, Usage>,
    /// Totals already counted for processes that still run.
    counted: HashMap<(u32, i64), (u64, u64)>,
}

fn file() -> Option<PathBuf> {
    Some(super::data_dir()?.join("history.tsv"))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl History {
    pub fn load() -> Self {
        let text = file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        Self::parse(&text).unwrap_or_else(|| Self { since: now(), ..Default::default() })
    }

    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let mut history = Self { since: lines.next()?.strip_prefix("since\t")?.parse().ok()?, ..Default::default() };
        for line in lines {
            let mut parts = line.split('\t');
            let (Some(kind), Some(key)) = (parts.next(), parts.next()) else { continue };
            let numbers: Vec<u64> = parts.map(|p| p.parse().unwrap_or(0)).collect();
            match (kind, numbers.as_slice()) {
                ("app", &[cpu_time, disk, network, peak_memory]) => {
                    history.programs.insert(key.into(), Usage { cpu_time, disk, network, peak_memory });
                }
                ("run", &[created, cpu_time, disk]) => {
                    if let Ok(pid) = key.parse() {
                        history.counted.insert((pid, created as i64), (cpu_time, disk));
                    }
                }
                _ => {}
            }
        }
        Some(history)
    }

    fn to_text(&self) -> String {
        use std::fmt::Write;
        let mut text = format!("since\t{}\n", self.since);
        for (path, u) in &self.programs {
            writeln!(text, "app\t{path}\t{}\t{}\t{}\t{}", u.cpu_time, u.disk, u.network, u.peak_memory).ok();
        }
        for ((pid, created), (cpu, disk)) in &self.counted {
            writeln!(text, "run\t{pid}\t{created}\t{cpu}\t{disk}").ok();
        }
        text
    }

    pub fn save(&self) {
        let Some(file) = file() else { return };
        let new = file.with_extension("new");
        if std::fs::write(&new, self.to_text()).is_ok() {
            std::fs::rename(new, file).ok();
        }
    }

    pub fn clear(&mut self, processes: &[Process]) {
        self.since = now();
        self.programs.clear();
        self.counted = processes.iter().map(|p| ((p.pid, p.created), (p.cpu_time, p.disk_total))).collect();
        self.save();
    }

    pub fn add(&mut self, processes: &[Process], elapsed: f32) {
        let mut counted = HashMap::with_capacity(processes.len());
        for process in processes {
            let Some(exe) = &process.exe else { continue };
            let key = (process.pid, process.created);
            let (cpu, disk) = self.counted.get(&key).copied().unwrap_or_default();
            let usage = match self.programs.get_mut(exe.path.as_str()) {
                Some(usage) => usage,
                None => self.programs.entry(exe.path.as_str().into()).or_default(),
            };
            usage.cpu_time += process.cpu_time.saturating_sub(cpu);
            usage.disk += process.disk_total.saturating_sub(disk);
            usage.network += (process.network.unwrap_or(0.0) * elapsed) as u64;
            usage.peak_memory = usage.peak_memory.max(process.memory);
            counted.insert(key, (process.cpu_time, process.disk_total));
        }
        self.counted = counted;
    }

    /// Programs with their name and icon, for the table.
    pub fn programs(&self) -> Vec<(Arc<exe::Exe>, Usage)> {
        self.programs.iter().map(|(path, usage)| (exe::lookup(path), usage.clone())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_a_restart_without_counting_twice() {
        let mut history = History { since: 7, ..Default::default() };
        history.programs.insert("C:\\a b.exe".into(), Usage { cpu_time: 5, disk: 6, network: 7, peak_memory: 8 });
        history.counted.insert((12, 99), (5, 6));
        let read = History::parse(&history.to_text()).unwrap();
        assert_eq!(read.since, 7);
        assert_eq!(read.programs["C:\\a b.exe"].network, 7);
        assert_eq!(read.counted[&(12, 99)], (5, 6));
    }
}
