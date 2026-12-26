//! Ctrl+K: search processes, tabs and commands, and do things without the mouse.

use gpui::{prelude::*, *};

use super::{
    Tab,
    dialogs::overlay,
    input::{Changed, TextInput},
    processes::Selection,
    root::Root,
    widgets::{icon, kbd, program_icon, shortcut},
};
use crate::{
    i18n::{self, Language, t},
    sys::{actions, exe::Exe},
    theme,
};

pub struct Palette {
    input: Entity<TextInput>,
    selected: usize,
    scroll: ScrollHandle,
    _changed: Subscription,
}

#[derive(Clone)]
struct Entry {
    /// Printed above the first entry of a group.
    heading: Option<SharedString>,
    picture: Picture,
    label: SharedString,
    note: SharedString,
    keys: &'static str,
    command: Command,
}

#[derive(Clone)]
enum Picture {
    Icon(&'static str),
    Danger(&'static str),
    Program(Option<std::sync::Arc<Exe>>, SharedString),
}

#[derive(Clone, Copy)]
enum Command {
    Switch(isize),
    Efficiency,
    Reveal,
    End,
    EndTree,
    Details(u32),
    Process(Selection),
    Tab(Tab),
    PreviousTab,
    NextTab,
    Language,
    Translate,
    RunTask,
    AlwaysOnTop,
    Admin,
}

const TAB_KEYS: [&str; 7] = ["Ctrl 1", "Ctrl 2", "Ctrl 3", "Ctrl 4", "Ctrl 5", "Ctrl 6", "Ctrl 9"];

impl Root {
    pub fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.close_overlays();
            self.focus.focus(window, cx);
            return cx.notify();
        }
        self.close_overlays();
        let input = cx.new(|cx| TextInput::new(t("Search processes, tabs and commands"), cx));
        input.read(cx).focus.clone().focus(window, cx);
        let changed = cx.subscribe(&input, |this, _, _: &Changed, cx| {
            if let Some(palette) = &mut this.palette {
                palette.selected = 0;
                palette.scroll.set_offset(point(px(0.), px(0.)));
            }
            cx.notify();
        });
        self.palette = Some(Palette { input, selected: 0, scroll: ScrollHandle::new(), _changed: changed });
        cx.notify();
    }

    fn palette_entries(&self, query: &str) -> Vec<Entry> {
        let entry = |picture, label: &'static str, keys, command| Entry { heading: None, picture, label: t(label).into(), note: "".into(), keys, command };
        let glyph = |name, label, keys, command| entry(Picture::Icon(name), label, keys, command);
        let mut entries = Vec::new();

        // Harmless actions come first, so Enter by accident never ends a program.
        let target = self.target();
        if let Some(target) = &target {
            if let Some(window) = target.window {
                entries.push(glyph("app-window", "Switch to window", "Enter", Command::Switch(window)));
            }
            let efficiency = if target.efficiency { "Leave efficiency mode" } else { "Turn on efficiency mode" };
            entries.push(glyph("leaf", efficiency, "E", Command::Efficiency));
            entries.push(glyph("folder-open", "Open file location", "O", Command::Reveal));
            if self.tab != Tab::Details {
                entries.push(glyph("info", "Details", "", Command::Details(target.selection.pid)));
            }
            entries.push(entry(Picture::Danger("circle-x"), "End task", "Del", Command::End));
            entries.push(entry(Picture::Danger("list-tree"), "End process tree", "Shift Del", Command::EndTree));
            entries[0].heading = Some(i18n::shown_name(&target.name, self.settings.translate_names).into());
        }

        let first_tab = entries.len();
        for (tab, keys) in Tab::MAIN.into_iter().zip(TAB_KEYS) {
            let mut one = glyph(tab.icon(), tab.name(), keys, Command::Tab(tab));
            if tab == Tab::Services {
                one.note = t("the last tab").into();
            }
            entries.push(one);
        }
        entries.push(glyph("arrow-left", "Previous tab", "Ctrl PgUp", Command::PreviousTab));
        entries.push(glyph("arrow-right", "Next tab", "Ctrl PgDn", Command::NextTab));
        entries.push(glyph("settings", "Settings", "Ctrl ,", Command::Tab(Tab::Settings)));
        entries[first_tab].heading = Some(t("Go to").into());

        let first_command = entries.len();
        entries.push(glyph("plus", "Run new task", "Ctrl N", Command::RunTask));
        let other = if self.settings.language == Language::Chinese { "Switch to English" } else { "Switch to 中文" };
        entries.push(glyph("languages", other, "Ctrl L", Command::Language));
        entries.push(glyph("languages", if self.settings.translate_names { "Stop translating names" } else { "Translate names" }, "T", Command::Translate));
        entries.push(glyph("pin", if self.settings.always_on_top { "Stop keeping on top" } else { "Always on top" }, "", Command::AlwaysOnTop));
        if !actions::is_elevated() {
            entries.push(glyph("shield", "Restart as administrator", "", Command::Admin));
        }
        entries[first_command].heading = Some(t("Commands").into());
        if query.is_empty() {
            return entries;
        }

        let query = query.to_lowercase();
        let found = |text: &str| text.to_lowercase().contains(&query);
        entries.retain_mut(|e| {
            e.heading = None;
            found(&e.label) || english_of(e.command).is_some_and(found)
        });
        if let Some(first) = entries.first_mut() {
            first.heading = Some(t("Commands").into());
        }
        let mut programs: Vec<Entry> = Vec::new();
        for row in self.open_apps() {
            let chinese = i18n::program_name(&row.name).unwrap_or_default();
            let file = row.exe.as_ref().map(|e| e.file_name().to_owned()).unwrap_or_default();
            let titles = || self.members(row.selection()).flat_map(|p| &p.windows).any(|w| found(&w.title));
            if found(&row.name) || found(&chinese) || found(&file) || titles() {
                let note = if row.count > 1 { format!("{file}  {}", row.count) } else { file };
                let label = i18n::shown_name(&row.name, self.settings.translate_names).into();
                programs.push(Entry { heading: None, picture: Picture::Program(row.exe.clone(), row.name.clone()), label, note: note.into(), keys: "", command: Command::Process(row.selection()) });
            }
        }
        // Names that begin with the query first.
        programs.sort_by_key(|p| !p.label.to_lowercase().starts_with(&query));
        // A process number means exactly that process, not the app it belongs to.
        if let Some(p) = self.snapshot.processes.iter().find(|p| p.pid.to_string() == query) {
            let label = i18n::shown_name(&p.name.clone().into(), self.settings.translate_names).into();
            let whole = p.root == p.pid && self.snapshot.processes.iter().filter(|m| m.root == p.pid).count() == 1;
            let command = Command::Process(Selection { pid: p.pid, whole });
            programs.insert(0, Entry { heading: None, picture: Picture::Program(p.exe.clone(), p.name.clone().into()), label, note: format!("{}  PID {}", p.image, p.pid).into(), keys: "", command });
        }
        programs.truncate(30);
        if let Some(first) = programs.first_mut() {
            first.heading = Some(t("Processes").into());
        }
        programs.extend(entries);
        programs
    }

    fn palette_query(&self, cx: &App) -> String {
        self.palette.as_ref().map(|p| p.input.read(cx).text.trim().to_owned()).unwrap_or_default()
    }

    pub fn step_palette(&mut self, step: isize) {
        // The list is counted when it is drawn. Here the end is only guarded against running below zero.
        if let Some(palette) = &mut self.palette {
            palette.selected = palette.selected.saturating_add_signed(step.signum());
        }
    }

    pub fn run_palette_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.palette_entries(&self.palette_query(cx));
        let index = self.palette.as_ref().map_or(0, |p| p.selected).min(entries.len().saturating_sub(1));
        if let Some(entry) = entries.get(index) {
            self.run_command(entry.command, window, cx);
        }
    }

    fn run_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        self.close_overlays();
        self.focus.focus(window, cx);
        match command {
            Command::Switch(handle) => actions::switch_to_window(handle),
            Command::Efficiency => self.toggle_efficiency(cx),
            Command::Reveal => self.reveal_selected(cx),
            Command::End => self.end_selected(false, cx),
            Command::EndTree => self.end_selected(true, cx),
            Command::Details(pid) => self.show_details(pid, window, cx),
            Command::Process(selection) => {
                self.show_tab(Tab::Processes, window, cx);
                self.select_process(selection);
            }
            Command::Tab(tab) => self.show_tab(tab, window, cx),
            Command::PreviousTab => window.dispatch_action(Box::new(super::root::PreviousTab), cx),
            Command::NextTab => window.dispatch_action(Box::new(super::root::NextTab), cx),
            Command::Language => self.set_language(self.settings.language.other(), cx),
            Command::Translate => self.set_translate(!self.settings.translate_names, cx),
            Command::RunTask => self.open_run_dialog(window, cx),
            Command::AlwaysOnTop => self.set_always_on_top(!self.settings.always_on_top, cx),
            Command::Admin => self.restart_as_admin(window, cx),
        }
        cx.notify();
    }

    pub fn render_palette(&mut self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let entries = self.palette_entries(&self.palette_query(cx));
        let palette = self.palette.as_mut()?;
        let moved = palette.selected;
        palette.selected = moved.min(entries.len().saturating_sub(1));
        let selected = palette.selected;
        palette.scroll.scroll_to_item(selected);
        let rows = entries.iter().enumerate().map(|(index, entry)| {
            let on = index == selected;
            let command = entry.command;
            let ink = if on { 0xffffff } else { 0xd6d6d6 };
            let picture = match &entry.picture {
                Picture::Icon(name) => icon(name, 16., if on { 0xffffff } else { 0x9a9a9a }).into_any_element(),
                Picture::Danger(name) => icon(name, 16., 0xff6166).into_any_element(),
                Picture::Program(exe, name) => program_icon(exe.as_ref(), name, 18.),
            };
            let line = div()
                .id(index)
                .flex()
                .items_center()
                .gap(px(12.))
                .h(px(38.))
                .mx(px(8.))
                .px(px(10.))
                .rounded(px(8.))
                .text_size(px(13.5))
                .text_color(rgb(ink))
                .when(on, |d| d.bg(rgb(0x262626)))
                .when(!on, |d| d.hover(|s| s.bg(rgb(0x1c1c1c))))
                .on_click(cx.listener(move |this, _, window, cx| this.run_command(command, window, cx)))
                .child(picture)
                .child(div().truncate().child(entry.label.clone()))
                .child(div().truncate().text_size(px(12.5)).text_color(rgb(theme::TEXT_3)).child(entry.note.clone()))
                .child(div().ml_auto().flex_none().when(!entry.keys.is_empty(), |d| d.child(shortcut(entry.keys))));
            let heading = entry.heading.clone().map(|h| div().px(px(18.)).pt(px(12.)).pb(px(5.)).text_size(px(12.)).text_color(rgb(0x8a8a8a)).child(h));
            div().children(heading).child(line)
        });
        let empty = entries.is_empty().then(|| div().px(px(18.)).py(px(26.)).text_color(rgb(theme::TEXT_2)).child(t("Nothing found")));
        let list = div().id("entries").max_h(px(440.)).overflow_y_scroll().track_scroll(&palette.scroll).pb(px(8.)).children(rows).children(empty);
        let key = |keys: &[&'static str], label: &'static str| div().flex().items_center().gap(px(4.)).children(keys.iter().map(|k| kbd(*k).bg(rgb(theme::HOVER)))).child(div().ml(px(3.)).child(t(label)));
        let footer = div()
            .flex()
            .gap(px(20.))
            .border_t_1()
            .border_color(rgb(0x262626))
            .px(px(18.))
            .py(px(10.))
            .text_size(px(12.5))
            .text_color(rgb(0x8a8a8a))
            .children([key(&["↑", "↓"], "Move"), key(&["Enter"], "Run"), key(&["Esc"], "Close")]);
        let content = div()
            .w(px(600.))
            .rounded(px(14.))
            .bg(rgb(theme::RAISED))
            .border_1()
            .border_color(rgb(0x333333))
            .overflow_hidden()
            .shadow(vec![BoxShadow::new(px(0.), px(30.), theme::alpha(0, 1.0)).blur_radius(px(90.))])
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .h(px(56.))
                    .px(px(18.))
                    .border_b_1()
                    .border_color(rgb(0x262626))
                    .text_size(px(16.))
                    .child(icon("search", 16., 0x7d7d7d))
                    .child(palette.input.clone()),
            )
            .child(list)
            .child(footer);
        Some(overlay(cx, div().absolute().top(px(48.)).left_0().right_0().flex().justify_center().child(content)))
    }
}

/// English words find commands in the Chinese interface as well.
fn english_of(command: Command) -> Option<&'static str> {
    Some(match command {
        Command::Tab(tab) => tab.name(),
        Command::End => "End task kill",
        Command::EndTree => "End process tree kill",
        Command::Efficiency => "Efficiency mode",
        Command::Reveal => "Open file location",
        Command::Switch(_) => "Switch to window",
        Command::RunTask => "Run new task",
        Command::Language => "language 中文 english",
        Command::Translate => "Translate names",
        Command::AlwaysOnTop => "Always on top",
        Command::Admin => "Restart as administrator",
        _ => return None,
    })
}
