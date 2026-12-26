//! Everything that talks to Windows. The UI only sees plain data from here.

pub mod actions;
pub mod exe;
pub mod history;
pub mod machine;
mod nt;
pub mod process;
pub mod services;
pub mod startup;
pub mod trace;
pub mod users;

use std::{
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use futures::channel::mpsc::{UnboundedReceiver, unbounded};

use machine::{Hardware, Machine, MachineSampler};
use process::{External, Process, ProcessSampler};

/// `%LOCALAPPDATA%\TaskManager`, for settings and app history.
pub fn data_dir() -> Option<std::path::PathBuf> {
    let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("TaskManager");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

pub struct Snapshot {
    pub processes: Vec<Process>,
    pub machine: Machine,
    /// Seconds since the previous snapshot.
    pub elapsed: f32,
}

pub enum Update {
    Snapshot(Arc<Snapshot>),
    Hardware(Arc<Hardware>),
    /// Icons of programs seen for the first time are ready.
    Icons,
}

/// Lets the UI change the pace of the sampling thread.
#[derive(Clone)]
pub struct Pace(Arc<(Mutex<PaceState>, Condvar)>);

struct PaceState {
    /// `None` pauses.
    interval: Option<Duration>,
    now: bool,
}

impl Pace {
    pub fn set(&self, interval: Option<Duration>) {
        self.0.0.lock().unwrap().interval = interval;
        self.0.1.notify_all();
    }

    /// Takes a sample right away, for example after ending a task.
    pub fn refresh(&self) {
        self.0.0.lock().unwrap().now = true;
        self.0.1.notify_all();
    }

    fn wait(&self, since: Instant) {
        let (state, changed) = &*self.0;
        let mut state = state.lock().unwrap();
        loop {
            if std::mem::take(&mut state.now) {
                return;
            }
            let Some(interval) = state.interval else {
                state = changed.wait(state).unwrap();
                continue;
            };
            let Some(left) = interval.checked_sub(since.elapsed()).filter(|d| !d.is_zero()) else { return };
            state = changed.wait_timeout(state, left).unwrap().0;
        }
    }
}

/// Starts the sampling thread. It is called before the window exists, so the first list is ready with the first frame.
pub fn start(interval: Option<Duration>) -> (Pace, UnboundedReceiver<Update>) {
    let (sender, receiver) = unbounded();
    let pace = Pace(Arc::new((Mutex::new(PaceState { interval, now: false }), Condvar::new())));
    let waiter = pace.clone();
    std::thread::Builder::new()
        .name("sampler".into())
        .spawn(move || {
            let send = |update| sender.unbounded_send(update).is_ok();
            let mut machine = MachineSampler::new(machine::base_mhz());
            let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
            let mut processes = ProcessSampler::new(cpus, actions::is_elevated());
            let mut external = External::default();
            let mut last = Instant::now();
            let mut trace = None;
            for round in 0u64.. {
                let started = Instant::now();
                let sample = machine.sample();
                external.gpu = std::mem::take(&mut machine.gpu_by_process);
                external.disk_total = sample.disks.iter().map(|d| d.read + d.write).sum();
                if round == 1 && actions::is_elevated() {
                    trace = trace::NetworkTrace::start();
                }
                external.network = trace.as_ref().map(|t| {
                    let elapsed = (started - last).as_secs_f32().max(0.001);
                    t.take().into_iter().map(|(pid, bytes)| (pid, bytes as f32 / elapsed)).collect()
                });
                let list = processes.sample(&external);
                let new_icons: Vec<_> = list.iter().filter_map(|p| p.exe.clone()).filter(|e| !e.icon_is_loaded()).collect();
                let elapsed = (started - last).as_secs_f32();
                last = started;
                if !send(Update::Snapshot(Arc::new(Snapshot { processes: list, machine: sample, elapsed }))) {
                    return;
                }
                if !new_icons.is_empty() {
                    new_icons.iter().for_each(|exe| exe.load_icon());
                    send(Update::Icons);
                }
                if round == 0 {
                    send(Update::Hardware(Arc::new(machine::hardware())));
                }
                // Loads need two samples, so the second one follows quickly.
                match round {
                    0 | 1 => std::thread::sleep(Duration::from_millis(250).saturating_sub(started.elapsed())),
                    _ => waiter.wait(started),
                }
            }
        })
        .expect("cannot start the sampling thread");
    (pace, receiver)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prints what the sampler sees on this PC: `cargo test -- --nocapture dump`
    #[test]
    fn dump() {
        let started = Instant::now();
        let mut machine = MachineSampler::new(machine::base_mhz());
        let cpus = std::thread::available_parallelism().unwrap().get();
        let mut processes = ProcessSampler::new(cpus, actions::is_elevated());
        let mut external = External::default();
        machine.sample();
        println!("machine 1: {:?}", started.elapsed());
        let first = processes.sample(&external);
        println!("processes 1: {:?} for {}", started.elapsed(), first.len());
        first.iter().filter_map(|p| p.exe.as_ref()).for_each(|e| e.load_icon());
        println!("icons: {:?}", started.elapsed());
        for round in 0..4 {
            std::thread::sleep(Duration::from_millis(700));
            let started = Instant::now();
            let sample = machine.sample();
            let machine_time = started.elapsed();
            external.gpu = std::mem::take(&mut machine.gpu_by_process);
            external.disk_total = sample.disks.iter().map(|d| d.read + d.write).sum();
            let list = processes.sample(&external);
            println!("round {round}: machine {machine_time:?}, all {:?}", started.elapsed());
            if round < 3 {
                continue;
            }
            println!("cpu {:.1}% {:.0} MHz, sum of processes {:.1}%", sample.cpu, sample.cpu_mhz, list.iter().map(|p| p.cpu).sum::<f32>());
            println!("memory {} of {} MB, {} processes, {} threads", sample.memory.used >> 20, sample.memory.total >> 20, sample.processes, sample.threads);
            for d in &sample.disks {
                println!("disk {} [{}] {} {:?} {} GB system={} active {:.1}% read {:.0} write {:.0}", d.info.number, d.info.letters, d.info.model, d.info.solid_state, d.info.bytes / 1_000_000_000, d.info.system, d.active, d.read, d.write);
            }
            for n in &sample.networks {
                println!("net {} / {} {} Mbit {} {} up {:.0} down {:.0}", n.info.name, n.info.adapter, n.info.link_bits / 1_000_000, n.info.ipv4, n.info.ipv6, n.sent, n.received);
            }
            for g in &sample.gpus {
                println!("gpu {} driver {} {:.1}% {:?} {} of {} MB {:?} C", g.info.name, g.info.driver, g.load, g.engines, g.dedicated >> 20, g.info.dedicated >> 20, g.celsius);
            }
            let h = machine::hardware();
            println!("{} | {} sockets {} cores {} logical | cache {:?} | {} {} {} MT/s slots {:?} {} GB", h.cpu_name, h.sockets, h.cores, h.logical, h.cache, h.memory_kind, h.memory_form, h.memory_mts, h.memory_slots, h.memory_installed >> 30);
            for kind in [process::Kind::App, process::Kind::Background, process::Kind::Windows] {
                println!("== {kind:?}");
                for root in list.iter().filter(|p| p.kind == kind && p.root == p.pid) {
                    let members: Vec<_> = list.iter().filter(|p| p.root == root.pid).collect();
                    let icon = root.exe.as_ref().is_some_and(|e| e.loaded_icon().is_some());
                    println!("{:>6} {} x{} cpu {:.1} mem {} MB gpu {:.1} disk {:.0} icon={icon} {:?}", root.pid, root.name, members.len(), members.iter().map(|p| p.cpu).sum::<f32>(), members.iter().map(|p| p.memory).sum::<u64>() >> 20, root.gpu, members.iter().map(|p| p.disk).sum::<f32>(), members.iter().flat_map(|p| &p.windows).map(|w| &*w.title).collect::<Vec<_>>());
                }
            }
        }
    }
}
