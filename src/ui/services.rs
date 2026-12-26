//! Windows services: what runs, how it starts, and start, stop, restart.

use std::ops::Range;

use gpui::{prelude::*, *};

use super::{
    dialogs::Toast,
    root::Root,
    table::{TableColumn, TableSort, column, dim, number, table_header, table_row},
    target::{bar_button, danger_button, floating_bar, with_fade},
    widgets::{ThumbDrag, button, name_label, scrollbar, segmented},
};
use crate::{
    i18n::{self, t},
    sys::{
        actions,
        services::{self, Service, Start, State},
    },
    theme,
};

const COLUMNS: &[TableColumn] = &[
    column("Name", 0.),
    column("Service name", 170.),
    column("Status", 96.),
    column("Starts", 150.),
    number("PID", 66.),
    column("Description", 0.),
];

pub struct ServicesPage {
    /// Short name of the service.
    pub selected: Option<std::sync::Arc<str>>,
    list: Vec<Service>,
    filter: Option<bool>,
    sort: TableSort,
    rows: Vec<Service>,
    loading: bool,
    scroll: UniformListScrollHandle,
    drag: ThumbDrag,
}

impl Default for ServicesPage {
    fn default() -> Self {
        Self {
            selected: None,
            list: Vec::new(),
            filter: None,
            sort: TableSort { column: 0, descending: false },
            rows: Vec::new(),
            loading: false,
            scroll: UniformListScrollHandle::new(),
            drag: Default::default(),
        }
    }
}

impl Root {
    pub fn load_services(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.services.loading, true) {
            return;
        }
        let known = self.services.list.clone();
        let task = cx.background_executor().spawn(async move { services::list(&known) });
        cx.spawn(async move |this, cx| {
            let list = task.await;
            this.update(cx, |this, cx| {
                this.services.loading = false;
                if this.services.list != list {
                    this.services.list = list;
                    this.build_services();
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn build_services(&mut self) {
        let page = &mut self.services;
        let shown = |s: &&Service| page.filter.is_none_or(|running| (s.state != State::Stopped) == running);
        page.rows = page.list.iter().filter(shown).cloned().collect();
        let sort = page.sort;
        page.rows.sort_by(|a, b| {
            let name = a.name.to_lowercase().cmp(&b.name.to_lowercase());
            let order = match sort.column {
                0 => name,
                1 => a.id.to_lowercase().cmp(&b.id.to_lowercase()),
                2 => a.state.cmp(&b.state),
                3 => a.start.cmp(&b.start),
                4 => a.pid.cmp(&b.pid),
                _ => a.description.cmp(&b.description),
            };
            sort.apply(order).then(name)
        });
    }

    pub fn step_services(&mut self, step: isize) {
        let page = &mut self.services;
        let current = page.rows.iter().position(|s| Some(&s.id) == page.selected.as_ref());
        let next = current.map_or(0, |i| (i as isize + step).clamp(0, page.rows.len() as isize - 1) as usize);
        page.selected = page.rows.get(next).map(|s| s.id.clone());
        page.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
    }

    pub fn services_tools(&self, cx: &mut Context<Self>) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let page = &self.services;
        let running = page.list.iter().filter(|s| s.state != State::Stopped).count();
        let option = |value, label, count: usize| (value, if value == page.filter { format!("{} {count}", t(label)) } else { t(label).to_owned() }.into());
        let options = vec![option(None, "All", page.list.len()), option(Some(true), "Running", running), option(Some(false), "Stopped", page.list.len() - running)];
        let pick = cx.listener(|this, filter: &Option<bool>, _, cx| {
            this.services.filter = *filter;
            this.build_services();
            cx.notify();
        });
        let left = segmented("service filter", options, page.filter, move |value, window, cx| pick(&value, window, cx)).into_any_element();
        let open = button("open-services", "external-link", t("Open Windows Services")).on_click(|_, _, _| actions::open_settings("services.msc"));
        (vec![left], vec![self.translate_button(cx).into_any_element(), open.into_any_element()])
    }

    pub fn services_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = &self.services;
        let list = uniform_list(
            "services",
            page.rows.len() + 2,
            cx.processor(|this, range: Range<usize>, _, cx| range.map(|i| this.service_row(i, cx)).collect::<Vec<_>>()),
        )
        .size_full()
        .track_scroll(&page.scroll);
        let handle = page.scroll.0.borrow().base_handle.clone();
        let pick = cx.listener(|this, column: &usize, _, cx| {
            this.services.sort.click(*column, COLUMNS);
            this.build_services();
            cx.notify();
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .relative()
            .child(table_header(COLUMNS, self.page_width, page.sort, pick))
            .child(div().flex_1().min_h_0().relative().child(list).child(scrollbar(handle, page.drag.clone())))
            .children(self.service_bar(cx))
    }

    fn service_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let page = &self.services;
        let Some(s) = page.rows.get(index) else { return div().h(super::processes::ROW).into_any_element() };
        let (state, dot) = match s.state {
            State::Running => ("Running", 0x4cc38a),
            State::Paused => ("Paused", theme::NETWORK),
            State::Pending => ("Changing", theme::NETWORK),
            State::Stopped => ("Stopped", 0x4a4a4a),
        };
        let start = match s.start {
            Start::Auto => "Automatically",
            Start::Delayed => "Automatically, later",
            Start::Manual => "When needed",
            Start::Disabled => "Disabled",
        };
        let status = div().flex().items_center().gap(px(8.)).text_color(rgb(theme::TEXT_2)).child(div().size(px(6.)).rounded(px(3.)).bg(rgb(dot))).child(t(state));
        let cells = vec![
            name_label(&s.name.clone().into(), self.settings.translate_names).into_any_element(),
            dim(SharedString::from(s.id.clone())),
            status.into_any_element(),
            dim(t(start)),
            dim(if s.pid == 0 { String::new() } else { s.pid.to_string() }),
            dim(SharedString::from(s.description.clone())),
        ];
        let id = s.id.clone();
        table_row(("service", index), COLUMNS, self.page_width, page.selected.as_ref() == Some(&s.id), cells)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.services.selected = Some(id.clone());
                cx.notify();
            }))
            .into_any_element()
    }

    fn service_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let id = self.services.selected.as_ref()?;
        let service = self.services.list.iter().find(|s| s.id == *id)?;
        let name = i18n::shown_name(&service.name.clone().into(), self.settings.translate_names);
        let act = |action: fn(&str) -> windows::core::Result<()>, failed: &'static str| {
            let id = service.id.clone();
            cx.listener(move |this, _: &ClickEvent, _, cx| this.change_service(&id, action, failed, cx))
        };
        let running = service.state != State::Stopped;
        let bar = floating_bar()
            .child(div().mr(px(12.)).max_w(px(300.)).truncate().font_weight(FontWeight::MEDIUM).child(name))
            .when(running, |d| d.child(danger_button("stop", t("Stop"), None).on_click(act(services::stop, "Cannot stop {}"))))
            .when(running, |d| d.child(bar_button("restart", "rotate-ccw", t("Restart")).on_click(act(services::restart, "Cannot restart {}"))))
            .when(!running, |d| d.child(bar_button("start", "play", t("Start service")).on_click(act(services::start, "Cannot start {}"))))
            .when(service.pid != 0, |d| {
                let pid = service.pid;
                d.child(bar_button("process", "info", t("Show process")).on_click(cx.listener(move |this, _, window, cx| this.show_details(pid, window, cx))))
            });
        Some(with_fade(bar))
    }

    fn change_service(&mut self, id: &str, action: fn(&str) -> windows::core::Result<()>, failed: &'static str, cx: &mut Context<Self>) {
        let id = id.to_owned();
        let name = self.services.list.iter().find(|s| *s.id == *id).map(|s| i18n::shown_name(&s.name.clone().into(), self.settings.translate_names)).unwrap_or_default();
        // Stopping can take seconds, so it must not hold up the window.
        let task = cx.background_executor().spawn(async move { action(&id) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(()) => this.show_toast(Toast::info(i18n::fill("{}: done", &[&name])), cx),
                    Err(error) => this.fail(&i18n::fill(failed, &[&name]), &error, cx),
                }
                this.load_services(cx);
            })
            .ok();
        })
        .detach();
    }
}
