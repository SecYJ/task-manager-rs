//! Load and description of the whole PC: processor, memory, disks, network, graphics.
#![allow(non_upper_case_globals)] // Names of Windows constants in patterns.

use std::{
    collections::HashMap,
    ffi::c_void,
    sync::Arc,
    time::Instant,
};

use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, LUID},
        Graphics::Dxgi::*,
        NetworkManagement::{IpHelper::*, Ndis::NET_LUID_LH},
        Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6},
        Storage::FileSystem::*,
        System::{IO::DeviceIoControl, Ioctl::*, Performance::*, ProcessStatus::*, Registry::*, SystemInformation::*, Threading::*},
    },
    core::{HSTRING, PCWSTR, w},
};

use super::nt;

#[derive(Clone, Default)]
pub struct Machine {
    pub cpu: f32,
    pub cores: Vec<f32>,
    pub cpu_mhz: f32,
    pub memory: Memory,
    pub disks: Vec<Disk>,
    pub networks: Vec<Network>,
    pub gpus: Vec<Gpu>,
    pub processes: u32,
    pub threads: u32,
    pub handles: u32,
    pub uptime_secs: u64,
}

#[derive(Clone, Default)]
pub struct Memory {
    pub total: u64,
    pub used: u64,
    pub available: u64,
    pub committed: u64,
    pub commit_limit: u64,
    pub cached: u64,
    pub paged_pool: u64,
    pub nonpaged_pool: u64,
}

impl Memory {
    pub fn percent(&self) -> f32 {
        if self.total == 0 { 0.0 } else { self.used as f32 / self.total as f32 * 100.0 }
    }
}

#[derive(Clone)]
pub struct Disk {
    pub info: Arc<DiskInfo>,
    /// Percent of the time the disk was busy.
    pub active: f32,
    /// Bytes per second.
    pub read: f32,
    pub write: f32,
    pub response_ms: f32,
}

#[derive(Default, PartialEq)]
pub struct DiskInfo {
    pub number: u32,
    /// Such as `C: D:`.
    pub letters: String,
    pub model: String,
    pub bytes: u64,
    pub solid_state: Option<bool>,
    pub bus: &'static str,
    pub system: bool,
    pub page_file: bool,
}

#[derive(Clone)]
pub struct Network {
    pub info: Arc<NetworkInfo>,
    /// Bytes per second.
    pub sent: f32,
    pub received: f32,
}

#[derive(Default, PartialEq)]
pub struct NetworkInfo {
    luid: u64,
    /// `Ethernet` or `Wi-Fi`, as named in Windows settings.
    pub name: String,
    pub adapter: String,
    pub wifi: bool,
    pub link_bits: u64,
    pub ipv4: String,
    pub ipv6: String,
    pub dns_name: String,
}

#[derive(Clone)]
pub struct Gpu {
    pub info: Arc<GpuInfo>,
    /// Percent of the busiest engine.
    pub load: f32,
    /// Percent per kind of engine, in the order of `ENGINES`.
    pub engines: [f32; ENGINES.len()],
    pub dedicated: u64,
    pub shared: u64,
    pub celsius: Option<f32>,
}

#[derive(Default)]
pub struct GpuInfo {
    pub name: String,
    pub dedicated: u64,
    pub shared: u64,
    pub driver: String,
    luid: (u32, u32),
}

/// Counter names of the engine kinds that get their own graph.
pub const ENGINES: [(&str, &str); 4] = [("3D", "3D"), ("Copy", "Copy"), ("VideoEncode", "Video encode"), ("VideoDecode", "Video decode")];

/// Facts that never change while the app runs.
#[derive(Default)]
pub struct Hardware {
    pub cpu_name: String,
    pub base_mhz: f32,
    pub sockets: usize,
    pub cores: usize,
    pub logical: usize,
    /// Bytes of level 1, 2 and 3 cache.
    pub cache: [u64; 3],
    pub virtualization: bool,
    pub memory_mts: u32,
    pub memory_kind: &'static str,
    pub memory_form: &'static str,
    pub memory_slots: (usize, usize),
    pub memory_installed: u64,
}

pub struct MachineSampler {
    logical: usize,
    base_mhz: f32,
    core_times: Vec<nt::ProcessorTimes>,
    disks: Vec<OpenDisk>,
    networks: Vec<(Arc<NetworkInfo>, u64, u64)>,
    counters: Option<Counters>,
    gpus: Vec<(Arc<GpuInfo>, u32)>,
    last: Instant,
    samples: u32,
    /// GPU load per process from the latest sample.
    pub gpu_by_process: HashMap<u32, f32>,
}

/// Disks, network adapters and drive letters are looked up again after this many samples.
const RESCAN_EVERY: u32 = 10;

impl MachineSampler {
    pub fn new(base_mhz: f32) -> Self {
        let logical = unsafe { GetActiveProcessorCount(0) } as usize;
        Self {
            logical,
            base_mhz,
            core_times: nt::processor_times(logical),
            disks: Vec::new(),
            networks: Vec::new(),
            counters: None,
            gpus: Vec::new(),
            last: Instant::now(),
            samples: 0,
            gpu_by_process: HashMap::new(),
        }
    }

    pub fn sample(&mut self) -> Machine {
        let now = Instant::now();
        let elapsed = (now - self.last).as_secs_f32().max(0.001);
        self.last = now;
        let mut machine = Machine { cpu_mhz: self.base_mhz, ..Default::default() };
        self.read_cpu(&mut machine);
        read_memory(&mut machine);
        // The first sample is only for the first picture on screen, so it skips the slow sources.
        if self.samples > 0 {
            if self.samples % RESCAN_EVERY == 1 {
                self.rescan();
            }
            machine.disks = self.disks.iter_mut().filter_map(|d| d.sample()).collect();
            machine.networks = self.networks.iter_mut().filter_map(|n| read_network(n, elapsed)).collect();
            self.read_counters(&mut machine);
        }
        self.samples += 1;
        machine
    }

    fn rescan(&mut self) {
        let letters = drive_letters();
        let found: Vec<OpenDisk> = (0..32).filter_map(|n| OpenDisk::open(n, letters.get(&n).cloned().unwrap_or_default())).collect();
        let mut old = std::mem::take(&mut self.disks);
        for disk in found {
            match old.iter().position(|d| d.info == disk.info) {
                Some(i) => self.disks.push(old.swap_remove(i)),
                None => self.disks.push(disk),
            }
        }
        let old = std::mem::take(&mut self.networks);
        for info in network_adapters() {
            match old.iter().find(|(i, ..)| i.luid == info.luid) {
                Some((known, received, sent)) => {
                    let info = if **known == info { known.clone() } else { Arc::new(info) };
                    self.networks.push((info, *received, *sent));
                }
                None => {
                    let row = interface_row(info.luid);
                    let (received, sent) = row.map(|r| (r.InOctets, r.OutOctets)).unwrap_or_default();
                    self.networks.push((Arc::new(info), received, sent));
                }
            }
        }
    }

    fn read_cpu(&mut self, machine: &mut Machine) {
        let times = nt::processor_times(self.logical);
        let (mut busy, mut total) = (0, 0);
        for (new, old) in times.iter().zip(&self.core_times) {
            let all = (new.kernel - old.kernel) + (new.user - old.user);
            let used = (all - (new.idle - old.idle)).max(0);
            machine.cores.push(if all > 0 { used as f32 / all as f32 * 100.0 } else { 0.0 });
            busy += used;
            total += all;
        }
        machine.cpu = if total > 0 { busy as f32 / total as f32 * 100.0 } else { 0.0 };
        self.core_times = times;
    }

    fn read_counters(&mut self, machine: &mut Machine) {
        if self.counters.is_none() {
            self.counters = Counters::open();
            self.gpus = graphics_adapters();
        }
        let Some(counters) = &mut self.counters else { return };
        if !counters.collect() {
            return;
        }
        if let Some(percent) = counters.value(counters.cpu_performance).filter(|p| *p > 0.0) {
            machine.cpu_mhz = self.base_mhz * percent as f32 / 100.0;
        }

        // Task Manager's rule: engines add up over processes, and the busiest engine is the load.
        let mut engines: HashMap<(u32, u32, u32), (usize, f32)> = HashMap::new();
        self.gpu_by_process.clear();
        let gpu_by_process = &mut self.gpu_by_process;
        counters.each(counters.gpu_engines, |name, percent| {
            let Some(engine) = EngineName::parse(name) else { return };
            if percent > 0.0 {
                let load = gpu_by_process.entry(engine.pid).or_default();
                *load = load.max(percent as f32);
            }
            engines.entry((engine.luid.0, engine.luid.1, engine.index)).or_insert((engine.kind, 0.0)).1 += percent as f32;
        });
        for (info, adapter) in &self.gpus {
            let mut gpu = Gpu { info: info.clone(), load: 0.0, engines: Default::default(), dedicated: 0, shared: 0, celsius: temperature(*adapter) };
            for ((high, low, _), (kind, percent)) in &engines {
                if (*high, *low) == info.luid {
                    let percent = percent.min(100.0);
                    gpu.load = gpu.load.max(percent);
                    if let Some(slot) = gpu.engines.get_mut(*kind) {
                        *slot = slot.max(percent);
                    }
                }
            }
            let read = |counter| {
                let mut bytes = 0;
                counters.each(counter, |name, value| {
                    if parse_luid(name) == Some(info.luid) {
                        bytes += value as u64;
                    }
                });
                bytes
            };
            gpu.dedicated = read(counters.gpu_dedicated);
            gpu.shared = read(counters.gpu_shared);
            machine.gpus.push(gpu);
        }
    }
}

fn read_memory(machine: &mut Machine) {
    unsafe {
        let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        let mut info = PERFORMANCE_INFORMATION::default();
        if GlobalMemoryStatusEx(&mut status).is_err() || GetPerformanceInfo(&mut info, size_of::<PERFORMANCE_INFORMATION>() as u32).is_err() {
            return;
        }
        let page = info.PageSize as u64;
        machine.memory = Memory {
            total: status.ullTotalPhys,
            used: status.ullTotalPhys - status.ullAvailPhys,
            available: status.ullAvailPhys,
            committed: info.CommitTotal as u64 * page,
            commit_limit: info.CommitLimit as u64 * page,
            cached: info.SystemCache as u64 * page,
            paged_pool: info.KernelPaged as u64 * page,
            nonpaged_pool: info.KernelNonpaged as u64 * page,
        };
        machine.processes = info.ProcessCount;
        machine.threads = info.ThreadCount;
        machine.handles = info.HandleCount;
        machine.uptime_secs = GetTickCount64() / 1000;
    }
}

// ---- disks ----

struct OpenDisk {
    device: Device,
    info: Arc<DiskInfo>,
    last: Option<DISK_PERFORMANCE>,
}

struct Device(HANDLE);

impl Drop for Device {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0).ok() };
    }
}

impl Device {
    /// Opens without read access, which is enough for statistics and needs no administrator.
    fn open(path: &str) -> Option<Self> {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        unsafe { CreateFileW(&HSTRING::from(path), 0, share, None, OPEN_EXISTING, Default::default(), None) }.ok().map(Self)
    }

    fn query<I, O>(&self, code: u32, input: Option<&I>, output: &mut O) -> Option<u32> {
        let mut len = 0;
        let input = input.map(|i| (&raw const *i).cast::<c_void>());
        let input_len = if input.is_some() { size_of::<I>() as u32 } else { 0 };
        unsafe { DeviceIoControl(self.0, code, input, input_len, Some((&raw mut *output).cast()), size_of::<O>() as u32, Some(&mut len), None) }.ok()?;
        Some(len)
    }
}

impl OpenDisk {
    fn open(number: u32, letters: Vec<char>) -> Option<Self> {
        let device = Device::open(&format!("\\\\.\\PhysicalDrive{number}"))?;
        let mut geometry = [0u64; 32];
        device.query::<(), _>(IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, None, &mut geometry)?;
        let bytes = unsafe { (*geometry.as_ptr().cast::<DISK_GEOMETRY_EX>()).DiskSize } as u64;

        let mut info = DiskInfo { number, bytes, ..Default::default() };
        let query = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceProperty, QueryType: PropertyStandardQuery, ..Default::default() };
        let mut buffer = [0u64; 128];
        if device.query(IOCTL_STORAGE_QUERY_PROPERTY, Some(&query), &mut buffer).is_some() {
            let descriptor = unsafe { &*buffer.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>() };
            let raw = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), size_of_val(&buffer)) };
            let text = |offset: u32| {
                let tail = raw.get(offset as usize..).filter(|_| offset > 0).unwrap_or_default();
                let end = tail.iter().position(|&b| b == 0).unwrap_or(0);
                String::from_utf8_lossy(&tail[..end]).trim().to_owned()
            };
            info.model = text(descriptor.ProductIdOffset);
            info.bus = match descriptor.BusType {
                BusTypeNvme => "NVMe",
                BusTypeSata | BusTypeAta => "SATA",
                BusTypeUsb => "USB",
                BusTypeSd | BusTypeMmc => "SD",
                BusTypeVirtual | BusTypeFileBackedVirtual => "Virtual",
                BusTypeRAID => "RAID",
                _ => "",
            };
        }
        let query = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceSeekPenaltyProperty, QueryType: PropertyStandardQuery, ..Default::default() };
        let mut seek = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
        info.solid_state = device.query(IOCTL_STORAGE_QUERY_PROPERTY, Some(&query), &mut seek).map(|_| !seek.IncursSeekPenalty);
        let windows_drive = std::env::var("SystemDrive").ok().and_then(|d| d.chars().next()).unwrap_or('C');
        info.system = letters.contains(&windows_drive);
        info.page_file = letters.iter().any(|l| std::fs::exists(format!("{l}:\\pagefile.sys")).unwrap_or(false));
        info.letters = letters.iter().map(|l| format!("{l}:")).collect::<Vec<_>>().join(" ");
        Some(Self { device, info: Arc::new(info), last: None })
    }

    fn sample(&mut self) -> Option<Disk> {
        let mut now = DISK_PERFORMANCE::default();
        self.device.query::<(), _>(IOCTL_DISK_PERFORMANCE, None, &mut now)?;
        let mut disk = Disk { info: self.info.clone(), active: 0.0, read: 0.0, write: 0.0, response_ms: 0.0 };
        if let Some(last) = self.last.replace(now) {
            // All times are in 100 ns units.
            let elapsed = (now.QueryTime - last.QueryTime).max(1) as f32;
            let idle = (now.IdleTime - last.IdleTime) as f32;
            disk.active = ((1.0 - idle / elapsed) * 100.0).clamp(0.0, 100.0);
            disk.read = (now.BytesRead - last.BytesRead) as f32 / elapsed * 1e7;
            disk.write = (now.BytesWritten - last.BytesWritten) as f32 / elapsed * 1e7;
            let operations = now.ReadCount.wrapping_sub(last.ReadCount) + now.WriteCount.wrapping_sub(last.WriteCount);
            if operations > 0 {
                let busy = (now.ReadTime - last.ReadTime) + (now.WriteTime - last.WriteTime);
                disk.response_ms = busy as f32 / operations as f32 / 1e4;
            }
        }
        Some(disk)
    }
}

/// Drive letters by physical disk number.
fn drive_letters() -> HashMap<u32, Vec<char>> {
    let mut map: HashMap<u32, Vec<char>> = HashMap::new();
    let mask = unsafe { GetLogicalDrives() };
    for bit in (0..26).filter(|b| mask & (1 << b) != 0) {
        let letter = (b'A' + bit as u8) as char;
        const FIXED: u32 = 3;
        const REMOVABLE: u32 = 2;
        if !matches!(unsafe { GetDriveTypeW(&HSTRING::from(format!("{letter}:\\"))) }, FIXED | REMOVABLE) {
            continue;
        }
        let Some(volume) = Device::open(&format!("\\\\.\\{letter}:")) else { continue };
        let mut extents = [0u64; 64];
        if volume.query::<(), _>(IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, None, &mut extents).is_some() {
            let extents = unsafe { &*extents.as_ptr().cast::<VOLUME_DISK_EXTENTS>() };
            let list = unsafe { std::slice::from_raw_parts(extents.Extents.as_ptr(), extents.NumberOfDiskExtents.min(20) as usize) };
            for extent in list {
                map.entry(extent.DiskNumber).or_default().push(letter);
            }
        }
    }
    map
}

// ---- network ----

fn interface_row(luid: u64) -> Option<MIB_IF_ROW2> {
    let mut row = MIB_IF_ROW2 { InterfaceLuid: NET_LUID_LH { Value: luid }, ..Default::default() };
    unsafe { GetIfEntry2(&mut row) }.is_ok().then_some(row)
}

fn read_network((info, received, sent): &mut (Arc<NetworkInfo>, u64, u64), elapsed: f32) -> Option<Network> {
    let row = interface_row(info.luid)?;
    let network = Network {
        info: info.clone(),
        received: row.InOctets.saturating_sub(*received) as f32 / elapsed,
        sent: row.OutOctets.saturating_sub(*sent) as f32 / elapsed,
    };
    (*received, *sent) = (row.InOctets, row.OutOctets);
    Some(network)
}

/// Connected physical adapters, plus Wi-Fi.
fn network_adapters() -> Vec<NetworkInfo> {
    const ETHERNET: u32 = 6;
    const WIFI: u32 = 71;
    const UP: i32 = 1;
    let mut buffer = vec![0u64; 4096];
    let mut len = (buffer.len() * 8) as u32;
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    for _ in 0..3 {
        let result = unsafe { GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(buffer.as_mut_ptr().cast()), &mut len) };
        if result == 0 {
            break;
        }
        buffer.resize(len as usize / 8 + 1024, 0);
        len = (buffer.len() * 8) as u32;
    }
    let mut list = Vec::new();
    let mut next = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    while let Some(adapter) = unsafe { next.as_ref() } {
        next = adapter.Next;
        if !matches!(adapter.IfType, ETHERNET | WIFI) || adapter.OperStatus.0 != UP {
            continue;
        }
        let luid = unsafe { adapter.Luid.Value };
        const HARDWARE: u8 = 1;
        if interface_row(luid).is_none_or(|r| r.InterfaceAndOperStatusFlags._bitfield & HARDWARE == 0) {
            continue;
        }
        let wide = |text: windows::core::PWSTR| if text.is_null() { String::new() } else { unsafe { text.to_string() }.unwrap_or_default() };
        let mut info = NetworkInfo {
            luid,
            name: wide(adapter.FriendlyName),
            adapter: wide(adapter.Description),
            wifi: adapter.IfType == WIFI,
            link_bits: adapter.ReceiveLinkSpeed,
            dns_name: wide(adapter.DnsSuffix),
            ..Default::default()
        };
        let mut address = adapter.FirstUnicastAddress.cast_const();
        while let Some(entry) = unsafe { address.as_ref() } {
            address = entry.Next;
            let Some(socket) = (unsafe { entry.Address.lpSockaddr.as_ref() }) else { continue };
            if socket.sa_family == AF_INET && info.ipv4.is_empty() {
                let bytes = unsafe { (*entry.Address.lpSockaddr.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr };
                info.ipv4 = std::net::Ipv4Addr::from(bytes.to_ne_bytes()).to_string();
            } else if socket.sa_family == AF_INET6 && info.ipv6.is_empty() {
                let bytes = unsafe { (*entry.Address.lpSockaddr.cast::<SOCKADDR_IN6>()).sin6_addr.u.Byte };
                info.ipv6 = std::net::Ipv6Addr::from(bytes).to_string();
            }
        }
        list.push(info);
    }
    list
}

// ---- performance counters ----

/// `PDH_FMT_NOCAP100`: a processor above its base speed reports more than 100 %.
const NO_CAP_AT_100: u32 = 0x8000;

struct Counters {
    query: PDH_HQUERY,
    cpu_performance: PDH_HCOUNTER,
    gpu_engines: PDH_HCOUNTER,
    gpu_dedicated: PDH_HCOUNTER,
    gpu_shared: PDH_HCOUNTER,
    buffer: std::cell::RefCell<Vec<u64>>,
}

impl Counters {
    fn open() -> Option<Self> {
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(None, 0, &mut query) != 0 {
                return None;
            }
            let add = |path: PCWSTR| {
                let mut counter = PDH_HCOUNTER::default();
                PdhAddEnglishCounterW(query, path, 0, &mut counter);
                counter
            };
            let counters = Self {
                query,
                cpu_performance: add(w!("\\Processor Information(_Total)\\% Processor Performance")),
                gpu_engines: add(w!("\\GPU Engine(*)\\Utilization Percentage")),
                gpu_dedicated: add(w!("\\GPU Adapter Memory(*)\\Dedicated Usage")),
                gpu_shared: add(w!("\\GPU Adapter Memory(*)\\Shared Usage")),
                buffer: Default::default(),
            };
            PdhCollectQueryData(query);
            Some(counters)
        }
    }

    fn collect(&mut self) -> bool {
        unsafe { PdhCollectQueryData(self.query) == 0 }
    }

    fn value(&self, counter: PDH_HCOUNTER) -> Option<f64> {
        let mut value = PDH_FMT_COUNTERVALUE::default();
        let status = unsafe { PdhGetFormattedCounterValue(counter, PDH_FMT(PDH_FMT_DOUBLE.0 | NO_CAP_AT_100), None, &mut value) };
        (status == 0).then(|| unsafe { value.Anonymous.doubleValue })
    }

    fn each(&self, counter: PDH_HCOUNTER, mut visit: impl FnMut(&[u16], f64)) {
        let mut buffer = self.buffer.borrow_mut();
        let (mut bytes, mut count) = ((buffer.len() * 8) as u32, 0);
        loop {
            let items = (!buffer.is_empty()).then(|| buffer.as_mut_ptr().cast());
            match unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, items) } {
                0 => break,
                PDH_MORE_DATA => {
                    buffer.resize(bytes as usize / 8 + 2048, 0);
                    bytes = (buffer.len() * 8) as u32;
                }
                _ => return,
            }
        }
        let items = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(), count as usize) };
        for item in items {
            unsafe { visit(item.szName.as_wide(), item.FmtValue.Anonymous.doubleValue) };
        }
    }
}

/// Parts of an instance name such as `pid_1234_luid_0x00000000_0x0000D3A1_phys_0_eng_0_engtype_3D`.
struct EngineName {
    pid: u32,
    luid: (u32, u32),
    index: u32,
    kind: usize,
}

impl EngineName {
    fn parse(name: &[u16]) -> Option<Self> {
        let text = String::from_utf16(name).ok()?;
        let mut parts = text.split('_');
        let pid = parts.nth(1)?.parse().ok()?;
        let hex = |s: &str| u32::from_str_radix(s.trim_start_matches("0x"), 16).ok();
        let luid = (hex(parts.nth(1)?)?, hex(parts.next()?)?);
        let index = parts.nth(3)?.parse().ok()?;
        let kind = parts.nth(1)?;
        Some(Self { pid, luid, index, kind: ENGINES.iter().position(|(k, _)| *k == kind).unwrap_or(ENGINES.len()) })
    }
}

/// `luid_0x00000000_0x0000D3A1_phys_0`
fn parse_luid(name: &[u16]) -> Option<(u32, u32)> {
    let text = String::from_utf16(name).ok()?;
    let mut parts = text.split('_').skip(1).map(|s| u32::from_str_radix(s.trim_start_matches("0x"), 16).ok());
    Some((parts.next()??, parts.next()??))
}

// ---- graphics ----

#[repr(C)]
struct OpenAdapter {
    luid: LUID,
    adapter: u32,
}

#[repr(C)]
struct QueryAdapter {
    adapter: u32,
    kind: u32,
    data: *mut c_void,
    len: u32,
}

#[repr(C)]
#[derive(Default)]
struct AdapterPerformance {
    physical_index: u32,
    memory_hz: u64,
    max_memory_hz: u64,
    max_memory_oc_hz: u64,
    memory_bandwidth: u64,
    pcie_bandwidth: u64,
    fan_rpm: u32,
    /// Tenths of a percent.
    power: u32,
    /// Tenths of a degree Celsius.
    temperature: u32,
    power_override: u8,
}

windows::core::link!("gdi32.dll" "system" fn D3DKMTOpenAdapterFromLuid(open: *mut OpenAdapter) -> i32);
windows::core::link!("gdi32.dll" "system" fn D3DKMTQueryAdapterInfo(query: *mut QueryAdapter) -> i32);

fn temperature(adapter: u32) -> Option<f32> {
    const ADAPTER_PERFORMANCE: u32 = 62;
    let mut data = AdapterPerformance::default();
    let mut query = QueryAdapter { adapter, kind: ADAPTER_PERFORMANCE, data: (&raw mut data).cast(), len: size_of::<AdapterPerformance>() as u32 };
    let status = unsafe { D3DKMTQueryAdapterInfo(&mut query) };
    (status >= 0 && data.temperature > 0).then_some(data.temperature as f32 / 10.0)
}

fn graphics_adapters() -> Vec<(Arc<GpuInfo>, u32)> {
    let mut list = Vec::new();
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return list };
    for index in 0.. {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else { break };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else { continue };
        if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
            continue;
        }
        let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
        let name = String::from_utf16_lossy(&desc.Description[..end]);
        let mut open = OpenAdapter { luid: desc.AdapterLuid, adapter: 0 };
        unsafe { D3DKMTOpenAdapterFromLuid(&mut open) };
        let info = GpuInfo {
            driver: driver_version(&name),
            name,
            dedicated: desc.DedicatedVideoMemory as u64,
            shared: desc.SharedSystemMemory as u64,
            luid: (desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart),
        };
        list.push((Arc::new(info), open.adapter));
    }
    list
}

const DISPLAY_CLASS: &str = "SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}";

fn driver_version(name: &str) -> String {
    (0..16)
        .map(|n| format!("{DISPLAY_CLASS}\\{n:04}"))
        .find(|key| registry_text(key, "DriverDesc").as_deref() == Some(name))
        .and_then(|key| registry_text(&key, "DriverVersion"))
        .unwrap_or_default()
}

fn registry_text(key: &str, value: &str) -> Option<String> {
    let mut buffer = [0u16; 256];
    let mut bytes = size_of_val(&buffer) as u32;
    let result = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), &HSTRING::from(value), RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut bytes))
    };
    result.is_ok().then(|| String::from_utf16_lossy(&buffer[..(bytes as usize / 2).saturating_sub(1)]).trim().to_owned())
}

// ---- hardware facts ----

pub fn base_mhz() -> f32 {
    let mut mhz = 0u32;
    let mut len = 4;
    let key = w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0");
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, w!("~MHz"), RRF_RT_REG_DWORD, None, Some((&raw mut mhz).cast()), Some(&mut len)).is_ok() };
    mhz as f32
}

pub fn hardware() -> Hardware {
    let mut hardware = Hardware {
        cpu_name: registry_text("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0", "ProcessorNameString").unwrap_or_default(),
        base_mhz: base_mhz(),
        logical: unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) } as usize,
        virtualization: unsafe { IsProcessorFeaturePresent(PF_VIRT_FIRMWARE_ENABLED).as_bool() },
        ..Default::default()
    };
    read_topology(&mut hardware);
    read_memory_modules(&mut hardware);
    hardware
}

fn read_topology(hardware: &mut Hardware) {
    let mut len = 0;
    unsafe { GetLogicalProcessorInformationEx(RelationAll, None, &mut len).ok() };
    let mut buffer = vec![0u64; len as usize / 8 + 1];
    if unsafe { GetLogicalProcessorInformationEx(RelationAll, Some(buffer.as_mut_ptr().cast()), &mut len) }.is_err() {
        return;
    }
    let mut offset = 0;
    while offset < len as usize {
        let entry = unsafe { &*buffer.as_ptr().cast::<u8>().add(offset).cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>() };
        match entry.Relationship {
            RelationProcessorCore => hardware.cores += 1,
            RelationProcessorPackage => hardware.sockets += 1,
            RelationCache => {
                let cache = unsafe { &entry.Anonymous.Cache };
                if let Some(slot) = hardware.cache.get_mut((cache.Level as usize).wrapping_sub(1)) {
                    *slot += cache.CacheSize as u64;
                }
            }
            _ => {}
        }
        offset += entry.Size as usize;
    }
}

/// Reads the memory module table that the firmware leaves for the system (SMBIOS type 17).
fn read_memory_modules(hardware: &mut Hardware) {
    let provider = FIRMWARE_TABLE_PROVIDER(u32::from_be_bytes(*b"RSMB"));
    let len = unsafe { GetSystemFirmwareTable(provider, 0, None) };
    let mut data = vec![0u8; len as usize];
    if len < 8 || unsafe { GetSystemFirmwareTable(provider, 0, Some(&mut data)) } != len {
        return;
    }
    let mut rest = &data[8..];
    while rest.len() > 4 {
        let (kind, header) = (rest[0], rest[1] as usize);
        let Some(entry) = rest.get(..header) else { break };
        if kind == 17 {
            let word = |at: usize| entry.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
            let megabytes = match word(0x0C) {
                0xFFFF => 0,
                0x7FFF => entry.get(0x1C..0x20).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as u64),
                size if size & 0x8000 != 0 => (size & 0x7FFF) as u64 / 1024,
                size => size as u64,
            };
            hardware.memory_slots.1 += 1;
            if megabytes > 0 {
                hardware.memory_slots.0 += 1;
                hardware.memory_installed += megabytes << 20;
                let speed = if word(0x20) > 0 { word(0x20) } else { word(0x15) };
                hardware.memory_mts = hardware.memory_mts.max(speed as u32);
                hardware.memory_form = match entry.get(0x0E) {
                    Some(0x09) => "DIMM",
                    Some(0x0D) => "SODIMM",
                    Some(0x0B) => "Row of chips",
                    _ => "",
                };
                hardware.memory_kind = match entry.get(0x12) {
                    Some(0x18) => "DDR3",
                    Some(0x1A) => "DDR4",
                    Some(0x1E) => "LPDDR4",
                    Some(0x22) => "DDR5",
                    Some(0x23) => "LPDDR5",
                    _ => "",
                };
            }
        }
        // Strings follow the entry and end with two zero bytes.
        let Some(end) = rest[header..].windows(2).position(|w| w == [0, 0]) else { break };
        rest = &rest[header + end + 2..];
    }
}
