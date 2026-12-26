//! Things the user can do to processes, sessions and the app itself.

use std::sync::LazyLock;

use super::nt;

use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_CANCELLED, FILETIME, HANDLE, HWND},
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::{Registry::*, Threading::*},
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::*},
    },
    core::{BOOL, HSTRING, PCWSTR, Result, w},
};

struct Opened(HANDLE);

impl Drop for Opened {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0).ok() };
    }
}

fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Result<Opened> {
    unsafe { OpenProcess(access, false, pid) }.map(Opened)
}

pub fn is_elevated() -> bool {
    static ELEVATED: LazyLock<bool> = LazyLock::new(|| unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let token = Opened(token);
        let mut elevation = TOKEN_ELEVATION::default();
        let size = size_of_val(&elevation) as u32;
        GetTokenInformation(token.0, TokenElevation, Some((&raw mut elevation).cast()), size, &mut 0).is_ok() && elevation.TokenIsElevated != 0
    });
    *ELEVATED
}

/// True when Windows itself stops working without this process.
pub fn is_critical(pid: u32) -> bool {
    let mut critical = BOOL::default();
    let asked = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).and_then(|p| unsafe { IsProcessCritical(p.0, &mut critical) });
    asked.is_ok() && critical.as_bool()
}

/// The process ended by itself in the meantime.
pub fn is_gone(error: &windows::core::Error) -> bool {
    use windows::Win32::Foundation::ERROR_INVALID_PARAMETER;
    error.code() == ERROR_INVALID_PARAMETER.to_hresult()
}

pub fn is_missing(error: &windows::core::Error) -> bool {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND].iter().any(|e| error.code() == e.to_hresult())
}

pub fn is_denied(error: &windows::core::Error) -> bool {
    use windows::Win32::Foundation::E_ACCESSDENIED;
    error.code() == E_ACCESSDENIED
}

pub fn command_line(pid: u32) -> Option<String> {
    nt::command_line(open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?.0)
}

/// From the lowest to the highest that is safe to offer.
pub const PRIORITIES: [(&str, PROCESS_CREATION_FLAGS); 5] = [
    ("Low", IDLE_PRIORITY_CLASS),
    ("Below normal", BELOW_NORMAL_PRIORITY_CLASS),
    ("Normal", NORMAL_PRIORITY_CLASS),
    ("Above normal", ABOVE_NORMAL_PRIORITY_CLASS),
    ("High", HIGH_PRIORITY_CLASS),
];

pub const NORMAL: usize = 2;

/// Index into `PRIORITIES`.
pub fn priority(pid: u32) -> Option<usize> {
    let class = unsafe { GetPriorityClass(open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?.0) };
    PRIORITIES.iter().position(|(_, c)| c.0 == class)
}

pub fn set_priority(pid: u32, index: usize) -> Result<()> {
    unsafe { SetPriorityClass(open(pid, PROCESS_SET_INFORMATION)?.0, PRIORITIES[index].1) }
}

/// Windows gives the number of an ended process to a new one. The start time tells them apart, so nothing else is ended.
pub fn end_process(pid: u32, created: i64) -> Result<()> {
    let process = open(pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION)?;
    let [mut start, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    unsafe {
        GetProcessTimes(process.0, &mut start, &mut exit, &mut kernel, &mut user)?;
        if ((start.dwHighDateTime as i64) << 32 | start.dwLowDateTime as i64) != created {
            return Ok(());
        }
        TerminateProcess(process.0, 1)
    }
}

/// Efficiency mode is what Windows 11 calls it: the lowest priority plus a power-saving scheduler hint.
/// `priority` is the one to go back to when it is turned off.
pub fn set_efficiency_mode(pid: u32, on: bool, priority: usize) -> Result<()> {
    let process = open(pid, PROCESS_SET_INFORMATION)?;
    let speed = PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: if on { speed } else { 0 },
        StateMask: if on { speed } else { 0 },
    };
    unsafe {
        SetPriorityClass(process.0, if on { IDLE_PRIORITY_CLASS } else { PRIORITIES[priority].1 })?;
        SetProcessInformation(process.0, ProcessPowerThrottling, (&raw const state).cast(), size_of_val(&state) as u32)
    }
}

pub fn switch_to_window(handle: isize) {
    let window = HWND(handle as *mut _);
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindowAsync(window, SW_RESTORE);
        }
        let _ = SetForegroundWindow(window);
    }
}

fn shell(verb: PCWSTR, file: &str, arguments: &str) -> Result<()> {
    let (file, arguments) = (HSTRING::from(file), HSTRING::from(arguments));
    let code = unsafe { ShellExecuteW(None, verb, &file, &arguments, None, SW_SHOWNORMAL) }.0 as isize;
    // Values up to 32 are errors.
    if code > 32 { Ok(()) } else { Err(windows::core::Error::from_thread()) }
}

/// Runs what the user typed, the way the Run box does.
pub fn run(command: &str, as_admin: bool) -> Result<()> {
    let command = command.trim();
    let (file, arguments) = match command.strip_prefix('"').and_then(|c| c.split_once('"')) {
        Some((file, arguments)) => (file, arguments.trim()),
        // A path with spaces but no quotes is one file if it exists.
        None if std::path::Path::new(command).exists() => (command, ""),
        None => command.split_once(' ').unwrap_or((command, "")),
    };
    shell(if as_admin { w!("runas") } else { PCWSTR::null() }, file, arguments)
}

pub fn open_settings(page: &str) {
    shell(w!("open"), page, "").ok();
}

/// Asks for administrator rights and starts a second copy. True when it started, so this one can close.
pub fn restart_as_admin(arguments: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    shell(w!("runas"), &exe.to_string_lossy(), arguments).is_ok()
}

pub fn was_cancelled(error: &windows::core::Error) -> bool {
    error.code() == ERROR_CANCELLED.to_hresult()
}

const TASKMGR_KEY: PCWSTR = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Image File Execution Options\\taskmgr.exe");

/// Whether Ctrl+Shift+Esc and the taskbar menu open this app instead of the Windows one.
pub fn replaces_task_manager() -> bool {
    let mut buffer = [0u16; 600];
    let mut bytes = size_of_val(&buffer) as u32;
    let read = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, TASKMGR_KEY, w!("Debugger"), RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut bytes)) };
    let own = std::env::current_exe().map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default();
    read.is_ok() && String::from_utf16_lossy(&buffer[..bytes as usize / 2]).to_lowercase().contains(&own)
}

/// Uses the setting that Microsoft documents for debuggers. Needs administrator rights, and undoes cleanly.
pub fn set_replaces_task_manager(on: bool) -> Result<()> {
    unsafe {
        if !on {
            return RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, TASKMGR_KEY, w!("Debugger")).ok();
        }
        let own = std::env::current_exe().map_err(|_| windows::core::Error::from_thread())?;
        let value: Vec<u16> = format!("\"{}\"\0", own.display()).encode_utf16().collect();
        RegSetKeyValueW(HKEY_LOCAL_MACHINE, TASKMGR_KEY, w!("Debugger"), REG_SZ.0, Some(value.as_ptr().cast()), (value.len() * 2) as u32).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Works on a process of its own, which it also ends.
    #[test]
    fn efficiency_mode_goes_back_to_the_old_priority() {
        let mut child = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let pid = child.id();
        const ABOVE_NORMAL: usize = 3;
        set_priority(pid, ABOVE_NORMAL).unwrap();
        // Windows needs a few milliseconds until it reports the change.
        let becomes = |expected| {
            (0..100).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(10));
                nt::is_throttled(open(pid, PROCESS_QUERY_LIMITED_INFORMATION).unwrap().0) == expected
            })
        };
        assert!(becomes(false));
        set_efficiency_mode(pid, true, ABOVE_NORMAL).unwrap();
        assert!(becomes(true));
        assert_eq!(priority(pid), Some(0));
        set_efficiency_mode(pid, false, ABOVE_NORMAL).unwrap();
        assert!(becomes(false));
        assert_eq!(priority(pid), Some(ABOVE_NORMAL));

        // A wrong start time means that the number belongs to another process now.
        end_process(pid, 1).unwrap();
        assert!(child.try_wait().unwrap().is_none());
        let created = {
            let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).unwrap();
            let [mut start, mut a, mut b, mut c] = [FILETIME::default(); 4];
            unsafe { GetProcessTimes(process.0, &mut start, &mut a, &mut b, &mut c).unwrap() };
            (start.dwHighDateTime as i64) << 32 | start.dwLowDateTime as i64
        };
        end_process(pid, created).unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(1));
    }
}
