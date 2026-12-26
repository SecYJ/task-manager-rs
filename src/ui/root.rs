//! The window frame: sidebar, header, shortcuts, and what the pages share.

use std::sync::Arc;

use futures::{StreamExt, channel::mpsc::UnboundedReceiver};
use gpui::{prelude::*, *};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Win32::{Foundation::HWND, UI::WindowsAndMessaging::*},
    core::HSTRING,
};

use super::{
    Tab,
    details::DetailsPage,
    dialogs::{Confirm, RunDialog, Toast},
    history::HistoryPage,
    input,
    menu::Menu,
    palette::Palette,
    performance::PerformancePage,
    processes::ProcessesPage,
    series::Series,
    services::ServicesPage,
    startup::StartupPage,
    users::UsersPage,
    widgets::*,
};
use crate::{
    i18n::{self, Language, t},
    settings::Settings,
    sys::{self, Pace, Snapshot, Update, actions, machine::Hardware},
    theme,
};

actions!(
    task_manager,
    [
        PreviousTab, NextTab, OpenPalette, SwitchLanguage, ToggleTranslate, RunTask, Refresh, Dismiss, MoveUp, MoveDown, PageUp, PageDown, First, Last,
        Expand, Collapse, Activate, EndTask, EndTree, ToggleEfficiency, Reveal, OpenMenu
    ]
);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = task_manager, no_json)]
pub struct GoToTab(pub usize);

pub fn bind_keys(cx: &mut App) {
    // Ctrl+8 opens the settings, which sit apart from the seven tabs. Ctrl+9 is the last tab, as in browsers.
    let tabs = [("ctrl-1", 0), ("ctrl-2", 1), ("ctrl-3", 2), ("ctrl-4", 3), ("ctrl-5", 4), ("ctrl-6", 5), ("ctrl-7", 6), ("ctrl-8", 7), ("ctrl-9", 6)];
    cx.bind_keys(tabs.map(|(key, tab)| KeyBinding::new(key, GoToTab(tab), None)));
    cx.bind_keys([
        KeyBinding::new("ctrl-,", GoToTab(7), None),
        KeyBinding::new("ctrl-pageup", PreviousTab, None),
        KeyBinding::new("ctrl-pagedown", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-k", OpenPalette, None),
        KeyBinding::new("ctrl-f", OpenPalette, None),
        KeyBinding::new("ctrl-l", SwitchLanguage, None),
        KeyBinding::new("ctrl-n", RunTask, None),
        KeyBinding::new("f5", Refresh, None),
        KeyBinding::new("escape", Dismiss, None),
        KeyBinding::new("up", MoveUp, None),
        KeyBinding::new("down", MoveDown, None),
        KeyBinding::new("enter", Activate, None),
    ]);
    // Plain letters must not fire while the user types, so these work only on the page itself.
    let page = Some("Page");
    cx.bind_keys([
        KeyBinding::new("/", OpenPalette, page),
        KeyBinding::new("t", ToggleTranslate, page),
        KeyBinding::new("e", ToggleEfficiency, page),
        KeyBinding::new("o", Reveal, page),
        KeyBinding::new("delete", EndTask, page),
        KeyBinding::new("shift-delete", EndTree, page),
        KeyBinding::new("left", Collapse, page),
        KeyBinding::new("right", Expand, page),
        KeyBinding::new("pageup", PageUp, page),
        KeyBinding::new("pagedown", PageDown, page),
        KeyBinding::new("home", First, page),
        KeyBinding::new("end", Last, page),
        KeyBinding::new("shift-f10", OpenMenu, page),
        KeyBinding::new("menu", OpenMenu, page),
    ]);
    input::bind_keys(cx);
}

pub struct Root {
    /// Focus of the page. Dialogs take it away and give it back.
    pub focus: FocusHandle,
    pub tab: Tab,
    pub settings: Settings,
    pub pace: Pace,
    pub snapshot: Arc<Snapshot>,
    pub hardware: Arc<Hardware>,
    pub series: Series,
    pub usage: sys::history::History,
    pub processes: ProcessesPage,
    pub performance: PerformancePage,
    pub history: HistoryPage,
    pub startup: StartupPage,
    pub users: UsersPage,
    pub details: DetailsPage,
    pub services: ServicesPage,
    pub palette: Option<Palette>,
    pub menu: Option<Menu>,
    pub run: Option<RunDialog>,
    pub confirm: Option<Confirm>,
    pub toast: Option<Toast>,
    pub replaces_task_manager: bool,
    /// What to go back to when efficiency mode is turned off.
    pub priority_before: std::collections::HashMap<super::target::ProcessId, usize>,
    window: HWND,
    samples: u32,
    /// The sidebar shows icons only, because the window is narrow.
    compact: bool,
    /// Width of the page beside the sidebar.
    pub page_width: f32,
}

impl Root {
    pub fn new(settings: Settings, pace: Pace, updates: UnboundedReceiver<Update>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let handle = match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(handle)) => HWND(handle.hwnd.get() as *mut _),
            _ => HWND::default(),
        };
        let mut root = Self {
            focus,
            tab: settings.start_tab.unwrap_or(settings.last_tab),
            pace,
            snapshot: Arc::new(Snapshot { processes: Vec::new(), machine: Default::default(), elapsed: 0.0 }),
            hardware: Default::default(),
            series: Series::new(),
            usage: Default::default(),
            processes: Default::default(),
            performance: Default::default(),
            history: Default::default(),
            startup: Default::default(),
            users: Default::default(),
            details: Default::default(),
            services: Default::default(),
            palette: None,
            menu: None,
            run: None,
            confirm: None,
            toast: None,
            replaces_task_manager: actions::replaces_task_manager(),
            priority_before: Default::default(),
            window: handle,
            samples: 0,
            compact: false,
            page_width: 0.0,
            settings,
        };
        root.apply_always_on_top();
        root.listen(updates, window, cx);
        root.show_tab(root.tab, window, cx);
        window.on_window_should_close(cx, {
            let this = cx.weak_entity();
            move |window, cx| {
                this.update(cx, |this, _| this.before_close(window)).ok();
                true
            }
        });
        root
    }

    fn listen(&mut self, mut updates: UnboundedReceiver<Update>, window: &mut Window, cx: &mut Context<Self>) {
        // The first list is usually ready by now. Taking it here puts it into the very first frame.
        while let Ok(update) = updates.try_recv() {
            self.receive(update, cx);
        }
        cx.spawn_in(window, async move |this, cx| {
            while let Some(update) = updates.next().await {
                if this.update(cx, |this, cx| this.receive(update, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn receive(&mut self, update: Update, cx: &mut Context<Self>) {
        match update {
            Update::Snapshot(snapshot) => {
                // Loads are differences between two samples, so the first one has none. The graphics counters need one more.
                if self.samples > 1 {
                    self.series.add(&snapshot);
                }
                if self.samples == 1 {
                    // Not needed for the first picture, so it does not slow it down.
                    self.usage = sys::history::History::load();
                }
                if self.samples >= 1 {
                    self.usage.add(&snapshot.processes, snapshot.elapsed);
                }
                self.snapshot = snapshot;
                self.samples += 1;
                if self.samples.is_multiple_of(60) {
                    self.usage.save();
                }
                self.refresh_tab(cx);
            }
            Update::Hardware(hardware) => self.hardware = hardware,
            Update::Icons => {}
        }
        // Nobody sees a minimised window, so it is not drawn.
        if !unsafe { IsIconic(self.window) }.as_bool() {
            cx.notify();
        }
    }

    /// Rebuilds the rows of the page on screen. Hidden pages wait until they are shown.
    pub fn refresh_tab(&mut self, cx: &mut Context<Self>) {
        match self.tab {
            Tab::Processes => self.build_processes(),
            Tab::History => self.build_history(),
            Tab::Users => self.build_users(),
            Tab::Details => self.build_details(),
            Tab::Services => self.load_services(cx),
            Tab::Performance | Tab::Startup | Tab::Settings => {}
        }
    }

    pub fn show_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        if tab != Tab::Settings {
            self.settings.last_tab = tab;
        }
        self.menu = None;
        if tab == Tab::Startup {
            self.load_startup(cx);
        }
        self.refresh_tab(cx);
        if tab == Tab::History {
            self.load_history_icons(cx);
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn step_tab(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let count = Tab::MAIN.len() as isize;
        let current = Tab::MAIN.iter().position(|t| *t == self.tab).map_or(if step > 0 { -1 } else { count }, |i| i as isize);
        self.close_overlays();
        self.show_tab(Tab::MAIN[(current + step).rem_euclid(count) as usize], window, cx);
    }

    pub fn close_overlays(&mut self) {
        self.palette = None;
        self.menu = None;
        self.run = None;
        self.confirm = None;
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() || self.menu.is_some() || self.run.is_some() || self.confirm.is_some() {
            self.close_overlays();
        } else if self.toast.take().is_none() {
            self.clear_selection();
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn clear_selection(&mut self) {
        match self.tab {
            Tab::Processes => self.processes.selected = None,
            Tab::Users => self.users.selected = None,
            Tab::Details => self.details.selected = None,
            Tab::Services => self.services.selected = None,
            _ => {}
        }
    }

    pub fn set_language(&mut self, language: Language, cx: &mut Context<Self>) {
        self.settings.language = language;
        i18n::set_language(language);
        unsafe { SetWindowTextW(self.window, &HSTRING::from(t("Task Manager"))).ok() };
        self.save_settings();
        cx.notify();
    }

    pub fn set_translate(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings.translate_names = on;
        self.save_settings();
        cx.notify();
    }

    pub fn save_settings(&self) {
        self.settings.save();
    }

    pub fn apply_always_on_top(&self) {
        let place = if self.settings.always_on_top { HWND_TOPMOST } else { HWND_NOTOPMOST };
        unsafe { SetWindowPos(self.window, Some(place), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE).ok() };
    }

    fn before_close(&mut self, window: &mut Window) {
        let bounds = match window.window_bounds() {
            WindowBounds::Windowed(b) | WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => b,
        };
        self.settings.maximized = window.is_maximized();
        self.settings.window = Some([bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height].map(f32::from));
        self.save_settings();
        if self.samples > 1 {
            self.usage.save();
        }
        sys::trace::stop_session();
    }

    /// Starts an administrator copy and closes this one if the user agreed.
    pub fn restart_as_admin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.before_close(window);
        if actions::restart_as_admin("--takeover") {
            cx.quit();
        }
    }

    // ---- drawing ----

    pub fn sidebar_width(&self) -> Pixels {
        if self.compact { theme::NARROW_SIDEBAR } else { theme::SIDEBAR }
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = |height: f32| div().w(px(2.5)).h(px(height)).rounded(px(1.)).bg(rgb(0));
        let logo = div().size(px(18.)).flex_none().rounded(px(5.)).bg(rgb(0xffffff)).flex().items_end().justify_center().gap(px(2.)).py(px(4.)).children([4., 10., 7.].map(bar));
        div()
            .w(self.sidebar_width())
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(10.))
            .pb(px(12.))
            .bg(rgb(theme::PAGE))
            .border_r_1()
            .border_color(rgb(theme::LINE))
            .child(
                div()
                    .window_control_area(WindowControlArea::Drag)
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .h(px(32.))
                    .px(px(8.))
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(logo)
                    .when(!self.compact, |d| d.child(t("Task Manager"))),
            )
            .child(
                div()
                    .id("search")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(32.))
                    .mt(px(8.))
                    .mb(px(12.))
                    .pl(px(9.))
                    .pr(px(6.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(theme::EDGE))
                    .bg(rgb(theme::BG))
                    .text_color(rgb(theme::TEXT_2))
                    .hover(|s| s.border_color(rgb(0x444444)))
                    .on_click(cx.listener(|this, _, window, cx| this.open_palette(window, cx)))
                    .child(icon("search", 16., theme::TEXT_2))
                    .when(self.compact, |d| d.tooltip(hint(t("Search"))))
                    .when(!self.compact, |d| {
                        d.child(t("Search")).child(div().ml_auto().font_family(theme::MONO).text_size(px(11.)).text_color(rgb(theme::TEXT_3)).child("Ctrl K"))
                    }),
            )
            .children(Tab::MAIN.iter().enumerate().map(|(i, tab)| self.nav_item(*tab, Some(i + 1), cx)))
            .child(div().flex_1())
            .child(self.nav_item(Tab::Settings, None, cx))
            .child(self.language_switch(cx))
    }

    fn nav_item(&self, tab: Tab, number: Option<usize>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let on = self.tab == tab;
        let ink = if on { theme::TEXT } else { theme::TEXT_2 };
        div()
            .id(tab.name())
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(32.))
            .px(px(9.))
            .rounded(px(7.))
            .text_color(rgb(ink))
            .when(on, |d| d.bg(rgb(theme::HOVER)).font_weight(FontWeight::MEDIUM))
            .when(!on, |d| d.hover(|s| s.bg(rgb(0x121212)).text_color(rgb(theme::TEXT))))
            .on_click(cx.listener(move |this, _, window, cx| this.show_tab(tab, window, cx)))
            .child(icon(tab.icon(), 16., ink))
            .when(self.compact, |d| d.tooltip(hint(t(tab.name()))))
            .when(!self.compact, |d| d.child(t(tab.name())))
            .children(number.filter(|_| !self.compact).map(|n| {
                let ink = if on { theme::TEXT_2 } else { 0x5a5a5a };
                div().ml_auto().font_family(theme::MONO).text_size(px(11.5)).text_color(rgb(ink)).child(n.to_string())
            }))
    }

    fn language_switch(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div().flex().mt(px(8.)).p(px(2.)).rounded(px(7.)).bg(rgb(theme::RAISED)).border_1().border_color(rgb(theme::LINE)).children(
            // A narrow sidebar has room for one button, which names the language to switch to.
            [(Language::Chinese, "中文", "中"), (Language::English, "English", "EN")].into_iter().filter(|l| !self.compact || l.0 != self.settings.language).map(|(language, label, short)| {
                let label = if self.compact { short } else { label };
                let on = self.settings.language == language;
                div()
                    .id(label)
                    .flex_1()
                    .flex()
                    .justify_center()
                    .rounded(px(5.))
                    .text_size(px(12.5))
                    .line_height(px(25.))
                    .text_color(rgb(if on { 0xffffff } else { theme::TEXT_2 }))
                    .when(on, |d| d.bg(rgb(theme::PRESSED)))
                    .when(!on, |d| d.hover(|s| s.text_color(rgb(theme::TEXT))))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_language(language, cx)))
                    .child(label)
            }),
        )
    }

    fn header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (left, right) = match self.tab {
            Tab::Processes => self.processes_tools(cx),
            Tab::Performance => self.performance_tools(cx),
            Tab::History => self.history_tools(cx),
            Tab::Startup => self.startup_tools(cx),
            Tab::Users => self.users_tools(cx),
            Tab::Details => self.details_tools(cx),
            Tab::Services => self.services_tools(cx),
            Tab::Settings => Default::default(),
        };
        div()
            .window_control_area(WindowControlArea::Drag)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .h(theme::HEADER)
            .pl(px(22.))
            .child(div().mr(px(8.)).text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().child(t(self.tab.name())))
            .children(left)
            .child(div().flex_1())
            .children(right)
            .child(caption_buttons(window))
    }
}

/// Minimise, maximise and close. Windows itself handles the clicks, so snap layouts work on Windows 11.
fn caption_buttons(window: &Window) -> impl IntoElement + use<> {
    let maximize = if window.is_maximized() { "copy" } else { "square" };
    let one = |id: &'static str, area, glyph: &str, size: f32| {
        let close = id == "close";
        div()
            .id(id)
            .occlude()
            .window_control_area(area)
            .w(px(44.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .hover(|s| s.bg(rgb(if close { 0xc42b1c } else { theme::HOVER })))
            .child(icon(glyph, size, theme::TEXT_2))
    };
    div().flex().flex_none().h_full().ml(px(8.)).children([
        one("minimize", WindowControlArea::Min, "minus", 15.),
        one("maximize", WindowControlArea::Max, maximize, 12.),
        one("close", WindowControlArea::Close, "x", 16.),
    ])
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = window.viewport_size().width;
        self.compact = width < px(1040.);
        self.page_width = f32::from(width - self.sidebar_width());
        let page = match self.tab {
            Tab::Processes => self.processes_page(cx).into_any_element(),
            Tab::Performance => self.performance_page(cx).into_any_element(),
            Tab::History => self.history_page(cx).into_any_element(),
            Tab::Startup => self.startup_page(cx).into_any_element(),
            Tab::Users => self.users_page(cx).into_any_element(),
            Tab::Details => self.details_page(cx).into_any_element(),
            Tab::Services => self.services_page(cx).into_any_element(),
            Tab::Settings => self.settings_page(cx).into_any_element(),
        };
        let main = div().flex_1().min_w_0().h_full().flex().flex_col().relative().child(self.header(window, cx)).child(page);
        div()
            .size_full()
            .relative()
            .bg(rgb(theme::BG))
            .font(theme::ui_font())
            .text_size(px(13.))
            .line_height(px(20.))
            .text_color(rgb(theme::TEXT))
            .key_context("TaskManager")
            .on_action(cx.listener(|this, GoToTab(index): &GoToTab, window, cx| {
                this.close_overlays();
                this.show_tab(Tab::MAIN.get(*index).copied().unwrap_or(Tab::Settings), window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| this.step_tab(-1, window, cx)))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.step_tab(1, window, cx)))
            .on_action(cx.listener(|this, _: &OpenPalette, window, cx| this.open_palette(window, cx)))
            .on_action(cx.listener(|this, _: &SwitchLanguage, _, cx| this.set_language(this.settings.language.other(), cx)))
            .on_action(cx.listener(|this, _: &ToggleTranslate, _, cx| this.set_translate(!this.settings.translate_names, cx)))
            .on_action(cx.listener(|this, _: &RunTask, window, cx| this.open_run_dialog(window, cx)))
            .on_action(cx.listener(|this, _: &Refresh, _, _| this.pace.refresh()))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.dismiss(window, cx)))
            .on_action(cx.listener(|this, _: &MoveUp, window, cx| this.step(-1, window, cx)))
            .on_action(cx.listener(|this, _: &MoveDown, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &PageUp, window, cx| this.step(-15, window, cx)))
            .on_action(cx.listener(|this, _: &PageDown, window, cx| this.step(15, window, cx)))
            .on_action(cx.listener(|this, _: &First, window, cx| this.step(-100_000, window, cx)))
            .on_action(cx.listener(|this, _: &Last, window, cx| this.step(100_000, window, cx)))
            .on_action(cx.listener(|this, _: &Expand, _, cx| this.set_expanded(true, cx)))
            .on_action(cx.listener(|this, _: &Collapse, _, cx| this.set_expanded(false, cx)))
            .on_action(cx.listener(|this, _: &Activate, window, cx| this.activate(window, cx)))
            .on_action(cx.listener(|this, _: &EndTask, _, cx| this.end_selected(false, cx)))
            .on_action(cx.listener(|this, _: &EndTree, _, cx| this.end_selected(true, cx)))
            .on_action(cx.listener(|this, _: &ToggleEfficiency, _, cx| this.toggle_efficiency(cx)))
            .on_action(cx.listener(|this, _: &Reveal, _, cx| this.reveal_selected(cx)))
            .on_action(cx.listener(|this, _: &OpenMenu, window, cx| this.open_menu_for_selection(window, cx)))
            .child(div().size_full().flex().key_context("Page").track_focus(&self.focus).child(self.sidebar(cx)).child(main))
            .children(self.render_menu(cx))
            .children(self.render_run_dialog(cx))
            .children(self.render_confirm(cx))
            .children(self.render_palette(cx))
            .children(self.render_toast(cx))
    }
}
