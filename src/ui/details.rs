//! Every process on its own line, with the facts that experts look for.

use std::{collections::HashMap, ops::Range, sync::Arc};

use gpui::{prelude::*, *};

use super::{
    root::Root,
    table::{TableColumn, TableSort, column, dim, number, table_header, table_row, text},
    widgets::{ThumbDrag, name_label, program_icon, scrollbar},
};
use crate::{
    format,
    i18n::t,
    sys::{process::Process, users},
};

const COLUMNS: &[TableColumn] = &[
    column("Name", 0.),
    number("PID", 66.),
    column("Status", 100.),
    column("User name", 110.),
    number("CPU", 62.),
    number("Memory", 88.),
    number("Threads", 78.),
    number("Handles", 80.),
    column("Description", 0.),
];

pub struct DetailsPage {
    pub selected: Option<u32>,
    /// Scroll to the selected process with the next list.
    pub reveal: bool,
    sort: TableSort,
    rows: Vec<Process>,
    owners: HashMap<u32, Arc<str>>,
    scroll: UniformListScrollHandle,
    drag: ThumbDrag,
}

impl Default for DetailsPage {
    fn default() -> Self {
        Self {
            selected: None,
            reveal: false,
            sort: TableSort { column: 0, descending: false },
            rows: Vec::new(),
            owners: HashMap::new(),
            scroll: UniformListScrollHandle::new(),
            drag: Default::default(),
        }
    }
}

impl Root {
    pub fn build_details(&mut self) {
        let page = &mut self.details;
        let processes = &self.snapshot.processes;
        if processes.iter().any(|p| !page.owners.contains_key(&p.pid)) || page.owners.len() > processes.len() + 50 {
            page.owners = users::owners();
            // Processes that Windows does not tell about are remembered too, so it is not asked again every second.
            for process in processes {
                page.owners.entry(process.pid).or_default();
            }
        }
        if page.selected.is_some_and(|pid| !processes.iter().any(|p| p.pid == pid)) {
            page.selected = None;
        }
        let owners = &page.owners;
        let sort = page.sort;
        let lower = |p: &Process| p.image.to_lowercase();
        page.rows = processes.clone();
        page.rows.sort_by(|a, b| {
            let order = match sort.column {
                0 => lower(a).cmp(&lower(b)),
                1 => a.pid.cmp(&b.pid),
                2 => a.suspended.cmp(&b.suspended),
                3 => owners.get(&b.pid).cmp(&owners.get(&a.pid)),
                4 => ((a.cpu * 10.0) as i64).cmp(&((b.cpu * 10.0) as i64)),
                5 => (a.memory >> 10).cmp(&(b.memory >> 10)),
                6 => a.threads.cmp(&b.threads),
                7 => a.handles.cmp(&b.handles),
                _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            };
            sort.apply(order).then_with(|| lower(a).cmp(&lower(b))).then(a.pid.cmp(&b.pid))
        });
        if std::mem::take(&mut page.reveal)
            && let Some(index) = page.rows.iter().position(|p| Some(p.pid) == page.selected)
        {
            page.scroll.scroll_to_item(index, ScrollStrategy::Center);
        }
    }

    pub fn step_details(&mut self, step: isize) {
        let page = &mut self.details;
        let current = page.rows.iter().position(|p| Some(p.pid) == page.selected);
        let next = current.map_or(0, |i| (i as isize + step).clamp(0, page.rows.len() as isize - 1) as usize);
        page.selected = page.rows.get(next).map(|p| p.pid);
        page.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
    }

    pub fn details_tools(&self, cx: &mut Context<Self>) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let count = div().text_color(rgb(crate::theme::TEXT_3)).child(self.details.rows.len().to_string());
        (vec![count.into_any_element()], vec![self.translate_button(cx).into_any_element()])
    }

    pub fn details_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = &self.details;
        let list = uniform_list(
            "details",
            page.rows.len() + 2,
            cx.processor(|this, range: Range<usize>, _, cx| range.map(|i| this.details_row(i, cx)).collect::<Vec<_>>()),
        )
        .size_full()
        .track_scroll(&page.scroll);
        let handle = page.scroll.0.borrow().base_handle.clone();
        let pick = cx.listener(|this, column: &usize, _, cx| {
            this.details.sort.click(*column, COLUMNS);
            this.build_details();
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
            .children(self.action_bar(cx))
    }

    fn details_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let page = &self.details;
        let Some(p) = page.rows.get(index) else { return div().h(super::processes::ROW).into_any_element() };
        let pid = p.pid;
        let owner = page.owners.get(&pid).filter(|o| !o.is_empty()).map_or("–".into(), |o| SharedString::from(o.clone()));
        let status = match () {
            _ if p.suspended => t("Suspended"),
            _ if p.efficiency => t("Efficiency mode"),
            _ => t("Running"),
        };
        let cpu = if p.cpu < 0.05 { "0".to_owned() } else { format!("{:.1}", p.cpu) };
        let name = div().flex().items_center().gap(px(10.)).min_w_0().child(program_icon(p.exe.as_ref(), &p.name, 18.)).child(text(SharedString::from(p.image.clone())));
        let cells = vec![
            name.into_any_element(),
            dim(pid.to_string()),
            dim(status),
            dim(owner),
            if p.cpu < 0.05 { dim(cpu) } else { text(cpu) },
            text(format::bytes_text(p.memory)),
            dim(p.threads.to_string()),
            dim(format::thousands(p.handles as u64)),
            name_label(&p.name.clone().into(), self.settings.translate_names).text_color(rgb(crate::theme::TEXT_2)).into_any_element(),
        ];
        table_row(("detail", pid), COLUMNS, self.page_width, page.selected == Some(pid), cells)
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.details.selected = Some(pid);
                if event.click_count() == 2 {
                    this.activate(window, cx);
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.details.selected = Some(pid);
                    this.open_process_menu(event.position, window, cx);
                }),
            )
            .into_any_element()
    }
}
