//! The process that the user has selected, on whichever page, and what can be done to it.

use std::{collections::HashSet, sync::Arc};

use gpui::{prelude::*, *};

use super::{
    Tab,
    dialogs::{Confirm, Toast},
    processes::{Row, Selection},
    root::Root,
    widgets::{icon, kbd, program_icon},
};
use crate::{
    i18n::{self, t},
    sys::{
        actions,
        exe::{self, Exe},
        process::Process,
    },
    theme,
};

#[derive(Clone)]
pub struct Target {
    pub selection: Selection,
    pub name: SharedString,
    pub exe: Option<Arc<Exe>>,
    /// First window that the user could switch to.
    pub window: Option<isize>,
    pub efficiency: bool,
}

/// Number and start time of a process. Windows uses the number again, but never both.
pub type ProcessId = (u32, i64);

fn id(process: &Process) -> ProcessId {
    (process.pid, process.created)
}

impl Root {
    fn selection(&self) -> Option<Selection> {
        match self.tab {
            Tab::Processes => self.processes.selected,
            Tab::Users => self.users.selected,
            Tab::Details => self.details.selected.map(|pid| Selection { pid, whole: false }),
            _ => None,
        }
    }

    pub fn set_selection(&mut self, selection: Selection) {
        match self.tab {
            Tab::Processes => self.processes.selected = Some(selection),
            Tab::Users => self.users.selected = Some(selection),
            Tab::Details => self.details.selected = Some(selection.pid),
            _ => {}
        }
    }

    pub fn members(&self, selection: Selection) -> impl Iterator<Item = &Process> {
        self.snapshot.processes.iter().filter(move |p| if selection.whole { p.root == selection.pid } else { p.pid == selection.pid })
    }

    pub fn target(&self) -> Option<Target> {
        let selection = self.selection()?;
        let process = self.snapshot.processes.iter().find(|p| p.pid == selection.pid)?;
        Some(Target {
            selection,
            name: process.name.clone().into(),
            exe: process.exe.clone(),
            window: self.members(selection).find_map(|p| p.windows.first()).map(|w| w.handle),
            efficiency: process.efficiency,
        })
    }

    /// Everything the process started, and what those started in turn.
    fn descendants(&self, selection: Selection) -> Vec<ProcessId> {
        let mut found: Vec<ProcessId> = self.members(selection).map(id).collect();
        let mut seen: HashSet<ProcessId> = found.iter().copied().collect();
        let mut next = 0;
        while next < found.len() {
            let (pid, created) = found[next];
            next += 1;
            for child in self.snapshot.processes.iter().filter(|p| p.parent == pid && p.created >= created) {
                if seen.insert(id(child)) {
                    found.push(id(child));
                }
            }
        }
        found
    }

    pub fn end_selected(&mut self, tree: bool, cx: &mut Context<Self>) {
        let Some(target) = self.target() else { return };
        let pids = if tree { self.descendants(target.selection) } else { self.members(target.selection).map(id).collect() };
        let name = i18n::shown_name(&target.name, self.settings.translate_names);
        const SYSTEM: u32 = 4;
        if pids.iter().any(|(pid, _)| *pid == SYSTEM || actions::is_critical(*pid)) {
            self.confirm = Some(Confirm::end_critical(name, pids));
        } else if tree && pids.len() > self.members(target.selection).count() {
            self.confirm = Some(Confirm::end_tree(name, pids));
        } else {
            self.end_processes(&name, &pids, cx);
        }
        cx.notify();
    }

    pub fn end_processes(&mut self, name: &str, pids: &[ProcessId], cx: &mut Context<Self>) {
        // Many helpers leave together with their parent, so only a process that is still there counts as a failure.
        let failed = pids.iter().filter_map(|(pid, created)| actions::end_process(*pid, *created).err()).find(|e| !actions::is_gone(e));
        match failed {
            Some(error) => self.fail(&i18n::fill("Cannot end {}", &[name]), &error, cx),
            None => self.toast = None,
        }
        self.pace.refresh();
        cx.notify();
    }

    pub fn toggle_efficiency(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.target() else { return };
        let on = !target.efficiency;
        // Some helpers save power by themselves. They are left as they are.
        let members: Vec<ProcessId> = self.members(target.selection).filter(|p| p.efficiency != on).map(id).collect();
        let mut results = Vec::with_capacity(members.len());
        for process in members {
            let before = if on { actions::priority(process.0) } else { self.priority_before.remove(&process) }.unwrap_or(actions::NORMAL);
            let result = actions::set_efficiency_mode(process.0, on, before);
            if on && result.is_ok() {
                self.priority_before.insert(process, before);
            }
            results.push(result);
        }
        let name = i18n::shown_name(&target.name, self.settings.translate_names);
        match results.iter().all(|r| r.is_err()).then(|| results.into_iter().find_map(|r| r.err())).flatten() {
            Some(error) => self.fail(&i18n::fill("Cannot change {}", &[&name]), &error, cx),
            None => {
                let text = if on { "Efficiency mode is on for {}" } else { "Efficiency mode is off for {}" };
                self.show_toast(Toast::info(i18n::fill(text, &[&name])), cx);
            }
        }
        // Windows needs a moment until it reports the change.
        let pace = self.pace.clone();
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(60)).await;
            pace.refresh();
        })
        .detach();
    }

    pub fn reveal_selected(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.target() else { return };
        match target.exe.as_ref().filter(|e| !e.path.is_empty()) {
            Some(exe) => exe::reveal(&exe.path),
            None => self.show_toast(Toast::info(t("Windows does not tell where this file is")), cx),
        }
    }

    pub fn toggle_expanded(&mut self, pid: u32, cx: &mut Context<Self>) {
        let expanded = if self.tab == Tab::Users { &mut self.users.expanded } else { &mut self.processes.expanded };
        if !expanded.remove(&pid) {
            expanded.insert(pid);
        }
        self.refresh_tab(cx);
        cx.notify();
    }

    pub fn set_expanded(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(selection) = self.selection() else { return };
        let root = self.snapshot.processes.iter().find(|p| p.pid == selection.pid).map(|p| p.root);
        let (Some(root), true) = (root, matches!(self.tab, Tab::Processes | Tab::Users)) else { return };
        let expanded = if self.tab == Tab::Users { &mut self.users.expanded } else { &mut self.processes.expanded };
        if on {
            expanded.insert(selection.pid);
        } else {
            // From a member, the left key goes back to its app.
            expanded.remove(&root);
            self.set_selection(Selection { pid: root, whole: true });
        }
        self.refresh_tab(cx);
        cx.notify();
    }

    /// Enter or a double click: opens an app's list of processes, or brings up its window.
    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            return self.run_palette_choice(window, cx);
        }
        if self.run.is_some() {
            return self.submit_run_dialog(window, cx);
        }
        if self.confirm.take().is_some() {
            return cx.notify();
        }
        if self.menu.is_some() {
            return self.run_menu_choice(window, cx);
        }
        let Some(target) = self.target() else { return };
        if target.selection.whole && self.members(target.selection).count() > 1 && self.tab != Tab::Details {
            self.toggle_expanded(target.selection.pid, cx);
        } else if let Some(window) = target.window {
            actions::switch_to_window(window);
        }
    }

    pub fn show_details(&mut self, pid: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.details.selected = Some(pid);
        self.details.reveal = true;
        self.show_tab(Tab::Details, window, cx);
    }

    /// Arrow keys go to whatever is on top.
    pub fn step(&mut self, step: isize, _: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.step_palette(step);
        } else if self.menu.is_some() {
            self.step_menu(step);
        } else if self.run.is_none() && self.confirm.is_none() {
            match self.tab {
                Tab::Processes => self.step_processes(step),
                Tab::Performance => self.step_performance(step),
                Tab::Users => self.step_users(step),
                Tab::Details => self.step_details(step),
                Tab::Services => self.step_services(step),
                _ => {}
            }
        }
        cx.notify();
    }

    /// Actions for the selected process, floating above the end of the list.
    pub fn action_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let target = self.target()?;
        let pid = target.selection.pid;
        let name = i18n::shown_name(&target.name, self.settings.translate_names);
        let efficiency = if target.efficiency { "Leave efficiency mode" } else { "Efficiency mode" };
        let bar = floating_bar()
            .child(program_icon(target.exe.as_ref(), &target.name, 22.))
            .child(div().ml(px(9.)).mr(px(12.)).max_w(px(220.)).truncate().font_weight(FontWeight::MEDIUM).child(name))
            .child(danger_button("end-task", t("End task"), Some("Del")).on_click(cx.listener(|this, _, _, cx| this.end_selected(false, cx))))
            .child(bar_button("efficiency", "leaf", t(efficiency)).on_click(cx.listener(|this, _, _, cx| this.toggle_efficiency(cx))))
            .child(bar_button("reveal", "folder-open", t("Open file location")).on_click(cx.listener(|this, _, _, cx| this.reveal_selected(cx))))
            .when(self.tab != Tab::Details, |d| {
                d.child(bar_button("details", "info", t("Details")).on_click(cx.listener(move |this, _, window, cx| this.show_details(pid, window, cx))))
            });
        Some(with_fade(bar))
    }
}

/// Puts a floating bar at the bottom of the page, with the list fading out behind it.
pub fn with_fade(bar: Div) -> Div {
    let fade = linear_gradient(180., linear_color_stop(theme::alpha(theme::BG, 0.), 0.), linear_color_stop(theme::alpha(theme::BG, 1.), 0.7));
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(120.))
        .child(div().absolute().inset_0().right(px(12.)).bg(fade))
        .child(div().absolute().left_0().right_0().bottom(px(18.)).flex().justify_center().child(bar))
}

pub fn floating_bar() -> Div {
    div()
        .occlude()
        .flex()
        .items_center()
        .gap(px(4.))
        .h(px(46.))
        .pl(px(13.))
        .pr(px(7.))
        .rounded(px(12.))
        .bg(rgb(0x1a1a1a))
        .border_1()
        .border_color(rgb(0x333333))
        .whitespace_nowrap()
        .shadow(vec![BoxShadow::new(px(0.), px(16.), theme::alpha(0, 0.75)).blur_radius(px(40.))])
}

pub fn bar_button(id: &'static str, glyph: &str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(32.))
        .px(px(10.))
        .rounded(px(7.))
        .text_color(rgb(0xc9c9c9))
        .hover(|s| s.bg(rgb(0x2a2a2a)).text_color(rgb(0xffffff)))
        .child(icon(glyph, 14., 0xc9c9c9))
        .child(label)
}

pub fn danger_button(id: &'static str, label: impl Into<SharedString>, key: Option<&'static str>) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(32.))
        .px(px(10.))
        .rounded(px(7.))
        .bg(rgb(theme::RED))
        .text_color(rgb(0xffffff))
        .font_weight(FontWeight::MEDIUM)
        .hover(|s| s.bg(rgb(0xf2555a)))
        .active(|s| s.bg(rgb(0xcf3f44)))
        .child(label.into())
        .children(key.map(|k| kbd(k).border_color(theme::alpha(0xffffff, 0.4)).text_color(rgb(0xffffff))))
}

/// Used by lists that hold processes.
pub fn process_of(row: &Row) -> Option<Selection> {
    if let Row::Process(row) = row { Some(row.selection()) } else { None }
}
