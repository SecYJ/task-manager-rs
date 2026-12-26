//! Signed-in users, and who owns each process.

use std::{collections::HashMap, sync::Arc};

use windows::{
    Win32::{
        Security::{LookupAccountSidW, PSID, SID_NAME_USE},
        System::{RemoteDesktop::*, Shutdown::LockWorkStation},
    },
    core::{PWSTR, Result},
};

#[derive(Clone, PartialEq)]
pub struct User {
    pub session: u32,
    pub name: Arc<str>,
    pub active: bool,
}

pub fn list() -> Vec<User> {
    let mut sessions = std::ptr::null_mut::<WTS_SESSION_INFOW>();
    let mut count = 0;
    let mut users = Vec::new();
    unsafe {
        if WTSEnumerateSessionsW(None, 0, 1, &mut sessions, &mut count).is_err() {
            return users;
        }
        for session in std::slice::from_raw_parts(sessions, count as usize) {
            let mut text = PWSTR::null();
            let mut bytes = 0;
            if WTSQuerySessionInformationW(None, session.SessionId, WTSUserName, &mut text, &mut bytes).is_err() {
                continue;
            }
            let name = text.to_string().unwrap_or_default();
            WTSFreeMemory(text.0.cast());
            if !name.is_empty() {
                users.push(User { session: session.SessionId, name: name.into(), active: session.State == WTSActive });
            }
        }
        WTSFreeMemory(sessions.cast());
    }
    users
}

pub fn own_session() -> u32 {
    let mut session = 0;
    unsafe {
        use windows::Win32::System::Threading::GetCurrentProcessId;
        ProcessIdToSessionId(GetCurrentProcessId(), &mut session).ok();
    }
    session
}

pub fn lock() -> Result<()> {
    unsafe { LockWorkStation() }
}

pub fn disconnect(session: u32) -> Result<()> {
    unsafe { WTSDisconnectSession(None, session, false) }
}

pub fn sign_out(session: u32) -> Result<()> {
    unsafe { WTSLogoffSession(None, session, false) }
}

/// Account names by process. Without administrator rights Windows leaves out system processes.
pub fn owners() -> HashMap<u32, Arc<str>> {
    let mut list = std::ptr::null_mut::<WTS_PROCESS_INFOW>();
    let mut count = 0;
    let mut owners = HashMap::new();
    unsafe {
        if WTSEnumerateProcessesW(None, 0, 1, &mut list, &mut count).is_err() {
            return owners;
        }
        let mut names: HashMap<Vec<u8>, Arc<str>> = HashMap::new();
        for process in std::slice::from_raw_parts(list, count as usize) {
            if process.pUserSid.is_invalid() {
                continue;
            }
            let len = windows::Win32::Security::GetLengthSid(process.pUserSid) as usize;
            let sid = std::slice::from_raw_parts(process.pUserSid.0.cast::<u8>(), len).to_vec();
            let name = names.entry(sid).or_insert_with(|| account_name(process.pUserSid).unwrap_or_default().into());
            owners.insert(process.ProcessId, name.clone());
        }
        WTSFreeMemory(list.cast());
    }
    owners
}

fn account_name(sid: PSID) -> Option<String> {
    let (mut name, mut domain) = ([0u16; 256], [0u16; 256]);
    let (mut name_len, mut domain_len) = (256, 256);
    let mut kind = SID_NAME_USE::default();
    unsafe { LookupAccountSidW(None, sid, Some(PWSTR(name.as_mut_ptr())), &mut name_len, Some(PWSTR(domain.as_mut_ptr())), &mut domain_len, &mut kind) }.ok()?;
    Some(String::from_utf16_lossy(&name[..name_len as usize]))
}

#[cfg(test)]
mod tests {
    #[test]
    fn lists_users() {
        super::list().iter().for_each(|u| println!("{} session {} active {}", u.name, u.session, u.active));
        let owners = super::owners();
        let mut count = std::collections::BTreeMap::new();
        owners.values().for_each(|n| *count.entry(n.clone()).or_insert(0) += 1);
        println!("{} {count:?}", owners.len());
        for s in crate::sys::services::list(&[]).iter().take(400).step_by(12) {
            println!("{} | {} | {:?} {:?} {} {} | {}", s.id, s.name, s.state, s.start, s.pid, s.group, s.description);
        }
    }
}
