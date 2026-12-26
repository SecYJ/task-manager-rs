//! Programs that start at sign-in, what they cost, and a switch for each.

use gpui::{prelude::*, *};

use super::{
    dialogs::Toast,
    processes::app_rows,
    root::Root,
    widgets::{button, icon, name_label, program_icon, segmented, toggle},
};
use crate::{
    format,
    i18n::{self, t},
    sys::{
        process::Process,
        startup::{self, Impact, Source, StartupApp},
    },
    theme,
};

#[derive(Default)]
pub struct StartupPage {
    apps: Vec<StartupApp>,
    /// Only those that are on, or only those that are off.
    filter: Option<bool>,
    loaded: bool,
}

/// How much an app weighs in the bar: time at sign-in if Windows tells it, otherwise memory in use now.
struct Weight {
    amount: f32,
    text: String,
}

impl Root {
    pub fn load_startup(&mut self, cx: &mut Context<Self>) {
        // Shell objects belong to one thread, so the whole job runs on its own.
        let (sender, receiver) = futures::channel::oneshot::channel();
        std::thread::spawn(move || sender.send(startup::list()).ok());
        cx.spawn(async move |this, cx| {
            let Ok(mut apps) = receiver.await else { return };
            // Sorted once, so a row stays where it is after a click on its switch.
            let cost = |app: &StartupApp| app.cost.as_ref().map_or(0, |c| c.cpu_ms);
            apps.sort_by_cached_key(|a| (!a.enabled, std::cmp::Reverse(cost(a)), a.name.to_lowercase()));
            this.update(cx, |this, cx| {
                this.startup.apps = apps;
                this.startup.loaded = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn has_sign_in_costs(&self) -> bool {
        self.startup.apps.iter().any(|a| a.cost.is_some())
    }

    fn belongs(app: &StartupApp, process: &Process) -> bool {
        let (Some(own), Some(exe)) = (&app.exe, &process.exe) else { return false };
        match app.source {
            Source::Store { .. } => exe.app_id() == Some(app.command.as_str()),
            _ => own.path.eq_ignore_ascii_case(&exe.path),
        }
    }

    fn weight(&self, app: &StartupApp) -> Option<Weight> {
        if self.has_sign_in_costs() {
            let cost = app.cost?;
            return Some(Weight { amount: cost.cpu_ms as f32, text: format!("{:.1} s", cost.cpu_ms as f32 / 1000.0) });
        }
        let processes = &self.snapshot.processes;
        let mut roots: Vec<u32> = processes.iter().filter(|p| Self::belongs(app, p)).map(|p| p.root).collect();
        roots.dedup();
        let bytes: u64 = processes.iter().filter(|p| roots.contains(&p.root)).map(|p| p.memory).sum();
        (bytes > 0).then(|| Weight { amount: bytes as f32, text: format::bytes_text(bytes) })
    }

    pub fn startup_tools(&self, cx: &mut Context<Self>) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let page = &self.startup;
        let on = page.apps.iter().filter(|a| a.enabled).count();
        let option = |value, label, count: usize| (value, format!("{} {count}", t(label)).into());
        let options = vec![option(None, "All", page.apps.len()), option(Some(true), "On", on), option(Some(false), "Off", page.apps.len() - on)];
        let pick = cx.listener(|this, filter: &Option<bool>, _, cx| {
            this.startup.filter = *filter;
            cx.notify();
        });
        let left = segmented("startup filter", options, page.filter, move |value, window, cx| pick(&value, window, cx));
        let add = button("add", "plus", t("Add app")).on_click(cx.listener(|this, _, _, cx| this.add_startup_app(cx)));
        (vec![left.into_any_element()], vec![add.into_any_element()])
    }

    fn add_startup_app(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.first() else { return };
            let result = startup::add(&path.to_string_lossy());
            this.update(cx, |this, cx| match result {
                Ok(()) => this.load_startup(cx),
                Err(error) => this.fail(t("Cannot add this app"), &error, cx),
            })
            .ok();
        })
        .detach();
    }

    fn switch_startup_app(&mut self, index: usize, cx: &mut Context<Self>) {
        let app = &mut self.startup.apps[index];
        let on = !app.enabled;
        match startup::set_enabled(&app.source, on) {
            Ok(()) => {
                app.enabled = on;
                let name = i18n::shown_name(&app.name.clone().into(), self.settings.translate_names);
                let text = if on { "{} will start with Windows" } else { "{} will not start with Windows" };
                self.show_toast(Toast::info(i18n::fill(text, &[&name])), cx);
            }
            Err(error) => {
                let name = i18n::shown_name(&app.name.clone().into(), self.settings.translate_names);
                self.fail(&i18n::fill("Cannot change {}", &[&name]), &error, cx);
            }
        }
    }

    pub fn startup_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let timed = self.has_sign_in_costs();
        let weights: Vec<_> = self.startup.apps.iter().map(|a| self.weight(a)).collect();
        let most = weights.iter().flatten().map(|w| w.amount).fold(0.0, f32::max).max(1.0);
        let on: Vec<usize> = (0..self.startup.apps.len()).filter(|i| self.startup.apps[*i].enabled).collect();
        let sum: f32 = on.iter().filter_map(|i| weights[*i].as_ref()).map(|w| w.amount).sum();
        let off = self.startup.apps.len() - on.len();

        let (title, note) = if timed {
            let title = i18n::fill("Startup apps add {} s to sign-in", &[&format!("{:.1}", sum / 1000.0)]);
            (title, i18n::fill("{} apps are on, {} are off", &[&on.len().to_string(), &off.to_string()]))
        } else {
            let title = i18n::fill("{} apps start with Windows", &[&on.len().to_string()]);
            (title, i18n::fill("Those that still run use {} of memory now", &[&format::bytes_text(sum as u64)]))
        };
        let ask = (!timed && self.startup.loaded).then(|| {
            button("times", "shield", t("Show time at sign-in")).on_click(cx.listener(|this, _, window, cx| this.restart_as_admin(window, cx)))
        });

        let mut heavy: Vec<_> = on.iter().filter_map(|i| Some((*i, weights[*i].as_ref()?.amount))).filter(|w| w.1 > 0.0).collect();
        heavy.sort_by(|a, b| b.1.total_cmp(&a.1));
        let bar = div().flex().gap(px(2.)).h(px(28.)).mb(px(20.)).children(heavy.iter().enumerate().map(|(rank, (index, amount))| {
            let name = i18n::shown_name(&self.startup.apps[*index].name.clone().into(), false);
            div()
                .flex_basis(relative(0.))
                .flex_grow(*amount)
                .min_w(px(3.))
                .rounded(px(5.))
                .bg(theme::alpha(theme::CPU, (0.85 - rank as f32 * 0.12).max(0.22)))
                .overflow_hidden()
                .text_size(px(12.))
                .line_height(px(28.))
                .text_color(rgb(0xffffff))
                .when(amount / sum > 0.12, |d| d.child(div().px(px(9.)).truncate().child(name)))
        }));

        let head = |label: &'static str| div().child(t(label));
        let header = div()
            .flex()
            .items_center()
            .h(px(34.))
            .text_size(px(12.5))
            .text_color(rgb(theme::TEXT_2))
            .child(head("App").flex_1())
            .child(head(if timed { "Time at last sign-in" } else { "Memory now" }).w(px(250.)))
            .child(head(if timed { "Impact" } else { "Status" }).w(px(110.)))
            .child(div().w(px(60.)));

        let filter = self.startup.filter;
        let shown = (0..self.startup.apps.len()).filter(|i| filter.is_none_or(|f| self.startup.apps[*i].enabled == f));
        let rows: Vec<_> = shown.map(|i| self.startup_row(i, weights[i].as_ref(), most, timed, cx)).collect();

        div().id("startup").flex_1().min_h_0().overflow_y_scroll().border_t_1().border_color(rgb(theme::LINE)).child(
            div()
                .px(px(22.))
                .py(px(14.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .mb(px(16.))
                        .child(
                            div()
                                .flex_1()
                                .child(div().text_size(px(24.)).line_height(px(30.)).font_weight(FontWeight::SEMIBOLD).child(title))
                                .child(div().text_color(rgb(theme::TEXT_2)).child(note)),
                        )
                        .children(ask),
                )
                .child(bar)
                .child(header)
                .children(rows),
        )
    }

    fn startup_row(&self, index: usize, weight: Option<&Weight>, most: f32, timed: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let app = &self.startup.apps[index];
        let on = app.enabled;
        let status = match (timed, app.cost, weight) {
            (true, Some(cost), _) => match cost.impact() {
                Impact::High => "High",
                Impact::Medium => "Medium",
                Impact::Low => "Low",
            },
            (true, None, _) => "Not measured",
            (false, _, Some(_)) => "Running",
            (false, _, None) => "Not running",
        };
        let name: SharedString = app.name.clone().into();
        let mut under = app.publisher.to_string();
        if app.source.needs_admin() {
            let all = t("for all users");
            under = if under.is_empty() { all.into() } else { format!("{under}, {all}") };
        }
        div()
            .flex()
            .items_center()
            .h(px(49.))
            .border_t_1()
            .border_color(rgb(theme::LINE))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .pr(px(12.))
                    .child(div().when(!on, |d| d.opacity(0.55)).child(program_icon(app.exe.as_ref(), &app.name, 28.)))
                    .child(
                        div()
                            .min_w_0()
                            .line_height(px(17.))
                            .child(name_label(&name, self.settings.translate_names).font_weight(FontWeight::MEDIUM).when(!on, |d| d.text_color(rgb(theme::TEXT_2))))
                            .when(!under.is_empty(), |d| d.child(div().truncate().text_size(px(12.)).text_color(rgb(theme::TEXT_2)).child(under))),
                    ),
            )
            .child(div().w(px(250.)).flex().items_center().gap(px(12.)).font_features(theme::tabular()).when(!on, |d| d.text_color(rgb(theme::TEXT_2))).children(weight.map(|w| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(div().h(px(6.)).w(px((w.amount / most * 170.0).max(2.0))).rounded(px(3.)).bg(rgb(if on { theme::CPU } else { 0x3a3a3a })))
                    .child(w.text.clone())
            })))
            .child(div().w(px(110.)).text_color(rgb(theme::TEXT_2)).child(t(status)))
            .child(div().w(px(60.)).flex().justify_end().child(toggle(("startup switch", index), on).on_click(cx.listener(move |this, _, _, cx| this.switch_startup_app(index, cx)))))
    }

    /// Used by the palette to list open apps.
    pub fn open_apps(&self) -> Vec<super::processes::ProcessRow> {
        app_rows(self.snapshot.processes.iter(), self.processes.sort, &Default::default()).into_iter().map(|a| a.1).collect()
    }
}

/// A small lock with an explanation.
pub fn admin_note(text: &'static str) -> impl IntoElement {
    div().flex().items_center().gap(px(7.)).text_size(px(12.5)).text_color(rgb(theme::TEXT_2)).child(icon("shield", 14., theme::TEXT_2)).child(t(text))
}
