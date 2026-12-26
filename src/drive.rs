//! Test driver, only in builds with `--features drive`. It reads steps from a file and plays them inside the app,
//! so the app can be tested in the background without taking the keyboard and mouse away from the user.

use std::time::Duration;

use gpui::*;

/// Moves the window beside the screen, where it does not disturb anybody.
pub fn hide(window: isize) {
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
    unsafe { SetWindowPos(HWND(window as *mut _), Some(HWND_BOTTOM), -6000, 100, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE).ok() };
}

/// Steps, one per line: `key ctrl-2`, `type chrome`, `click 100 200`, `right 100 200`, `double 100 200`, `move 100 200`, `wait 300`
pub fn listen(file: std::ffi::OsString, window: &mut Window, cx: &mut App) {
    window
        .spawn(cx, async move |cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                let Ok(steps) = std::fs::read_to_string(&file) else { continue };
                for step in steps.lines() {
                    let (kind, value) = step.trim().split_once(' ').unwrap_or((step.trim(), ""));
                    if kind == "wait" {
                        cx.background_executor().timer(Duration::from_millis(value.parse().unwrap_or(0))).await;
                    } else if cx.update(|window, cx| play(kind, value, window, cx)).is_err() {
                        return;
                    }
                    cx.background_executor().timer(Duration::from_millis(60)).await;
                }
                std::fs::remove_file(&file).ok();
            }
        })
        .detach();
}

fn play(kind: &str, value: &str, window: &mut Window, cx: &mut App) {
    match kind {
        "key" => drop(window.dispatch_keystroke(Keystroke::parse(String::from(value).leak()).expect("unknown key"), cx)),
        "type" => {
            for letter in value.chars() {
                let key = Keystroke { modifiers: Modifiers::default(), key: letter.to_string(), key_char: Some(letter.to_string()) };
                window.dispatch_keystroke(key, cx);
            }
        }
        _ => {
            let numbers: Vec<f32> = value.split(' ').filter_map(|n| n.parse().ok()).collect();
            let position = point(px(numbers[0]), px(numbers[1]));
            let modifiers = Modifiers::default();
            window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers }), cx);
            let button = if kind == "right" { MouseButton::Right } else { MouseButton::Left };
            let clicks = match kind {
                "move" => 0,
                "double" => 2,
                _ => 1,
            };
            for click_count in 1..=clicks {
                window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count, first_mouse: false }), cx);
                window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count }), cx);
            }
        }
    }
}
