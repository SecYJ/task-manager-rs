//! A fast, dark replacement for the Windows Task Manager.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod assets;
#[cfg(feature = "drive")]
mod drive;
mod format;
mod i18n;
mod names;
mod settings;
mod sys;
mod theme;
mod ui;

use std::time::Instant;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, point, prelude::*, px, size};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Win32::{
        Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM},
        System::Threading::{CreateMutexW, WaitForSingleObject},
        UI::WindowsAndMessaging::{EnumWindows, GetPropW, SetPropW},
    },
    core::{BOOL, PCWSTR, w},
};

use crate::{settings::Settings, sys::actions};

fn main() {
    let started = Instant::now();
    // Windows itself passes the path of taskmgr.exe when this app replaces it. Such arguments are ignored.
    let has = |name: &str| std::env::args().any(|a| a == name);
    for (argument, on) in [("--replace-task-manager", true), ("--restore-task-manager", false)] {
        if has(argument) {
            std::process::exit(actions::set_replaces_task_manager(on).is_err() as i32);
        }
    }
    if !is_first_copy(has("--takeover")) {
        show_first_copy();
        return;
    }
    let measure = std::env::var_os("TASK_MANAGER_MEASURE");

    let settings = Settings::load();
    i18n::set_language(settings.language);
    let (pace, updates) = sys::start(settings.speed.interval());

    gpui_platform::application().with_assets(assets::Assets).run(move |cx: &mut App| {
        assets::load_fonts(cx);
        ui::bind_keys(cx);
        let options = WindowOptions {
            window_bounds: Some(window_bounds(&settings, cx)),
            window_min_size: Some(size(px(900.), px(560.))),
            titlebar: Some(TitlebarOptions { title: Some(i18n::t("Task Manager").into()), appears_transparent: true, ..Default::default() }),
            focus: !cfg!(feature = "drive"),
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| {
            if let Ok(RawWindowHandle::Win32(handle)) = HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
                unsafe { SetPropW(HWND(handle.hwnd.get() as *mut _), MARK, Some(HANDLE(1 as *mut _))).ok() };
                #[cfg(feature = "drive")]
                drive::hide(handle.hwnd.get());
            }
            if let Some(file) = measure {
                // Milliseconds until the first picture, and how many processes it showed.
                window.on_next_frame(move |window, cx| {
                    let time = started.elapsed().as_millis();
                    let shown = window.root::<ui::Root>().flatten().map_or(0, |root| root.read(cx).snapshot.processes.len());
                    std::fs::write(file, format!("{time} {shown}")).ok();
                });
            }
            #[cfg(feature = "drive")]
            if let Some(file) = std::env::var_os("TASK_MANAGER_DRIVE") {
                drive::listen(file, window, cx);
            }
            cx.new(|cx| ui::Root::new(settings, pace, updates, window, cx))
        })
        .detach_and_log_err(cx);
        if !cfg!(feature = "drive") {
            cx.activate(true);
        }
    });
}

/// Where the window was last time, or the middle of the screen if that place is gone.
fn window_bounds(settings: &Settings, cx: &App) -> WindowBounds {
    let saved = settings.window.map(|[x, y, width, height]| Bounds { origin: point(px(x), px(y)), size: size(px(width), px(height)) });
    let bounds = saved
        .filter(|b| b.size.width >= px(400.) && cx.displays().iter().any(|d| d.bounds().contains(&point(b.center().x, b.top() + px(16.)))))
        .unwrap_or_else(|| Bounds::centered(None, size(px(1200.), px(760.)), cx));
    if settings.maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) }
}

/// The window carries this mark, so a second copy finds it.
const MARK: PCWSTR = w!("TaskManager.Window");

/// Only one copy runs. A copy with administrator rights waits until the one it replaces is gone.
fn is_first_copy(takeover: bool) -> bool {
    unsafe {
        let mutex = CreateMutexW(None, true, w!("Local\\TaskManager.OneCopy"));
        match mutex {
            // Stays open until the program ends.
            Ok(_) if GetLastError() != ERROR_ALREADY_EXISTS => true,
            Ok(mutex) if takeover => {
                WaitForSingleObject(mutex, 5000);
                true
            }
            Ok(_) => false,
            Err(error) => error.code() != ERROR_ACCESS_DENIED.to_hresult(),
        }
    }
}

fn show_first_copy() {
    unsafe extern "system" fn check(window: HWND, _: LPARAM) -> BOOL {
        let found = unsafe { !GetPropW(window, MARK).is_invalid() };
        if found {
            actions::switch_to_window(window.0 as isize);
        }
        (!found).into()
    }
    unsafe { EnumWindows(Some(check), LPARAM(0)).ok() };
}
