//! Every running process with its load since the previous sample, sorted into groups.

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
    time::Instant,
};

use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, HWND, LPARAM},
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        Storage::Packaging::Appx::GetApplicationUserModelId,
        System::Threading::*,
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, PWSTR},
};

use super::{
    exe::{self, Exe},
    nt, services,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Kind {
    App,
    Background,
    Windows,
}

#[derive(Clone)]
pub struct Process {
    pub pid: u32,
    pub parent: u32,
    pub created: i64,
    pub session: u32,
    /// File name as the kernel knows it, such as `chrome.exe`.
    pub image: Arc<str>,
    pub name: Arc<str>,
    pub exe: Option<Arc<Exe>>,
    pub kind: Kind,
    /// Pid of the process that stands for the whole app.
    pub root: u32,
    /// Percent of the whole processor.
    pub cpu: f32,
    pub memory: u64,
    /// Bytes per second.
    pub disk: f32,
    /// Bytes per second, or `None` when Windows does not let us measure it.
    pub network: Option<f32>,
    /// Percent of the busiest GPU engine.
    pub gpu: f32,
    /// Total since the process started, in 100 ns units.
    pub cpu_time: u64,
    pub disk_total: u64,
    pub threads: u32,
    pub handles: u32,
    pub suspended: bool,
    pub efficiency: bool,
    pub windows: Vec<AppWindow>,
}

#[derive(Clone)]
pub struct AppWindow {
    pub handle: isize,
    pub title: Arc<str>,
}

/// What stays the same between samples.
struct Known {
    created: i64,
    image: Arc<str>,
    name: Arc<str>,
    exe: Option<Arc<Exe>>,
    handle: Option<OwnedHandle>,
    cpu_time: u64,
    disk_total: u64,
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0).ok() };
    }
}

pub struct ProcessSampler {
    buffer: Vec<u64>,
    known: HashMap<u32, Known>,
    last: Option<Instant>,
    cpus: f32,
    elevated: bool,
}

/// Load that other sources measure per process.
#[derive(Default)]
pub struct External {
    pub gpu: HashMap<u32, f32>,
    pub network: Option<HashMap<u32, f32>>,
    /// Bytes per second over all physical disks.
    pub disk_total: f32,
}

impl ProcessSampler {
    pub fn new(cpus: usize, elevated: bool) -> Self {
        Self { buffer: vec![0; 64 * 1024], known: HashMap::new(), last: None, cpus: cpus as f32, elevated }
    }

    pub fn sample(&mut self, external: &External) -> Vec<Process> {
        // The full class carries real disk counters, but Windows gives it to administrators only.
        self.elevated = self.elevated && nt::query_system(nt::SYSTEM_FULL_PROCESS_INFORMATION, &mut self.buffer);
        if !self.elevated && !nt::query_system(nt::SYSTEM_PROCESS_INFORMATION, &mut self.buffer) {
            return Vec::new();
        }
        let now = Instant::now();
        let elapsed = self.last.replace(now).map(|last| (now - last).as_secs_f32());

        let raw = raw_processes(&self.buffer, self.elevated);
        let fresh: Vec<_> = raw.iter().filter(|(p, _)| self.known.get(&(p.pid as u32)).is_none_or(|k| k.created != p.create_time)).collect();
        if !fresh.is_empty() {
            let paths: Vec<_> = fresh.iter().map(|(p, _)| (p.pid as u32, exe::path_of(p.pid as u32))).collect();
            exe::preload(paths.iter().filter_map(|(_, path)| path.clone()).collect());
            let services = services::by_process();
            for ((info, disk_total), (pid, path)) in fresh.into_iter().zip(paths) {
                self.known.insert(pid, Known::new(info, *disk_total, path, &services));
            }
        }

        let mut windows = app_windows();
        let mut list = Vec::with_capacity(raw.len());
        for (info, disk_total) in raw {
            let pid = info.pid as u32;
            let Some(known) = self.known.get_mut(&pid) else { continue };
            let cpu_time = (info.user_time + info.kernel_time) as u64;
            let (mut cpu, mut disk) = (0.0, 0.0);
            if let Some(elapsed) = elapsed {
                cpu = cpu_time.saturating_sub(known.cpu_time) as f32 / (elapsed * 1e7 * self.cpus) * 100.0;
                disk = disk_total.saturating_sub(known.disk_total) as f32 / elapsed;
            }
            known.cpu_time = cpu_time;
            known.disk_total = disk_total;
            list.push(Process {
                pid,
                parent: info.parent as u32,
                created: info.create_time,
                session: info.session,
                image: known.image.clone(),
                name: known.name.clone(),
                exe: known.exe.clone(),
                kind: Kind::Background,
                root: pid,
                cpu: cpu.min(100.0),
                memory: info.private_working_set as u64,
                disk,
                network: external.network.as_ref().map(|n| n.get(&pid).copied().unwrap_or(0.0)),
                gpu: external.gpu.get(&pid).copied().unwrap_or(0.0),
                cpu_time,
                disk_total,
                threads: info.threads,
                handles: info.handles,
                suspended: is_suspended(info),
                efficiency: known.handle.as_ref().is_some_and(|h| nt::is_throttled(h.0)),
                windows: windows.remove(&pid).unwrap_or_default(),
            });
        }
        if self.known.len() > list.len() {
            let alive: std::collections::HashSet<_> = list.iter().map(|p| p.pid).collect();
            self.known.retain(|pid, _| alive.contains(pid));
        }

        if !self.elevated {
            // Without administrator rights Windows only tells how much a process read and wrote in total,
            // cache and pipes included. Scale it so that all rows together match the real disks.
            let sum: f32 = list.iter().map(|p| p.disk).sum();
            let scale = if sum > 0.0 { (external.disk_total / sum).min(1.0) } else { 0.0 };
            list.iter_mut().for_each(|p| p.disk *= scale);
        }
        group(&mut list);
        list
    }
}

/// Raw entries with the bytes each process moved to and from disk so far.
fn raw_processes(buffer: &[u64], full: bool) -> Vec<(&nt::ProcessInfo, u64)> {
    let mut list = Vec::with_capacity(256);
    let mut entry = buffer.as_ptr().cast::<u8>();
    loop {
        // SAFETY: the kernel wrote a chain of entries into the buffer, linked by `next`.
        let info = unsafe { &*entry.cast::<nt::ProcessInfo>() };
        let disk = if full {
            let end = size_of::<nt::ProcessInfo>() + info.threads as usize * nt::EXTENDED_THREAD_SIZE;
            let counters = unsafe { &*entry.add(end).cast::<nt::DiskCounters>() };
            counters.bytes_read + counters.bytes_written
        } else {
            (info.read_bytes + info.write_bytes) as u64
        };
        if info.pid != 0 {
            list.push((info, disk));
        }
        if info.next == 0 {
            return list;
        }
        entry = unsafe { entry.add(info.next as usize) };
    }
}

impl Known {
    fn new(info: &nt::ProcessInfo, disk_total: u64, path: Option<String>, services: &HashMap<u32, Vec<Arc<str>>>) -> Self {
        let pid = info.pid as u32;
        let image = match info.image_name.Buffer.is_null() {
            true => String::new(),
            false => String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(info.image_name.Buffer.0, info.image_name.Length as usize / 2) }),
        };
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok().map(OwnedHandle);
        let exe = path.map(|path| exe::lookup(&path));
        let mut name: Arc<str> = match (&exe, image.as_str()) {
            (Some(exe), _) => exe.name.clone(),
            (None, "MemCompression") => "Memory Compression".into(),
            (None, other) => other.strip_suffix(".exe").unwrap_or(other).into(),
        };
        if image.eq_ignore_ascii_case("svchost.exe") {
            name = match services.get(&pid).map(Vec::as_slice) {
                Some([one]) => format!("Service Host: {one}").into(),
                Some([first, rest @ ..]) => format!("Service Host: {first} +{}", rest.len()).into(),
                _ => "Service Host".into(),
            };
        } else if let (Some(exe), Some(handle)) = (&exe, &handle)
            && let Some(id) = app_id(handle.0)
        {
            // A Store app keeps its real name and icon in the package. Helpers of the package keep their own name.
            if exe.path.contains("\\WindowsApps\\") || exe.path.contains("\\SystemApps\\") {
                if let Some(store_name) = exe::store_app_name(&id) {
                    name = store_name.into();
                }
                exe.set_app_id(id);
            }
        }
        Self { created: info.create_time, image: image.into(), name, exe, handle, cpu_time: (info.user_time + info.kernel_time) as u64, disk_total }
    }
}

fn app_id(process: HANDLE) -> Option<String> {
    let mut len = 256;
    let mut buffer = [0u16; 256];
    let result = unsafe { GetApplicationUserModelId(process, &mut len, Some(PWSTR(buffer.as_mut_ptr()))) };
    (result == ERROR_SUCCESS && len > 1).then(|| String::from_utf16_lossy(&buffer[..len as usize - 1]))
}

fn is_suspended(info: &nt::ProcessInfo) -> bool {
    const WAITING: u32 = 5;
    const SUSPENDED: u32 = 5;
    // Only the first thread is checked: its position is the same in both information classes.
    let thread = unsafe { &*(&raw const *info).add(1).cast::<nt::ThreadInfo>() };
    info.threads > 0 && thread.state == WAITING && thread.wait_reason == SUSPENDED
}

/// Programs that start others without being part of them.
const LAUNCHERS: &[&str] = &[
    "explorer.exe", "services.exe", "svchost.exe", "sihost.exe", "userinit.exe", "winlogon.exe", "wininit.exe", "smss.exe", "taskhostw.exe",
    "runtimebroker.exe", "taskeng.exe", "wmiprvse.exe", "system", "consent.exe", "taskmgr.exe", "task-manager.exe",
];

/// Part of Windows even though they run in the user's own session.
const SESSION_PARTS: &[&str] = &[
    "csrss.exe", "winlogon.exe", "dwm.exe", "fontdrvhost.exe", "sihost.exe", "taskhostw.exe", "ctfmon.exe", "explorer.exe", "conhost.exe", "logonui.exe",
    "svchost.exe",
];

fn group(list: &mut [Process]) {
    static WINDOWS_DIR: LazyLock<String> = LazyLock::new(|| std::env::var("SystemRoot").unwrap_or("C:\\Windows".into()).to_lowercase() + "\\");
    let index: HashMap<u32, usize> = list.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
    let is = |p: &Process, names: &[&str]| names.iter().any(|n| p.image.eq_ignore_ascii_case(n));

    let mut roots = Vec::with_capacity(list.len());
    for start in 0..list.len() {
        let mut at = start;
        loop {
            let process = &list[at];
            let Some(&parent) = index.get(&process.parent) else { break };
            let up = &list[parent];
            // Pids are reused, so a parent younger than its child is a stranger.
            let stranger = up.created > process.created || is(up, LAUNCHERS);
            let own_app = !process.windows.is_empty() && process.image != up.image;
            if parent == at || stranger || own_app {
                break;
            }
            at = parent;
        }
        roots.push(at);
    }

    let mut has_window = vec![false; list.len()];
    for (i, &root) in roots.iter().enumerate() {
        has_window[root] |= !list[i].windows.is_empty();
    }
    let kinds: Vec<Kind> = roots
        .iter()
        .map(|&root| {
            let process = &list[root];
            let in_windows = process.exe.as_ref().is_none_or(|e| e.path.to_lowercase().starts_with(WINDOWS_DIR.as_str()));
            match () {
                _ if has_window[root] => Kind::App,
                _ if in_windows && (process.session == 0 || is(process, SESSION_PARTS)) => Kind::Windows,
                _ => Kind::Background,
            }
        })
        .collect();
    for (i, (root, kind)) in roots.into_iter().zip(kinds).enumerate() {
        list[i].root = list[root].pid;
        list[i].kind = kind;
    }
}

/// Windows that the user would see on the taskbar, by process.
fn app_windows() -> HashMap<u32, Vec<AppWindow>> {
    unsafe extern "system" fn visit(window: HWND, found: LPARAM) -> BOOL {
        let found = unsafe { &mut *(found.0 as *mut HashMap<u32, Vec<AppWindow>>) };
        if let Some((pid, title)) = unsafe { describe_window(window) } {
            found.entry(pid).or_default().push(AppWindow { handle: window.0 as isize, title: title.into() });
        }
        true.into()
    }
    let mut found = HashMap::new();
    unsafe { EnumWindows(Some(visit), LPARAM(&raw mut found as isize)).ok() };
    found
}

unsafe fn describe_window(window: HWND) -> Option<(u32, String)> {
    unsafe {
        if !IsWindowVisible(window).as_bool() || GetWindow(window, GW_OWNER).is_ok_and(|o| !o.is_invalid()) {
            return None;
        }
        if GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
            return None;
        }
        // Unlike GetWindowText this never waits for a hung program.
        let mut title = [0u16; 256];
        let len = InternalGetWindowText(window, &mut title);
        if len == 0 {
            return None;
        }
        let mut class = [0u16; 64];
        let class_len = GetClassNameW(window, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..class_len]);
        let is_frame = class == "ApplicationFrameWindow";
        if class == "Progman" || class == "WorkerW" || (class == "Windows.UI.Core.CoreWindow") {
            return None;
        }
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4).ok();
        const BY_SHELL: u32 = 2;
        // Windows on another virtual desktop are cloaked by the shell, and so are suspended Store apps.
        if cloaked != 0 && (cloaked != BY_SHELL || is_frame) {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        if is_frame {
            // Store apps live inside a frame that belongs to another process.
            pid = frame_content(window, pid)?;
        }
        Some((pid, String::from_utf16_lossy(&title[..len as usize])))
    }
}

unsafe fn frame_content(frame: HWND, frame_pid: u32) -> Option<u32> {
    unsafe extern "system" fn visit(window: HWND, state: LPARAM) -> BOOL {
        let state = unsafe { &mut *(state.0 as *mut (u32, Option<u32>)) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
        if pid != state.0 {
            state.1 = Some(pid);
        }
        state.1.is_none().into()
    }
    let mut state = (frame_pid, None);
    unsafe { EnumChildWindows(Some(frame), Some(visit), LPARAM(&raw mut state as isize)).ok().ok() };
    state.1
}
