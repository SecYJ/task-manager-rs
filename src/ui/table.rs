//! Plain sortable tables, for the pages that list more facts than load.

use std::rc::Rc;

use gpui::{prelude::*, *};

use super::widgets::icon;
use crate::{i18n::t, theme};

pub struct TableColumn {
    pub title: &'static str,
    /// Zero shares the free room.
    pub width: f32,
    pub right: bool,
}

pub const fn column(title: &'static str, width: f32) -> TableColumn {
    TableColumn { title, width, right: false }
}

pub const fn number(title: &'static str, width: f32) -> TableColumn {
    TableColumn { title, width, right: true }
}

#[derive(Clone, Copy, PartialEq)]
pub struct TableSort {
    pub column: usize,
    pub descending: bool,
}

impl TableSort {
    pub fn click(&mut self, column: usize, columns: &[TableColumn]) {
        let descending = if self.column == column { !self.descending } else { columns[column].right };
        *self = Self { column, descending };
    }

    pub fn apply(&self, order: std::cmp::Ordering) -> std::cmp::Ordering {
        if self.descending { order.reverse() } else { order }
    }
}

/// How many columns fit into the page. In a narrow window the last ones go first, so that names stay readable.
fn fitting(columns: &[TableColumn], page_width: f32) -> usize {
    const LEAST_NAME: f32 = 170.;
    const ALWAYS: usize = 3;
    let fits = |count: &usize| {
        let shown = &columns[..*count];
        let flexible = shown.iter().filter(|c| c.width == 0.0).count() as f32;
        page_width - 28. - shown.iter().map(|c| c.width).sum::<f32>() >= flexible * LEAST_NAME
    };
    (ALWAYS..=columns.len()).rev().find(fits).unwrap_or(ALWAYS)
}

fn place(cell: Div, column: &TableColumn) -> Div {
    let cell = cell.px(px(8.)).min_w_0().flex().items_center();
    let cell = if column.width == 0.0 { cell.flex_1() } else { cell.w(px(column.width)).flex_none() };
    if column.right { cell.justify_end().font_features(theme::tabular()) } else { cell }
}

pub fn table_header(columns: &'static [TableColumn], page_width: f32, sort: TableSort, pick: impl Fn(&usize, &mut Window, &mut App) + 'static) -> impl IntoElement {
    let pick = Rc::new(pick);
    div()
        .flex()
        .flex_none()
        .h(px(34.))
        .px(px(14.))
        .border_b_1()
        .border_color(rgb(theme::LINE))
        .text_size(px(12.))
        .text_color(rgb(theme::TEXT_2))
        .children(columns[..fitting(columns, page_width)].iter().enumerate().map(|(index, column)| {
            let pick = pick.clone();
            let arrow = (sort.column == index).then(|| icon(if sort.descending { "arrow-down" } else { "arrow-up" }, 12., 0xffffff));
            place(div(), column).id(index).h_full().gap(px(5.)).whitespace_nowrap().hover(|s| s.text_color(rgb(theme::TEXT))).on_click(move |_, window, cx| pick(&index, window, cx)).child(t(column.title)).children(arrow)
        }))
}

/// One line of a table. The caller adds clicks.
pub fn table_row(id: impl Into<ElementId>, columns: &'static [TableColumn], page_width: f32, selected: bool, cells: Vec<AnyElement>) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .h(super::processes::ROW)
        .relative()
        .flex()
        .items_center()
        .px(px(14.))
        .text_size(px(12.5))
        .when(!selected, |d| d.hover(|s| s.bg(rgb(0x111111))))
        .when(selected, |d| d.child(div().absolute().top_0().bottom_0().left(px(8.)).right(px(8.)).rounded(px(7.)).bg(rgb(0x1f1f1f)).border_1().border_color(rgb(0x3a3a3a))))
        .children(cells.into_iter().zip(&columns[..fitting(columns, page_width)]).map(|(cell, column)| place(div(), column).child(cell)))
}

/// Cut off with dots when it is too long.
pub fn text(value: impl Into<SharedString>) -> AnyElement {
    div().truncate().child(value.into()).into_any_element()
}

pub fn dim(value: impl Into<SharedString>) -> AnyElement {
    div().truncate().text_color(rgb(theme::TEXT_2)).child(value.into()).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{column, fitting};

    #[test]
    fn narrow_windows_lose_the_last_columns() {
        let columns = [column("Name", 0.), column("Status", 100.), column("PID", 66.), column("Memory", 100.), column("Description", 0.)];
        assert_eq!(fitting(&columns, 1000.), 5);
        assert_eq!(fitting(&columns, 600.), 4);
        assert_eq!(fitting(&columns, 100.), 3);
    }
}
