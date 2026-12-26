//! What each program used since counting began.

use std::{ops::Range, sync::Arc};

use gpui::{prelude::*, *};

use super::{
    root::Root,
    table::{TableColumn, TableSort, column, dim, number, table_header, table_row, text},
    widgets::{ThumbDrag, button, hint, icon, name_label, program_icon, scrollbar},
};
use crate::{
    format,
    i18n::{self, t},
    sys::{actions, exe::Exe, history::Usage},
    theme,
};

const COLUMNS: &[TableColumn] =
    &[column("Name", 0.), number("Processor time", 200.), number("Read and written", 160.), number("Network", 130.), number("Peak memory", 130.)];

pub struct HistoryPage {
    sort: TableSort,
    rows: Vec<(Arc<Exe>, Usage)>,
    most: u64,
    scroll: UniformListScrollHandle,
    drag: ThumbDrag,
}

impl Default for HistoryPage {
    fn default() -> Self {
        Self { sort: TableSort { column: 1, descending: true }, rows: Vec::new(), most: 1, scroll: UniformListScrollHandle::new(), drag: Default::default() }
    }
}

impl Root {
    pub fn build_history(&mut self) {
        let page = &mut self.history;
        page.rows = self.usage.programs();
        page.most = page.rows.iter().map(|r| r.1.cpu_time).max().unwrap_or(1).max(1);
        let sort = page.sort;
        page.rows.sort_by(|(a, x), (b, y)| {
            let name = a.name.to_lowercase().cmp(&b.name.to_lowercase());
            let order = match sort.column {
                0 => name,
                1 => (x.cpu_time / 10_000_000).cmp(&(y.cpu_time / 10_000_000)),
                2 => (x.disk >> 20).cmp(&(y.disk >> 20)),
                3 => (x.network >> 20).cmp(&(y.network >> 20)),
                _ => (x.peak_memory >> 20).cmp(&(y.peak_memory >> 20)),
            };
            sort.apply(order).then(name)
        });
    }

    /// Programs that do not run now have not shown their icon yet.
    pub fn load_history_icons(&self, cx: &mut Context<Self>) {
        let missing: Vec<_> = self.history.rows.iter().map(|r| r.0.clone()).filter(|e| !e.icon_is_loaded()).collect();
        if missing.is_empty() {
            return;
        }
        let load = cx.background_spawn(async move { missing.iter().for_each(|e| e.load_icon()) });
        cx.spawn(async move |this, cx| {
            load.await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    }

    pub fn history_tools(&self, cx: &mut Context<Self>) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let since = i18n::fill("Since {}", &[&i18n::date(self.usage.since)]);
        let note = t("Counts every program that ran while Task Manager was open, with what it had used before.");
        let left = div().id("since").occlude().flex().items_center().gap(px(6.)).text_color(rgb(theme::TEXT_2)).child(since).child(icon("info", 12., theme::TEXT_3)).tooltip(hint(note));
        let clear = button("clear", "trash-2", t("Start again from zero")).on_click(cx.listener(|this, _, _, cx| {
            this.usage.clear(&this.snapshot.processes);
            this.build_history();
            cx.notify();
        }));
        (vec![left.into_any_element()], vec![self.translate_button(cx).into_any_element(), clear.into_any_element()])
    }

    pub fn history_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = &self.history;
        let list = uniform_list("history", page.rows.len(), cx.processor(|this, range: Range<usize>, _, _| range.map(|i| this.history_row(i)).collect::<Vec<_>>()))
            .size_full()
            .track_scroll(&page.scroll);
        let handle = page.scroll.0.borrow().base_handle.clone();
        let pick = cx.listener(|this, column: &usize, _, cx| {
            this.history.sort.click(*column, COLUMNS);
            this.build_history();
            cx.notify();
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(table_header(COLUMNS, self.page_width, page.sort, pick))
            .child(div().flex_1().min_h_0().relative().child(list).child(scrollbar(handle, page.drag.clone())))
    }

    fn history_row(&self, index: usize) -> AnyElement {
        let (exe, usage) = &self.history.rows[index];
        let name = SharedString::from(exe.name.clone());
        let name = div().flex().items_center().gap(px(10.)).min_w_0().child(program_icon(Some(exe), &name, 20.)).child(name_label(&name, self.settings.translate_names));
        let share = usage.cpu_time as f32 / self.history.most as f32;
        let bar = div().w(px(96.)).h(px(4.)).rounded(px(2.)).bg(rgb(theme::HOVER)).child(div().h_full().w(relative(share.max(0.01))).rounded(px(2.)).bg(rgb(theme::CPU)));
        let time = div().flex().items_center().gap(px(12.)).child(bar).child(div().w(px(62.)).flex().justify_end().child(format::cpu_time(usage.cpu_time)));
        let network = if actions::is_elevated() || usage.network > 0 { text(format::bytes_text(usage.network)) } else { dim("–") };
        let cells = vec![name.into_any_element(), time.into_any_element(), text(format::bytes_text(usage.disk)), network, dim(format::bytes_text(usage.peak_memory))];
        table_row(("history", index), COLUMNS, self.page_width, false, cells).into_any_element()
    }
}
