//! The few native calls and structures that the `windows` crate does not describe fully.

use std::ffi::c_void;
use windows::Win32::Foundation::UNICODE_STRING;

pub const SYSTEM_PROCESS_INFORMATION: u32 = 5;
pub const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION: u32 = 8;
pub const SYSTEM_PROCESS_ID_INFORMATION: u32 = 88;
/// Same as class 5, plus per-process disk counters. Needs administrator rights.
pub const SYSTEM_FULL_PROCESS_INFORMATION: u32 = 148;
pub const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;

const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;

windows::core::link!("ntdll.dll" "system" fn NtQuerySystemInformation(class: u32, info: *mut c_void, len: u32, needed: *mut u32) -> i32);
windows::core::link!("ntdll.dll" "system" fn NtQueryInformationProcess(process: *mut c_void, class: u32, info: *mut c_void, len: u32, needed: *mut u32) -> i32);

#[repr(C)]
pub struct ProcessInfo {
    pub next: u32,
    pub threads: u32,
    pub private_working_set: i64,
    pub hard_faults: u32,
    pub threads_high: u32,
    pub cycles: u64,
    pub create_time: i64,
    pub user_time: i64,
    pub kernel_time: i64,
    pub image_name: UNICODE_STRING,
    pub base_priority: i32,
    pub pid: usize,
    pub parent: usize,
    pub handles: u32,
    pub session: u32,
    pub key: usize,
    pub peak_virtual: usize,
    pub virtual_size: usize,
    pub page_faults: u32,
    pub peak_working_set: usize,
    pub working_set: usize,
    pub peak_paged_pool: usize,
    pub paged_pool: usize,
    pub peak_nonpaged_pool: usize,
    pub nonpaged_pool: usize,
    pub pagefile: usize,
    pub peak_pagefile: usize,
    pub private_bytes: usize,
    pub read_ops: i64,
    pub write_ops: i64,
    pub other_ops: i64,
    pub read_bytes: i64,
    pub write_bytes: i64,
    pub other_bytes: i64,
}

#[repr(C)]
pub struct ThreadInfo {
    pub kernel_time: i64,
    pub user_time: i64,
    pub create_time: i64,
    pub wait_time: u32,
    pub start_address: usize,
    pub client_id: [usize; 2],
    pub priority: i32,
    pub base_priority: i32,
    pub context_switches: u32,
    pub state: u32,
    pub wait_reason: u32,
}

/// Follows the thread array in `SYSTEM_FULL_PROCESS_INFORMATION`.
#[repr(C)]
pub struct DiskCounters {
    pub bytes_read: u64,
    pub bytes_written: u64,
}

/// In the full class every thread entry carries stack and TEB details as well.
pub const EXTENDED_THREAD_SIZE: usize = 136;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ProcessorTimes {
    pub idle: i64,
    /// Includes idle time.
    pub kernel: i64,
    pub user: i64,
    pub dpc: i64,
    pub interrupt: i64,
    pub interrupts: u32,
}

/// Fills `buffer` with a variable-size information class, growing it when needed.
pub fn query_system(class: u32, buffer: &mut Vec<u64>) -> bool {
    loop {
        let mut needed = 0;
        let bytes = (buffer.len() * 8) as u32;
        let status = unsafe { NtQuerySystemInformation(class, buffer.as_mut_ptr().cast(), bytes, &mut needed) };
        if status != STATUS_INFO_LENGTH_MISMATCH {
            return status >= 0;
        }
        buffer.resize(needed as usize / 8 + 8192, 0);
    }
}

/// Path of a process image in NT form (`\Device\HarddiskVolume3\…`). Works for every process, with no handle.
pub fn image_path(pid: u32) -> Option<String> {
    #[repr(C)]
    struct Query {
        pid: usize,
        name: UNICODE_STRING,
    }
    let mut buffer = vec![0u16; 1024];
    let mut query = Query { pid: pid as usize, name: UNICODE_STRING { Length: 0, MaximumLength: 2048, Buffer: windows::core::PWSTR(buffer.as_mut_ptr()) } };
    let status = unsafe { NtQuerySystemInformation(SYSTEM_PROCESS_ID_INFORMATION, (&raw mut query).cast(), size_of::<Query>() as u32, std::ptr::null_mut()) };
    (status >= 0 && query.name.Length > 0).then(|| String::from_utf16_lossy(&buffer[..query.name.Length as usize / 2]))
}

pub fn processor_times(count: usize) -> Vec<ProcessorTimes> {
    let mut times = vec![ProcessorTimes::default(); count];
    let bytes = size_of_val(times.as_slice()) as u32;
    unsafe { NtQuerySystemInformation(SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION, times.as_mut_ptr().cast(), bytes, std::ptr::null_mut()) };
    times
}

/// Whether the process runs with the power-saving scheduler hint. The documented call for this needs Windows 11.
pub fn is_throttled(process: windows::Win32::Foundation::HANDLE) -> bool {
    const PROCESS_POWER_THROTTLING_STATE: u32 = 77;
    const EXECUTION_SPEED: u32 = 1;
    let mut state = [1u32, 0, 0]; // version, control mask, state mask
    let status = unsafe { NtQueryInformationProcess(process.0, PROCESS_POWER_THROTTLING_STATE, state.as_mut_ptr().cast(), 12, &mut 0) };
    status >= 0 && state[2] & EXECUTION_SPEED != 0
}

pub fn command_line(process: windows::Win32::Foundation::HANDLE) -> Option<String> {
    let mut buffer = vec![0u64; 1024];
    loop {
        let mut needed = 0;
        let bytes = (buffer.len() * 8) as u32;
        let status = unsafe { NtQueryInformationProcess(process.0, PROCESS_COMMAND_LINE_INFORMATION, buffer.as_mut_ptr().cast(), bytes, &mut needed) };
        if status == STATUS_INFO_LENGTH_MISMATCH && needed > bytes {
            buffer.resize(needed as usize / 8 + 1, 0);
            continue;
        }
        if status < 0 {
            return None;
        }
        let text = unsafe { &*buffer.as_ptr().cast::<UNICODE_STRING>() };
        if text.Buffer.is_null() {
            return None;
        }
        return Some(String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text.Buffer.0, text.Length as usize / 2) }));
    }
}
