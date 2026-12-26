//! The last hour of every resource, for the charts.

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use gpui::SharedString;

use super::chart::Points;
use crate::sys::{Snapshot, exe::Exe, process::Process};

const KEEP_SECS: f64 = 3600.0;
/// A chart never needs more points than it has pixels.
const MAX_POINTS: usize = 400;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Resource {
    Cpu,
    Memory,
    Disk(u32),
    Network(usize),
    Gpu(usize),
    /// All disks or all adapters together, for the process list.
    DiskTotal,
    NetworkTotal,
    Core(usize),
    Engine(usize, usize),
}

#[derive(Clone, Copy)]
struct Point {
    at: f64,
    value: f32,
    /// Sent bytes for networks, written bytes for disks.
    second: f32,
}

pub struct Series {
    now: f64,
    tracks: HashMap<Resource, VecDeque<Point>>,
    top: VecDeque<(f64, [Top; 4])>,
    programs: Vec<Program>,
}

pub struct Program {
    pub name: SharedString,
    pub exe: Option<Arc<Exe>>,
}

/// The three heaviest apps at one moment, as indices into `programs`.
type Top = [(u16, f32); 3];

impl Series {
    pub fn new() -> Self {
        Self { now: 0.0, tracks: HashMap::new(), top: VecDeque::new(), programs: Vec::new() }
    }

    pub fn add(&mut self, snapshot: &Snapshot) {
        self.now += snapshot.elapsed as f64;
        let m = &snapshot.machine;
        self.push(Resource::Cpu, m.cpu, 0.0);
        self.push(Resource::Memory, m.memory.percent(), 0.0);
        for disk in &m.disks {
            self.push(Resource::Disk(disk.info.number), disk.active, disk.read + disk.write);
        }
        for (i, net) in m.networks.iter().enumerate() {
            self.push(Resource::Network(i), net.received + net.sent, net.sent);
        }
        for (i, gpu) in m.gpus.iter().enumerate() {
            self.push(Resource::Gpu(i), gpu.load, 0.0);
            gpu.engines.iter().enumerate().for_each(|(e, load)| self.push(Resource::Engine(i, e), *load, 0.0));
        }
        self.push(Resource::DiskTotal, m.disks.iter().map(|d| d.read + d.write).sum(), 0.0);
        self.push(Resource::NetworkTotal, m.networks.iter().map(|n| n.sent + n.received).sum(), 0.0);
        m.cores.iter().enumerate().for_each(|(i, load)| self.push(Resource::Core(i), *load, 0.0));

        let top = self.heaviest(&snapshot.processes);
        self.top.push_back((self.now, top));
        while self.top.front().is_some_and(|t| t.0 < self.now - KEEP_SECS) {
            self.top.pop_front();
        }
    }

    fn push(&mut self, resource: Resource, value: f32, second: f32) {
        let keep = if matches!(resource, Resource::Core(_) | Resource::Engine(..) | Resource::DiskTotal | Resource::NetworkTotal) { 65.0 } else { KEEP_SECS };
        let track = self.tracks.entry(resource).or_default();
        track.push_back(Point { at: self.now, value, second });
        // One point older than the range stays, so the line reaches the left edge.
        while track.len() > 2 && track[1].at < self.now - keep {
            track.pop_front();
        }
    }

    fn heaviest(&mut self, processes: &[Process]) -> [Top; 4] {
        let mut sums: HashMap<u32, [f32; 4]> = HashMap::with_capacity(processes.len());
        for p in processes {
            let sum = sums.entry(p.root).or_default();
            for (slot, value) in sum.iter_mut().zip([p.cpu, p.memory as f32, p.disk, p.gpu]) {
                *slot += value;
            }
        }
        let mut result = [[(u16::MAX, 0.0); 3]; 4];
        for (kind, top) in result.iter_mut().enumerate() {
            let mut list: Vec<_> = sums.iter().map(|(pid, sum)| (*pid, sum[kind])).filter(|s| s.1 > 0.0).collect();
            list.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (slot, (pid, value)) in top.iter_mut().zip(list) {
                if let Some(process) = processes.iter().find(|p| p.pid == pid) {
                    *slot = (self.program(process), value);
                }
            }
        }
        result
    }

    fn program(&mut self, process: &Process) -> u16 {
        let found = self.programs.iter().position(|p| *p.name == *process.name);
        found.unwrap_or_else(|| {
            self.programs.push(Program { name: process.name.clone().into(), exe: process.exe.clone() });
            self.programs.len() - 1
        }) as u16
    }

    /// The line over the last `range` seconds, scaled so that `max` is the top.
    pub fn points(&self, resource: Resource, range: f64, max: f32) -> Points {
        self.scaled(resource, range, max, |p| p.value)
    }

    /// Sent bytes for networks, throughput for disks.
    pub fn second_points(&self, resource: Resource, range: f64, max: f32) -> Points {
        self.scaled(resource, range, max, |p| p.second)
    }

    fn scaled(&self, resource: Resource, range: f64, max: f32, value: impl Fn(&Point) -> f32) -> Points {
        let Some(track) = self.tracks.get(&resource) else { return Vec::new() };
        let first = track.iter().position(|p| p.at >= self.now - range).unwrap_or(0).saturating_sub(1);
        let visible = track.len() - first;
        let step = visible.div_ceil(MAX_POINTS).max(1);
        let mut points = Vec::with_capacity(visible / step + 1);
        let mut index = first;
        while index < track.len() {
            // Of each step only the highest value is drawn, so short peaks never disappear.
            let end = (index + step).min(track.len());
            let peak = (index..end).map(|i| value(&track[i])).fold(0.0, f32::max);
            let x = 1.0 - (self.now - track[end - 1].at) / range;
            points.push((x as f32, peak / max));
            index = end;
        }
        if let [first, second, ..] = points[..]
            && first.0 < 0.0
        {
            // Cut the line where the chart begins.
            let share = -first.0 / (second.0 - first.0);
            points[0] = (0.0, first.1 + (second.1 - first.1) * share);
        }
        points
    }

    /// Highest value in the last `range` seconds.
    pub fn peak(&self, resource: Resource, range: f64) -> f32 {
        self.tracks.get(&resource).into_iter().flatten().filter(|p| p.at >= self.now - range).map(|p| p.value).fold(0.0, f32::max)
    }

    /// Highest second value in the last `range` seconds.
    pub fn second_peak(&self, resource: Resource, range: f64) -> f32 {
        self.tracks.get(&resource).into_iter().flatten().filter(|p| p.at >= self.now - range).map(|p| p.second).fold(0.0, f32::max)
    }

    /// Seconds ago and both values of the sample nearest to `age` seconds ago.
    pub fn nearest(&self, resource: Resource, age: f64) -> Option<(f64, f32, f32)> {
        let target = self.now - age;
        let nearest = self.tracks.get(&resource)?.iter().min_by(|a, b| (a.at - target).abs().total_cmp(&(b.at - target).abs()))?;
        Some((self.now - nearest.at, nearest.value, nearest.second))
    }

    /// The heaviest apps `age` seconds ago. Windows does not tell network use without administrator rights.
    pub fn top_at(&self, resource: Resource, age: f64) -> Vec<(&Program, f32)> {
        let kind = match resource {
            Resource::Cpu => 0,
            Resource::Memory => 1,
            Resource::Disk(_) => 2,
            Resource::Gpu(_) => 3,
            _ => return Vec::new(),
        };
        let target = self.now - age;
        let nearest = self.top.iter().min_by(|a, b| (a.0 - target).abs().total_cmp(&(b.0 - target).abs()));
        let list = nearest.map(|t| t.1[kind]).into_iter().flatten();
        list.filter_map(|(index, value)| Some((self.programs.get(index as usize)?, value))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_starts_at_the_edge() {
        let mut series = Series::new();
        for second in 0..200 {
            series.now = second as f64;
            series.push(Resource::Cpu, second as f32, 0.0);
        }
        let points = series.points(Resource::Cpu, 60.0, 100.0);
        assert_eq!(points[0].0, 0.0);
        assert_eq!(points.last().unwrap().0, 1.0);
        assert!((points.last().unwrap().1 - 1.99).abs() < 1e-5);
        assert_eq!(series.nearest(Resource::Cpu, 20.2).unwrap().1, 179.0);
        assert!(series.points(Resource::Cpu, 3600.0, 1.0).len() <= MAX_POINTS + 1);
    }
}
