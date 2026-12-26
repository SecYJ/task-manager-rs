//! The interface in Chinese and English. English texts in the code are the keys.

use std::{
    collections::HashMap,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

use gpui::SharedString;
use windows::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    Globalization::GetUserDefaultUILanguage,
    System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
};

use crate::names;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Chinese,
    English,
}

impl Language {
    pub fn of_windows() -> Self {
        const CHINESE: u16 = 0x04;
        let language = unsafe { GetUserDefaultUILanguage() };
        if language & 0x3ff == CHINESE { Self::Chinese } else { Self::English }
    }

    pub fn other(self) -> Self {
        if self == Self::Chinese { Self::English } else { Self::Chinese }
    }
}

static CHINESE: AtomicBool = AtomicBool::new(false);

pub fn set_language(language: Language) {
    CHINESE.store(language == Language::Chinese, Relaxed);
}

pub fn is_chinese() -> bool {
    CHINESE.load(Relaxed)
}

/// The text in the language of the interface.
pub fn t(text: &'static str) -> &'static str {
    static TABLE: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| TEXTS.iter().copied().collect());
    if !is_chinese() {
        return text;
    }
    TABLE.get(text).copied().unwrap_or(text)
}

/// Translates a sentence and puts the values into its `{}`.
pub fn fill(template: &'static str, values: &[&str]) -> String {
    let mut parts = t(template).split("{}");
    let mut text = parts.next().unwrap_or_default().to_owned();
    for (part, value) in parts.zip(values) {
        text.push_str(value);
        text.push_str(part);
    }
    text
}

/// A day in local time from seconds since 1970.
pub fn date(seconds: u64) -> String {
    let ticks = (seconds + 11_644_473_600) * 10_000_000;
    let time = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&time, &mut utc).ok();
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok();
    }
    let (year, month, day) = (local.wYear, local.wMonth, local.wDay);
    if is_chinese() {
        return format!("{year} 年 {month} 月 {day} 日");
    }
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    format!("{day} {} {year}", MONTHS[(month.clamp(1, 12) - 1) as usize])
}

/// The Chinese name of a program or service, if there is a well-known one.
pub fn program_name(name: &str) -> Option<String> {
    names::translate(name)
}

/// The one name to use inside a sentence.
pub fn shown_name(name: &SharedString, translate: bool) -> String {
    (translate && is_chinese()).then(|| names::translate(name)).flatten().unwrap_or_else(|| name.to_string())
}

const TEXTS: &[(&str, &str)] = &[
    // Tabs and frame
    ("Task Manager", "任务管理器"),
    ("Processes", "进程"),
    ("Performance", "性能"),
    ("App history", "应用历史"),
    ("Startup", "启动应用"),
    ("Users", "用户"),
    ("Details", "详细信息"),
    ("Services", "服务"),
    ("Settings", "设置"),
    ("Search", "搜索"),
    (": ", "："),
    // Units of time
    ("d", "天"),
    ("h", "小时"),
    ("min", "分钟"),
    // Processes
    ("All", "全部"),
    ("Apps", "应用"),
    ("Background", "后台"),
    ("Windows", "Windows"),
    ("Background processes", "后台进程"),
    ("Windows processes", "Windows 进程"),
    ("Name", "名称"),
    ("CPU", "CPU"),
    ("Memory", "内存"),
    ("Disk", "磁盘"),
    ("Network", "网络"),
    ("GPU", "GPU"),
    ("of", "共"),
    ("Run new task", "运行新任务"),
    ("Translate names", "翻译名称"),
    ("Shows Windows names in both languages. Key: T", "同时显示系统程序的中英文名称。按键：T"),
    ("Estimate: Windows gives exact disk numbers per process to administrators only.", "估算值：Windows 只向管理员提供每个进程的准确磁盘读写。"),
    (
        "Windows shows network use per process to administrators only. You can restart as administrator in Settings.",
        "Windows 只向管理员提供每个进程的网络用量。可以在“设置”里以管理员身份重新启动。",
    ),
    ("GPU process", "图形处理进程"),
    ("Extension", "扩展程序"),
    ("Page", "网页"),
    ("Crash handler", "崩溃报告进程"),
    ("Network service", "网络服务"),
    ("Audio service", "音频服务"),
    ("Storage service", "存储服务"),
    ("Video capture service", "视频采集服务"),
    ("Node service", "Node 服务"),
    ("Utility service", "工具服务"),
    // The selected process
    ("End task", "结束任务"),
    ("End process tree", "结束进程树"),
    ("Switch to window", "切换到窗口"),
    ("Efficiency mode", "效率模式"),
    ("Turn on efficiency mode", "开启效率模式"),
    ("Leave efficiency mode", "退出效率模式"),
    ("Open file location", "打开文件位置"),
    ("Set priority", "设置优先级"),
    ("Copy path", "复制路径"),
    ("Copy command line", "复制命令行"),
    ("Search online", "在线搜索"),
    ("Low", "低"),
    ("Below normal", "低于正常"),
    ("Normal", "正常"),
    ("Above normal", "高于正常"),
    ("High", "高"),
    ("Medium", "中"),
    ("Cannot change {}", "无法更改 {}"),
    ("Cannot end {}", "无法结束 {}"),
    ("Efficiency mode is on for {}", "已开启效率模式：{}"),
    ("Efficiency mode is off for {}", "已退出效率模式：{}"),
    ("Windows does not tell where this file is", "Windows 没有提供这个文件的位置"),
    ("Windows does not tell this about the process", "Windows 没有提供这个进程的这项信息"),
    ("Copied", "已复制"),
    ("Windows allows this to administrators only", "Windows 只允许管理员这样做"),
    ("Windows cannot find it", "Windows 找不到它"),
    ("Windows protects it", "它受 Windows 保护"),
    ("Restart as administrator", "以管理员身份重新启动"),
    ("End {}?", "结束 {}？"),
    (
        "Windows needs this process. Ending it can make Windows unstable or shut it down at once, and you lose unsaved work.",
        "Windows 需要这个进程。结束它可能让系统不稳定或立刻关机，没有保存的内容会丢失。",
    ),
    ("End anyway", "仍然结束"),
    ("End {} and everything it started?", "结束 {} 和它启动的所有进程？"),
    ("This ends {} processes. Unsaved work in them is lost.", "这会结束 {} 个进程，其中没有保存的内容会丢失。"),
    ("Cancel", "取消"),
    // Run
    ("Program, folder, document or web address", "程序、文件夹、文档或网址"),
    ("With administrator rights", "使用管理员权限"),
    ("Browse", "浏览"),
    ("Run", "运行"),
    ("Cannot open {}", "无法打开 {}"),
    // Performance
    ("Speed", "速度"),
    ("Base speed", "基准速度"),
    ("Cores", "内核"),
    ("Logical processors", "逻辑处理器"),
    ("Up time", "运行时间"),
    ("L1 cache", "L1 缓存"),
    ("L2 cache", "L2 缓存"),
    ("L3 cache", "L3 缓存"),
    ("Virtualization", "虚拟化"),
    ("On", "已开启"),
    ("Off", "已关闭"),
    ("Yes", "是"),
    ("No", "否"),
    ("{} of {}", "{} / {}"),
    ("In use", "使用中"),
    ("Available", "可用"),
    ("Committed", "已提交"),
    ("Cached", "已缓存"),
    ("Paged pool", "分页缓冲池"),
    ("Non-paged pool", "非分页缓冲池"),
    ("Slots used", "已用插槽"),
    ("Hard disk", "机械硬盘"),
    ("SSD", "固态硬盘"),
    ("Read speed", "读取速度"),
    ("Write speed", "写入速度"),
    ("Response time", "响应时间"),
    ("Capacity", "容量"),
    ("Type", "类型"),
    ("System disk", "系统磁盘"),
    ("Page file", "页面文件"),
    ("Receive", "接收"),
    ("Send", "发送"),
    ("Received and sent", "接收和发送"),
    ("Sent", "发送"),
    ("Link speed", "连接速度"),
    ("Connection", "连接"),
    ("Wi-Fi", "Wi-Fi"),
    ("Ethernet", "以太网"),
    ("IPv4 address", "IPv4 地址"),
    ("IPv6 address", "IPv6 地址"),
    ("Own memory", "专用显存"),
    ("Shared memory", "共享显存"),
    ("Temperature", "温度"),
    ("Driver version", "驱动版本"),
    ("Copy details", "复制详情"),
    ("Details of all resources are on the clipboard", "所有资源的详情已复制到剪贴板"),
    ("1 min", "1 分钟"),
    ("5 min", "5 分钟"),
    ("1 hour", "1 小时"),
    ("30 s", "30 秒"),
    ("60 s ago", "60 秒前"),
    ("5 min ago", "5 分钟前"),
    ("2.5 min", "2.5 分钟"),
    ("1 hour ago", "1 小时前"),
    ("30 min", "30 分钟"),
    ("Now", "现在"),
    ("{} s ago", "{} 秒前"),
    ("{} min ago", "{} 分钟前"),
    ("Engines", "引擎"),
    ("3D", "3D"),
    ("Copy", "复制"),
    ("Video encode", "视频编码"),
    ("Video decode", "视频解码"),
    ("Read and write speed", "读写速度"),
    ("Highest", "最高"),
    ("Free", "空闲"),
    ("How memory is used", "内存的使用情况"),
    // History
    ("Processor time", "CPU 时间"),
    ("Read and written", "读取和写入"),
    ("Peak memory", "内存峰值"),
    ("Since {}", "起始日期：{}"),
    ("Counts every program that ran while Task Manager was open, with what it had used before.", "统计本应用打开期间运行过的所有程序，包括它们之前已经用掉的部分。"),
    ("Start again from zero", "清零重新统计"),
    // Startup
    ("Add app", "添加应用"),
    ("Cannot add this app", "无法添加这个应用"),
    ("{} will start with Windows", "{} 会随 Windows 启动"),
    ("{} will not start with Windows", "{} 不会再随 Windows 启动"),
    ("Startup apps add {} s to sign-in", "启动应用让登录多花 {} 秒"),
    ("{} apps are on, {} are off", "{} 个已开启，{} 个已关闭"),
    ("{} apps start with Windows", "{} 个应用随 Windows 启动"),
    ("Those that still run use {} of memory now", "其中仍在运行的现在占用 {} 内存"),
    ("Show time at sign-in", "查看登录耗时"),
    ("App", "应用"),
    ("Time at last sign-in", "上次登录耗时"),
    ("Memory now", "当前内存"),
    ("Impact", "影响"),
    ("Not measured", "未测量"),
    ("Not running", "未运行"),
    ("for all users", "所有用户"),
    // Users
    ("Lock", "锁定"),
    ("Cannot lock", "无法锁定"),
    ("Disconnect", "断开连接"),
    ("Cannot disconnect", "无法断开连接"),
    ("Disconnected", "已断开"),
    ("Sign out", "注销"),
    ("Sign out {}?", "注销 {}？"),
    ("Cannot sign out", "无法注销"),
    ("All your programs close, and unsaved work is lost.", "你的所有程序都会关闭，没有保存的内容会丢失。"),
    ("All programs of this user close, and unsaved work is lost.", "这个用户的所有程序都会关闭，没有保存的内容会丢失。"),
    // Details
    ("PID", "PID"),
    ("Status", "状态"),
    ("User name", "用户名"),
    ("Threads", "线程"),
    ("Handles", "句柄"),
    ("Description", "描述"),
    ("Running", "正在运行"),
    ("Suspended", "已挂起"),
    // Services
    ("Service name", "服务名称"),
    ("Starts", "启动方式"),
    ("Stopped", "已停止"),
    ("Changing", "正在变化"),
    ("Paused", "已暂停"),
    ("Automatically", "自动"),
    ("Automatically, later", "自动（延迟）"),
    ("When needed", "需要时"),
    ("Disabled", "已禁用"),
    ("Open Windows Services", "打开 Windows 服务"),
    ("Stop", "停止"),
    ("Restart", "重新启动"),
    ("Start service", "启动服务"),
    ("Show process", "查看进程"),
    ("Cannot stop {}", "无法停止 {}"),
    ("Cannot restart {}", "无法重新启动 {}"),
    ("Cannot start {}", "无法启动 {}"),
    ("{}: done", "{}：已完成"),
    // Search and commands
    ("Search processes, tabs and commands", "搜索进程、标签页和命令"),
    ("the last tab", "最后一个标签页"),
    ("Previous tab", "上一个标签页"),
    ("Next tab", "下一个标签页"),
    ("Go to", "前往"),
    ("Commands", "命令"),
    ("Switch to English", "切换到 English"),
    ("Switch to 中文", "切换到中文"),
    ("Stop translating names", "停止翻译名称"),
    ("Always on top", "始终置顶"),
    ("Stop keeping on top", "取消置顶"),
    ("Nothing found", "没有找到"),
    ("Move", "移动"),
    ("Close", "关闭"),
    // Settings
    ("Language", "语言"),
    (
        "Shows the names of Windows programs and services in both languages. Works without internet.",
        "同时显示系统程序和服务的中英文名称，不需要联网。",
    ),
    ("Update speed", "更新速度"),
    ("Open with", "启动时打开"),
    ("Last used", "上次的标签页"),
    ("Replace the Windows Task Manager", "取代 Windows 任务管理器"),
    (
        "Ctrl+Shift+Esc and the taskbar menu open this app. Windows asks for permission once. You can turn it off again here.",
        "Ctrl+Shift+Esc 和任务栏菜单会打开本应用。Windows 会请求一次许可，之后可以在这里关闭。",
    ),
    ("Ctrl+Shift+Esc now opens this app", "Ctrl+Shift+Esc 现在会打开本应用"),
    ("Ctrl+Shift+Esc opens the Windows Task Manager again", "Ctrl+Shift+Esc 已恢复为 Windows 自带的任务管理器"),
    ("Cannot change this setting", "无法更改这项设置"),
    ("Administrator", "管理员"),
    (
        "Needed for network use per process, exact disk numbers, sign-in times, and for ending protected programs.",
        "查看每个进程的网络用量、准确的磁盘读写、登录耗时，以及结束受保护的程序时需要。",
    ),
    ("Running as administrator", "正以管理员身份运行"),
    ("Shortcuts", "快捷键"),
    ("Go to tab 1 to 7", "前往第 1 到 7 个标签页"),
    ("Last tab", "最后一个标签页"),
    ("Search and commands", "搜索和命令"),
    ("Switch language", "切换语言"),
    ("Open or close an app's processes", "展开或收起应用的进程"),
    ("Menu of the selected process", "所选进程的菜单"),
    ("Update now", "立即更新"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Every text that the code hands to `t` or `fill` must exist in Chinese, with the same number of values.
    #[test]
    fn nothing_is_missing() {
        let table: HashMap<&str, &str> = TEXTS.iter().copied().collect();
        assert_eq!(table.len(), TEXTS.len(), "a text is listed twice");
        for (english, chinese) in TEXTS {
            assert_eq!(english.matches("{}").count(), chinese.matches("{}").count(), "{english}");
        }
        let mut missing = Vec::new();
        for folder in ["src", "src/ui", "src/sys"] {
            for file in std::fs::read_dir(folder).unwrap().flatten().filter(|f| f.path().is_file() && f.file_name() != "i18n.rs") {
                let code = std::fs::read_to_string(file.path()).unwrap();
                for call in ["t(\"", "fill(\"", "admin_note(\"", "if on { \"", "} else { \""] {
                    for (at, _) in code.match_indices(call) {
                        let text = code[at + call.len()..].split('"').next().unwrap();
                        let whole_word = !code[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_');
                        let is_text = text.starts_with(|c: char| c.is_uppercase() || c == '{') && text.len() > 1;
                        let is_text = is_text || call.contains('(');
                        if whole_word && is_text && !table.contains_key(text) {
                            missing.push(format!("{text:?} in {:?}", file.file_name()));
                        }
                    }
                }
            }
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn fills_in_values() {
        assert_eq!(fill("{} of {}", &["1", "4"]), "1 of 4");
    }
}
