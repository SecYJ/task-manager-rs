//! Windows services: list, start, stop, restart.

use std::{collections::HashMap, sync::Arc, time::Duration};

use windows::{
    Win32::{Foundation::ERROR_MORE_DATA, System::Services::*},
    core::{HSTRING, PCWSTR, Result},
};

#[derive(Clone, PartialEq)]
pub struct Service {
    /// Short key, such as `wuauserv`.
    pub id: Arc<str>,
    pub name: Arc<str>,
    pub description: Arc<str>,
    pub group: Arc<str>,
    pub pid: u32,
    pub state: State,
    pub start: Start,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum State {
    Running,
    Paused,
    Pending,
    Stopped,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Start {
    Auto,
    Delayed,
    Manual,
    Disabled,
}

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseServiceHandle(self.0).ok() };
    }
}

fn manager(access: u32) -> Result<Handle> {
    unsafe { OpenSCManagerW(None, None, access) }.map(Handle)
}

/// Calls `visit` with the short name, display name and status of every service.
fn each(mut visit: impl FnMut(PCWSTR, PCWSTR, &SERVICE_STATUS_PROCESS)) -> Option<()> {
    let manager = manager(SC_MANAGER_ENUMERATE_SERVICE).ok()?;
    let mut buffer = vec![0u64; 32 * 1024];
    let mut resume = 0;
    loop {
        let (mut needed, mut count) = (0, 0);
        let bytes = unsafe { std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast::<u8>(), buffer.len() * 8) };
        let result = unsafe { EnumServicesStatusExW(manager.0, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL, Some(bytes), &mut needed, &mut count, Some(&mut resume), None) };
        let more = result.as_ref().is_err_and(|e| e.code() == ERROR_MORE_DATA.to_hresult());
        if result.is_err() && !more {
            return None;
        }
        let list = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(), count as usize) };
        for service in list {
            visit(PCWSTR(service.lpServiceName.0), PCWSTR(service.lpDisplayName.0), &service.ServiceStatusProcess);
        }
        if !more {
            return Some(());
        }
    }
}

fn text(value: PCWSTR) -> Arc<str> {
    if value.is_null() { "".into() } else { unsafe { value.to_string() }.unwrap_or_default().into() }
}

/// Services that run once per user are listed as `CDPUserSvc_c2b27`. Their template has the readable name.
fn display_name(manager: &Handle, name: PCWSTR) -> Arc<str> {
    let name = text(name);
    let Some((template, suffix)) = name.rsplit_once('_') else { return name };
    if suffix.len() < 4 || !suffix.bytes().all(|b| b.is_ascii_hexdigit()) {
        return name;
    }
    let mut buffer = [0u16; 256];
    let mut len = buffer.len() as u32;
    let output = Some(windows::core::PWSTR(buffer.as_mut_ptr()));
    match unsafe { GetServiceDisplayNameW(manager.0, &HSTRING::from(template), output, &mut len) } {
        Ok(()) => String::from_utf16_lossy(&buffer[..len as usize]).trim_end_matches('\0').into(),
        Err(_) => template.into(),
    }
}

/// Names of the running services, by the process that hosts them.
pub fn by_process() -> HashMap<u32, Vec<Arc<str>>> {
    let mut map: HashMap<u32, Vec<Arc<str>>> = HashMap::new();
    let Ok(manager) = manager(SC_MANAGER_CONNECT) else { return map };
    each(|_, name, status| {
        if status.dwProcessId != 0 {
            map.entry(status.dwProcessId).or_default().push(display_name(&manager, name));
        }
    });
    map
}

/// `previous` saves reading the configuration of services that are already known.
pub fn list(previous: &[Service]) -> Vec<Service> {
    let known: HashMap<&str, &Service> = previous.iter().map(|s| (&*s.id, s)).collect();
    let Ok(manager) = manager(SC_MANAGER_CONNECT) else { return Vec::new() };
    let mut list = Vec::with_capacity(350);
    each(|id, name, status| {
        let state = match status.dwCurrentState {
            SERVICE_RUNNING => State::Running,
            SERVICE_PAUSED => State::Paused,
            SERVICE_STOPPED => State::Stopped,
            _ => State::Pending,
        };
        let id = text(id);
        let mut service = match known.get(&*id) {
            Some(&service) => service.clone(),
            None => {
                let (start, group, description) = config(&manager, &id).unwrap_or((Start::Manual, "".into(), "".into()));
                Service { name: display_name(&manager, name), id, description, group, pid: 0, state, start }
            }
        };
        service.state = state;
        service.pid = status.dwProcessId;
        list.push(service);
    });
    list
}

fn config(manager: &Handle, id: &str) -> Option<(Start, Arc<str>, Arc<str>)> {
    unsafe {
        let service = Handle(OpenServiceW(manager.0, &HSTRING::from(id), SERVICE_QUERY_CONFIG).ok()?);
        let mut buffer = vec![0u64; 1024];
        let config = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        QueryServiceConfigW(service.0, Some(config), 8192, &mut 0).ok()?;
        let mut start = match (*config).dwStartType {
            SERVICE_AUTO_START => Start::Auto,
            SERVICE_DISABLED => Start::Disabled,
            _ => Start::Manual,
        };
        // The host group is the value of `-k` in the command line.
        let command = text(PCWSTR((*config).lpBinaryPathName.0));
        let group = command.split_once(" -k ").map(|(_, rest)| rest.split(' ').next().unwrap_or("")).unwrap_or("").into();
        let mut read = |level| {
            let bytes = std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast::<u8>(), 8192);
            QueryServiceConfig2W(service.0, level, Some(bytes), &mut 0).is_ok().then(|| buffer.as_ptr())
        };
        if start == Start::Auto
            && let Some(delayed) = read(SERVICE_CONFIG_DELAYED_AUTO_START_INFO)
            && (*delayed.cast::<SERVICE_DELAYED_AUTO_START_INFO>()).fDelayedAutostart.as_bool()
        {
            start = Start::Delayed;
        }
        let description = read(SERVICE_CONFIG_DESCRIPTION).map(|d| text(PCWSTR((*d.cast::<SERVICE_DESCRIPTIONW>()).lpDescription.0))).unwrap_or_default();
        Some((start, group, description))
    }
}

pub fn start(id: &str) -> Result<()> {
    let manager = manager(SC_MANAGER_CONNECT)?;
    unsafe {
        let service = Handle(OpenServiceW(manager.0, &HSTRING::from(id), SERVICE_START)?);
        StartServiceW(service.0, None)
    }
}

pub fn stop(id: &str) -> Result<()> {
    let manager = manager(SC_MANAGER_CONNECT)?;
    unsafe {
        let service = Handle(OpenServiceW(manager.0, &HSTRING::from(id), SERVICE_STOP)?);
        ControlService(service.0, SERVICE_CONTROL_STOP, &mut SERVICE_STATUS::default())
    }
}

/// Stops the service, waits up to ten seconds, and starts it again.
pub fn restart(id: &str) -> Result<()> {
    let manager = manager(SC_MANAGER_CONNECT)?;
    unsafe {
        let service = Handle(OpenServiceW(manager.0, &HSTRING::from(id), SERVICE_STOP | SERVICE_START | SERVICE_QUERY_STATUS)?);
        let mut status = SERVICE_STATUS::default();
        ControlService(service.0, SERVICE_CONTROL_STOP, &mut status)?;
        for _ in 0..100 {
            QueryServiceStatus(service.0, &mut status)?;
            if status.dwCurrentState == SERVICE_STOPPED {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        StartServiceW(service.0, None)
    }
}
