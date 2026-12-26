//! Programs that start at sign-in, and the switch that turns them on and off.
//! The switch is the same registry value that the Windows Task Manager and Settings use.

use std::{collections::HashMap, path::Path, sync::Arc};

use windows::{
    Win32::{
        Storage::FileSystem::WIN32_FIND_DATAW,
        System::{Com::*, Registry::*, SystemInformation::GetSystemTimeAsFileTime},
        UI::Shell::*,
    },
    core::{HSTRING, Interface, PCWSTR, PWSTR, Result, w},
};

use super::exe::{self, Exe};

pub struct StartupApp {
    pub name: Arc<str>,
    pub publisher: Arc<str>,
    pub command: String,
    pub exe: Option<Arc<Exe>>,
    pub enabled: bool,
    pub source: Source,
    /// Needs administrator rights to read, so it may be missing.
    pub cost: Option<Cost>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Cost {
    pub cpu_ms: u32,
    pub disk_bytes: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Impact {
    Low,
    Medium,
    High,
}

impl Cost {
    /// The limits that Microsoft documents for the Windows Task Manager.
    pub fn impact(&self) -> Impact {
        match (self.cpu_ms, self.disk_bytes >> 10) {
            (cpu, disk) if cpu > 1000 || disk > 3 << 10 => Impact::High,
            (cpu, disk) if cpu > 300 || disk > 300 => Impact::Medium,
            _ => Impact::Low,
        }
    }
}

#[derive(Clone, PartialEq)]
pub enum Source {
    /// A value in a `Run` key or a file in a Startup folder.
    Approved { machine: bool, list: &'static str, entry: String },
    /// Tasks that a Store app declares. They switch together.
    Store { keys: Vec<String> },
}

impl Source {
    pub fn needs_admin(&self) -> bool {
        matches!(self, Self::Approved { machine: true, .. })
    }
}

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_32: &str = "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run";
const APPROVED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved";
const STORE: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\SystemAppData";

pub fn list() -> Vec<StartupApp> {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let mut apps = Vec::new();
    for (machine, key, list) in [(false, RUN, "Run"), (true, RUN, "Run"), (true, RUN_32, "Run32")] {
        let Some(key) = Key::open(root(machine), key) else { continue };
        for (entry, data) in key.values() {
            let command = expand(&utf16(&data));
            if !command.is_empty() {
                apps.push(StartupApp::new(&entry, command, Source::Approved { machine, list, entry: entry.clone() }));
            }
        }
    }
    for (machine, folder) in [(false, FOLDERID_Startup), (true, FOLDERID_CommonStartup)] {
        let Some(folder) = known_folder(&folder) else { continue };
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let entry = file.file_name().to_string_lossy().into_owned();
            if entry.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let path = file.path();
            let command = link_target(&path).unwrap_or_else(|| path.to_string_lossy().into_owned());
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            apps.push(StartupApp::new(&name, command, Source::Approved { machine, list: "StartupFolder", entry }));
        }
    }
    apps.extend(store_apps());
    let costs = costs_at_last_sign_in();
    for app in &mut apps {
        if let Some(exe) = &app.exe {
            exe.load_icon();
            app.cost = costs.get(&exe.path.to_lowercase()).copied();
        }
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

impl StartupApp {
    fn new(name: &str, command: String, source: Source) -> Self {
        let program = program_of(&command).filter(|p| Path::new(p).is_file());
        let exe = program.map(|p| exe::lookup(&updated_program(&command, &p).unwrap_or(p)));
        // The name of the program reads better than the name of a registry value.
        let title = exe.as_ref().filter(|e| !matches!(e.file_name().to_lowercase().as_str(), "rundll32.exe" | "cmd.exe" | "powershell.exe"));
        let enabled = match &source {
            Source::Approved { machine, list, entry } => approved(*machine, list, entry),
            Source::Store { .. } => true,
        };
        Self {
            name: title.map_or_else(|| name.into(), |e| e.name.clone()),
            publisher: exe.as_ref().map(|e| e.company.as_str()).unwrap_or_default().into(),
            command,
            exe,
            enabled,
            source,
            cost: None,
        }
    }
}

pub fn set_enabled(source: &Source, on: bool) -> Result<()> {
    unsafe {
        match source {
            Source::Approved { machine, list, entry } => {
                // Byte 0 is 2 for on and 3 for off. The last eight bytes say when it was turned off.
                let mut data = [0u8; 12];
                data[0] = if on { 2 } else { 3 };
                if !on {
                    let now = GetSystemTimeAsFileTime();
                    data[4..8].copy_from_slice(&now.dwLowDateTime.to_le_bytes());
                    data[8..].copy_from_slice(&now.dwHighDateTime.to_le_bytes());
                }
                let key = HSTRING::from(format!("{APPROVED}\\{list}"));
                RegSetKeyValueW(root(*machine), &key, &HSTRING::from(entry), REG_BINARY.0, Some(data.as_ptr().cast()), 12).ok()
            }
            Source::Store { keys } => {
                let state = if on { 2u32 } else { 1 };
                keys.iter().try_for_each(|key| RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), w!("State"), REG_DWORD.0, Some((&raw const state).cast()), 4).ok())
            }
        }
    }
}

/// Adds a program to the user's own `Run` key.
pub fn add(path: &str) -> Result<()> {
    let name = Path::new(path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let value: Vec<u16> = format!("\"{path}\"\0").encode_utf16().collect();
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN), &HSTRING::from(name), REG_SZ.0, Some(value.as_ptr().cast()), (value.len() * 2) as u32).ok() }
}

fn root(machine: bool) -> HKEY {
    if machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER }
}

fn approved(machine: bool, list: &str, entry: &str) -> bool {
    let mut data = [0u8; 16];
    let mut len = 16;
    let key = HSTRING::from(format!("{APPROVED}\\{list}"));
    let read = unsafe { RegGetValueW(root(machine), &key, &HSTRING::from(entry), RRF_RT_REG_BINARY, None, Some(data.as_mut_ptr().cast()), Some(&mut len)) };
    // Never switched before means on.
    read.is_err() || data[0] & 1 == 0
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0).ok().ok() };
    }
}

impl Key {
    fn open(root: HKEY, path: &str) -> Option<Self> {
        let mut key = HKEY::default();
        unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut key) }.is_ok().then_some(Self(key))
    }

    fn values(&self) -> Vec<(String, Vec<u8>)> {
        let mut list = Vec::new();
        for index in 0.. {
            let mut name = [0u16; 512];
            let mut name_len = 512;
            let mut data = vec![0u8; 8192];
            let mut len = data.len() as u32;
            let result = unsafe { RegEnumValueW(self.0, index, Some(PWSTR(name.as_mut_ptr())), &mut name_len, None, None, Some(data.as_mut_ptr()), Some(&mut len)) };
            if result.is_err() {
                break;
            }
            data.truncate(len as usize);
            list.push((String::from_utf16_lossy(&name[..name_len as usize]), data));
        }
        list
    }

    fn subkeys(&self) -> Vec<String> {
        let mut list = Vec::new();
        for index in 0.. {
            let mut name = [0u16; 512];
            let mut len = 512;
            if unsafe { RegEnumKeyExW(self.0, index, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) }.is_err() {
                break;
            }
            list.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        list
    }
}

fn store_apps() -> Vec<StartupApp> {
    let Some(packages) = Key::open(HKEY_CURRENT_USER, STORE) else { return Vec::new() };
    let mut found = Vec::new();
    for package in packages.subkeys() {
        let path = format!("{STORE}\\{package}");
        for task in Key::open(HKEY_CURRENT_USER, &path).map(|k| k.subkeys()).unwrap_or_default() {
            let key = format!("{path}\\{task}");
            let mut state = 0u32;
            let read = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(&key), w!("State"), RRF_RT_REG_DWORD, None, Some((&raw mut state).cast()), Some(&mut 4)) };
            if read.is_ok() {
                found.push((package.clone(), task, key, state));
            }
        }
    }
    if found.is_empty() {
        return Vec::new();
    }
    let ids = store_app_ids();
    let mut apps: Vec<StartupApp> = Vec::new();
    for (package, task, key, state) in found {
        // Packages that were removed leave their state behind.
        let Some(id) = ids.iter().find(|id| id.split('!').next() == Some(package.as_str())) else { continue };
        const ON: u32 = 2;
        const ON_BY_POLICY: u32 = 4;
        let enabled = matches!(state, ON | ON_BY_POLICY);
        if let Some(app) = apps.iter_mut().find(|a| a.command == *id)
            && let Source::Store { keys } = &mut app.source
        {
            keys.push(key);
            app.enabled |= enabled;
            continue;
        }
        let name = exe::store_app_name(id).unwrap_or(task);
        let app = Exe::store(id, &name);
        apps.push(StartupApp {
            name: name.into(),
            publisher: "".into(),
            command: id.clone(),
            exe: Some(Arc::new(app)),
            enabled,
            source: Source::Store { keys: vec![key] },
            cost: None,
        });
    }
    apps
}

/// Ids of all installed Store apps, as in `shell:AppsFolder`.
fn store_app_ids() -> Vec<String> {
    let read = || unsafe {
        let folder: IShellItem = SHCreateItemFromParsingName(w!("shell:AppsFolder"), None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut ids = Vec::new();
        loop {
            let mut item = [None];
            items.Next(&mut item, None)?;
            let Some(item) = item[0].take() else { return Ok::<_, windows::core::Error>(ids) };
            let name = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING)?;
            let id = name.to_string().unwrap_or_default();
            CoTaskMemFree(Some(name.0.cast()));
            if id.contains('!') {
                ids.push(id);
            }
        }
    };
    read().unwrap_or_default()
}

fn known_folder(id: &windows::core::GUID) -> Option<String> {
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        text
    }
}

fn link_target(path: &Path) -> Option<String> {
    if !path.extension()?.eq_ignore_ascii_case("lnk") {
        return None;
    }
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(path.as_os_str()), STGM_READ).ok()?;
        let mut target = [0u16; 1024];
        link.GetPath(&mut target, &mut WIN32_FIND_DATAW::default(), 0).ok()?;
        let end = target.iter().position(|&c| c == 0)?;
        (end > 0).then(|| format!("\"{}\"", String::from_utf16_lossy(&target[..end])))
    }
}

fn utf16(data: &[u8]) -> String {
    let units: Vec<u16> = data.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    String::from_utf16_lossy(&units).trim_end_matches('\0').to_owned()
}

fn expand(text: &str) -> String {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    let mut buffer = [0u16; 4096];
    let len = unsafe { ExpandEnvironmentStringsW(PCWSTR(HSTRING::from(text).as_ptr()), Some(&mut buffer)) } as usize;
    if len == 0 || len > buffer.len() { text.into() } else { String::from_utf16_lossy(&buffer[..len - 1]) }
}

/// Some apps start through an updater: `Update.exe --processStart Discord.exe`. The app is in the newest `app-…` folder.
fn updated_program(command: &str, updater: &str) -> Option<String> {
    let (_, rest) = command.split_once("--processStart")?;
    let name = rest.trim().trim_matches('"').split(['"', ' ']).next()?;
    let folders = std::fs::read_dir(Path::new(updater).parent()?).ok()?.flatten();
    let versions = folders.filter(|f| f.file_name().to_string_lossy().starts_with("app-"));
    let found = versions.map(|f| f.path().join(name)).filter(|p| p.is_file());
    Some(found.max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())?.to_string_lossy().into_owned())
}

/// Path of the exe at the start of a command line, with or without quotes.
pub fn program_of(command: &str) -> Option<String> {
    let command = command.trim();
    if let Some(quoted) = command.strip_prefix('"') {
        return quoted.split('"').next().map(str::to_owned);
    }
    // Without quotes the path may contain spaces, so try longer and longer pieces.
    let ends = command.match_indices(' ').map(|(i, _)| i).chain([command.len()]);
    ends.map(|end| &command[..end]).find(|p| Path::new(p).is_file()).or_else(|| command.split(' ').next()).map(str::to_owned)
}

/// Windows writes how much each program cost at sign-in to a file per user. The key is the lower-case path.
fn costs_at_last_sign_in() -> HashMap<String, Cost> {
    let folder = expand("%SystemRoot%\\System32\\WDI\\LogFiles\\StartupInfo");
    let newest = std::fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).max();
    let Some(data) = newest.and_then(|(_, path)| std::fs::read(path).ok()) else { return HashMap::new() };
    let text = if data.starts_with(&[0xFF, 0xFE]) { utf16(&data[2..]) } else { String::from_utf8_lossy(&data).into_owned() };
    parse_costs(&text)
}

fn parse_costs(xml: &str) -> HashMap<String, Cost> {
    let mut costs: HashMap<String, Cost> = HashMap::new();
    for block in xml.split("<Process ").skip(1) {
        let Some(path) = block.split_once("Name=\"").and_then(|(_, rest)| rest.split('"').next()) else { continue };
        let number = |tag: &str| {
            let (_, rest) = block.split_once(&format!("<{tag}"))?;
            rest.split_once('>')?.1.split('<').next()?.trim().parse::<u64>().ok()
        };
        let cost = costs.entry(path.replace("&amp;", "&").to_lowercase()).or_insert(Cost { cpu_ms: 0, disk_bytes: 0 });
        cost.cpu_ms += (number("CpuUsage").unwrap_or(0) / 1000) as u32;
        cost.disk_bytes += number("DiskUsage").unwrap_or(0);
    }
    costs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_sign_in_costs() {
        let xml = r#"<StartupData><Process Name="C:\Program Files\A &amp; B\App.exe" PID="1" StartedInTraceSec="7.8">
            <StartTime>2026/12/26:08:00:00</StartTime><CommandLine><![CDATA["C:\App.exe" -x]]></CommandLine>
            <DiskUsage Units="bytes">4194304</DiskUsage><CpuUsage Units="us">450000</CpuUsage><ParentPID>2</ParentPID></Process></StartupData>"#;
        let costs = parse_costs(xml);
        let cost = costs["c:\\program files\\a & b\\app.exe"];
        assert_eq!((cost.cpu_ms, cost.disk_bytes), (450, 4194304));
        assert!(cost.impact() == Impact::High);
    }

    #[test]
    fn finds_the_program_in_a_command() {
        assert_eq!(program_of("\"C:\\A b\\c.exe\" --x").unwrap(), "C:\\A b\\c.exe");
        assert_eq!(program_of("C:\\Windows\\explorer.exe /n").unwrap(), "C:\\Windows\\explorer.exe");
    }

    /// Prints this PC's startup apps: `cargo test -- --nocapture lists_startup`
    #[test]
    fn lists_startup() {
        for app in list() {
            println!("{} | {} | on={} admin={} icon={} | {}", app.name, app.publisher, app.enabled, app.source.needs_admin(), app.exe.is_some_and(|e| e.loaded_icon().is_some()), app.command);
        }
    }
}
