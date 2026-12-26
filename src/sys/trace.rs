//! Network traffic per process, from the kernel's own event stream. Windows gives it to administrators only.

use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};

use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, ERROR_SUCCESS},
        System::Diagnostics::Etw::*,
    },
    core::{GUID, HSTRING, PCWSTR, PWSTR, w},
};

const KERNEL_NETWORK: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
const SESSION: PCWSTR = w!("TaskManagerNetwork");
/// TCP and UDP over IPv4 and IPv6.
const KEYWORDS: u64 = 0x10 | 0x20;

static BYTES: LazyLock<Mutex<HashMap<u32, u64>>> = LazyLock::new(Default::default);

pub struct NetworkTrace {
    session: CONTROLTRACE_HANDLE,
}

#[repr(C)]
struct Properties {
    head: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}

impl Properties {
    fn new() -> Self {
        let mut head = EVENT_TRACE_PROPERTIES::default();
        head.Wnode.BufferSize = size_of::<Self>() as u32;
        head.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        // Time stamps from the system clock.
        head.Wnode.ClientContext = 2;
        head.BufferSize = 64;
        head.MinimumBuffers = 4;
        head.MaximumBuffers = 16;
        head.FlushTimer = 1;
        head.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        head.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        Self { head, name: [0; 64] }
    }
}

impl NetworkTrace {
    pub fn start() -> Option<Self> {
        unsafe {
            let mut session = CONTROLTRACE_HANDLE::default();
            let mut result = StartTraceW(&mut session, SESSION, &mut Properties::new().head);
            if result == ERROR_ALREADY_EXISTS {
                // Left over from a run that was ended from outside.
                stop(CONTROLTRACE_HANDLE::default());
                result = StartTraceW(&mut session, SESSION, &mut Properties::new().head);
            }
            if result != ERROR_SUCCESS {
                return None;
            }
            let trace = Self { session };
            let enable = EVENT_CONTROL_CODE_ENABLE_PROVIDER.0;
            if EnableTraceEx2(session, &KERNEL_NETWORK, enable, TRACE_LEVEL_INFORMATION as u8, KEYWORDS, 0, 0, None) != ERROR_SUCCESS {
                return None;
            }
            std::thread::Builder::new().name("network trace".into()).spawn(read_events).ok()?;
            Some(trace)
        }
    }

    /// Bytes per process since the last call.
    pub fn take(&self) -> HashMap<u32, u64> {
        std::mem::take(&mut *BYTES.lock().unwrap())
    }
}

impl Drop for NetworkTrace {
    fn drop(&mut self) {
        stop(self.session);
    }
}

fn stop(session: CONTROLTRACE_HANDLE) {
    unsafe {
        let _ = ControlTraceW(session, SESSION, &mut Properties::new().head, EVENT_TRACE_CONTROL_STOP);
    }
}

/// Sessions outlive the program that started them, so the app calls this when it closes.
pub fn stop_session() {
    if super::actions::is_elevated() {
        stop(CONTROLTRACE_HANDLE::default());
    }
}

fn read_events() {
    unsafe {
        let mut name = HSTRING::from(SESSION.to_string().unwrap_or_default()).to_vec();
        name.push(0);
        let mut log = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(name.as_mut_ptr()), ..Default::default() };
        log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        log.Anonymous2.EventRecordCallback = Some(on_event);
        let trace = OpenTraceW(&mut log);
        // Returns when the session stops.
        let _ = ProcessTrace(&[trace], None, None);
        let _ = CloseTrace(trace);
    }
}

unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    let record = unsafe { &*record };
    // Sent and received data for TCP v4, TCP v6, UDP v4 and UDP v6.
    if !matches!(record.EventHeader.EventDescriptor.Id, 10 | 11 | 26 | 27 | 42 | 43 | 58 | 59) || record.UserDataLength < 8 {
        return;
    }
    // Every one of them starts with the process id and the size.
    let [pid, size] = unsafe { record.UserData.cast::<[u32; 2]>().read_unaligned() };
    *BYTES.lock().unwrap().entry(pid).or_default() += size as u64;
}
