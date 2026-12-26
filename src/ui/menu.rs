//! The menu of the right mouse button on a process.

use gpui::{prelude::*, *};

use super::{
    dialogs::Toast,
    root::Root,
    target::Target,
    widgets::{icon, shortcut},
};
use crate::{
    i18n::{self, t},
    sys::actions,
    theme,
};

pub struct Menu {
    position: Point<Pixels>,
    items: Vec<Item>,
    selected: Option<usize>,
}

#[derive(Clone)]
struct Item {
    glyph: &'static str,
    label: &'static str,
    keys: &'static str,
    action: Action,
    /// Starts a new group with a line above.
    line: bool,
    danger: bool,
}

#[derive(Clone, Copy)]
enum Action {
    Switch(isize),
    Efficiency,
    Priorities,
    Priority(usize),
    Reveal,
    Details,
    CopyPath,
    CopyCommand,
    SearchOnline,
    End,
    EndTree,
}

fn item(glyph: &'static str, label: &'static str, keys: &'static str, action: Action) -> Item {
    Item { glyph, label, keys, action, line: false, danger: false }
}

impl Root {
    pub fn open_process_menu(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.target() else { return };
        self.menu = Some(Menu { position, items: self.menu_items(&target), selected: None });
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// From the keyboard: near the middle of the list.
    pub fn open_menu_for_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let size = window.viewport_size();
        self.open_process_menu(point(size.width * 0.45, size.height * 0.3), window, cx);
        self.step_menu(1);
    }

    fn menu_items(&self, target: &Target) -> Vec<Item> {
        let mut items = Vec::new();
        if let Some(window) = target.window {
            items.push(item("app-window", "Switch to window", "Enter", Action::Switch(window)));
        }
        items.push(item("leaf", if target.efficiency { "Leave efficiency mode" } else { "Efficiency mode" }, "E", Action::Efficiency));
        items.push(item("activity", "Set priority", "", Action::Priorities));
        items.push(Item { line: true, ..item("folder-open", "Open file location", "O", Action::Reveal) });
        items.push(item("copy", "Copy path", "", Action::CopyPath));
        items.push(item("square-terminal", "Copy command line", "", Action::CopyCommand));
        items.push(item("globe", "Search online", "", Action::SearchOnline));
        items.push(item("info", "Details", "", Action::Details));
        items.push(Item { line: true, danger: true, ..item("circle-x", "End task", "Del", Action::End) });
        items.push(Item { danger: true, ..item("list-tree", "End process tree", "Shift Del", Action::EndTree) });
        items
    }

    pub fn step_menu(&mut self, step: isize) {
        let Some(menu) = &mut self.menu else { return };
        let count = menu.items.len() as isize;
        let next = menu.selected.map_or(if step > 0 { 0 } else { count - 1 }, |i| (i as isize + step.signum()).rem_euclid(count));
        menu.selected = Some(next as usize);
    }

    pub fn run_menu_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let action = self.menu.as_ref().and_then(|m| Some(m.items[m.selected?].action));
        if let Some(action) = action {
            self.run_menu_action(action, window, cx);
        }
    }

    fn run_menu_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.target() else {
            self.menu = None;
            return cx.notify();
        };
        let pid = target.selection.pid;
        if let Action::Priorities = action {
            if let Some(menu) = &mut self.menu {
                let current = actions::priority(pid);
                let entry = |(i, (label, _)): (usize, &(&'static str, _))| item(if current == Some(i) { "check" } else { "" }, label, "", Action::Priority(i));
                menu.items = actions::PRIORITIES.iter().enumerate().map(entry).rev().collect();
                menu.selected = None;
            }
            return cx.notify();
        }
        self.menu = None;
        let copy = |text: Option<String>, this: &mut Self, cx: &mut Context<Self>| match text {
            Some(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                this.show_toast(Toast::info(t("Copied")), cx);
            }
            None => this.show_toast(Toast::info(t("Windows does not tell this about the process")), cx),
        };
        match action {
            Action::Switch(window) => actions::switch_to_window(window),
            Action::Efficiency => self.toggle_efficiency(cx),
            Action::Reveal => self.reveal_selected(cx),
            Action::Details => self.show_details(pid, window, cx),
            Action::CopyPath => copy(target.exe.map(|e| e.path.clone()).filter(|p| !p.is_empty()), self, cx),
            Action::CopyCommand => copy(actions::command_line(pid), self, cx),
            Action::SearchOnline => {
                let file = target.exe.as_ref().map(|e| e.file_name().to_owned()).unwrap_or(target.name.to_string());
                cx.open_url(&format!("https://www.bing.com/search?q={}", file.replace(' ', "+").replace(['&', '#', '%'], "")));
            }
            Action::Priority(index) => {
                let pids: Vec<u32> = self.members(target.selection).map(|p| p.pid).collect();
                let results: Vec<_> = pids.iter().map(|pid| actions::set_priority(*pid, index)).collect();
                if results.iter().all(|r| r.is_err())
                    && let Some(Err(error)) = results.into_iter().next()
                {
                    let name = i18n::shown_name(&target.name, self.settings.translate_names);
                    self.fail(&i18n::fill("Cannot change {}", &[&name]), &error, cx);
                }
            }
            Action::End => self.end_selected(false, cx),
            Action::EndTree => self.end_selected(true, cx),
            Action::Priorities => {}
        }
        cx.notify();
    }

    pub fn render_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let menu = self.menu.as_ref()?;
        let rows = menu.items.iter().enumerate().map(|(index, item)| {
            let action = item.action;
            let on = menu.selected == Some(index);
            let ink = if item.danger { 0xff8a8d } else { 0xd6d6d6 };
            div()
                .when(item.line, |d| d.mt(px(5.)).pt(px(5.)).border_t_1().border_color(rgb(0x2c2c2c)))
                .child(
                    div()
                        .id(index)
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .h(px(30.))
                        .px(px(9.))
                        .rounded(px(6.))
                        .text_color(rgb(ink))
                        .when(on, |d| d.bg(rgb(theme::PRESSED)))
                        .hover(|s| s.bg(rgb(theme::PRESSED)))
                        .on_click(cx.listener(move |this, _, window, cx| this.run_menu_action(action, window, cx)))
                        .child(if item.glyph.is_empty() { div().w(px(14.)).into_any_element() } else { icon(item.glyph, 14., if item.danger { 0xff6166 } else { 0x9a9a9a }).into_any_element() })
                        .child(t(item.label))
                        .child(div().ml_auto().pl(px(24.)).when(!item.keys.is_empty(), |d| d.child(shortcut(item.keys)))),
                )
        });
        let content = div()
            .id("menu")
            .occlude()
            .min_w(px(220.))
            .p(px(5.))
            .rounded(px(10.))
            .bg(rgb(0x181818))
            .border_1()
            .border_color(rgb(0x333333))
            .shadow(vec![BoxShadow::new(px(0.), px(14.), theme::alpha(0, 0.8)).blur_radius(px(36.))])
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu = None;
                cx.notify();
            }))
            .children(rows);
        Some(deferred(anchored().position(menu.position).snap_to_window_with_margin(px(8.)).child(content)))
    }
}
