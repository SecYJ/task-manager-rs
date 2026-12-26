//! Signed-in users with the load of everything they run.

use std::{collections::HashSet, ops::Range};

use gpui::{prelude::*, *};

use super::{
    dialogs::Confirm,
    processes::{Column, Load, ProcessRow, ROW, Row, Selection, Sort, app_rows},
    root::Root,
    target::process_of,
    widgets::{ThumbDrag, button, icon, scrollbar},
};
use crate::{
    i18n::t,
    sys::users::{self, User},
    theme,
};

pub struct UsersPage {
    pub selected: Option<Selection>,
    pub expanded: HashSet<u32>,
    closed: HashSet<u32>,
    sort: Sort,
    rows: Vec<UserRow>,
    scroll: UniformListScrollHandle,
    drag: ThumbDrag,
}

#[derive(Clone)]
enum UserRow {
    User { user: User, load: Load, count: usize, open: bool },
    Process(ProcessRow),
    Space,
}

impl Default for UsersPage {
    fn default() -> Self {
        Self {
            selected: None,
            expanded: Default::default(),
            closed: Default::default(),
            sort: Sort { column: Column::Memory, descending: true },
            rows: Vec::new(),
            scroll: UniformListScrollHandle::new(),
            drag: Default::default(),
        }
    }
}

impl Root {
    pub fn build_users(&mut self) {
        let page = &mut self.users;
        let processes = &self.snapshot.processes;
        page.rows.clear();
        for user in users::list() {
            let own = || processes.iter().filter(|p| p.session == user.session);
            let open = !page.closed.contains(&user.session);
            page.rows.push(UserRow::User { load: Load::of(own()), count: own().count(), open, user: user.clone() });
            if open {
                for (_, app, children) in app_rows(own(), page.sort, &page.expanded) {
                    page.rows.push(UserRow::Process(app));
                    page.rows.extend(children.into_iter().map(UserRow::Process));
                }
            }
        }
        page.rows.extend([UserRow::Space, UserRow::Space]);
    }

    pub fn step_users(&mut self, step: isize) {
        let page = &mut self.users;
        let selection = |r: &UserRow| if let UserRow::Process(r) = r { process_of(&Row::Process(r.clone())) } else { None };
        let rows: Vec<_> = page.rows.iter().enumerate().filter_map(|(i, r)| Some((i, selection(r)?))).collect();
        let current = rows.iter().position(|(_, s)| Some(*s) == page.selected);
        let next = current.map_or(0, |i| (i as isize + step).clamp(0, rows.len() as isize - 1) as usize);
        if let Some((index, selection)) = rows.get(next) {
            page.selected = Some(*selection);
            page.scroll.scroll_to_item(*index, ScrollStrategy::Nearest);
        }
    }

    pub fn users_tools(&self, cx: &mut Context<Self>) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let lock = button("lock", "lock", t("Lock")).on_click(cx.listener(|this, _, _, cx| {
            if let Err(error) = users::lock() {
                this.fail(t("Cannot lock"), &error, cx);
            }
        }));
        (Vec::new(), vec![self.translate_button(cx).into_any_element(), lock.into_any_element()])
    }

    pub fn users_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = &self.users;
        let list = uniform_list(
            "users",
            page.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let rows: Vec<_> = this.users.rows[range].to_vec();
                rows.into_iter().map(|row| this.user_row(row, cx)).collect::<Vec<_>>()
            }),
        )
        .size_full()
        .track_scroll(&page.scroll);
        let handle = page.scroll.0.borrow().base_handle.clone();
        let sort = cx.listener(|this, column: &Column, _, cx| {
            this.users.sort.click(*column);
            this.build_users();
            cx.notify();
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .relative()
            .child(self.load_header(page.sort, sort))
            .child(div().flex_1().min_h_0().relative().child(list).child(scrollbar(handle, page.drag.clone())))
            .children(self.action_bar(cx))
    }

    fn user_row(&self, row: UserRow, cx: &mut Context<Self>) -> AnyElement {
        let (user, load, count, open) = match row {
            UserRow::Space => return div().h(ROW).into_any_element(),
            UserRow::Process(row) => {
                let selected = self.users.selected == Some(row.selection());
                return self.process_row(&row, selected, cx).into_any_element();
            }
            UserRow::User { user, load, count, open } => (user, load, count, open),
        };
        let session = user.session;
        let small = |id: &'static str, label: &'static str| {
            div()
                .id((id, session as usize))
                .px(px(8.))
                .rounded(px(5.))
                .text_size(px(12.))
                .text_color(rgb(theme::TEXT_2))
                .hover(|s| s.bg(rgb(theme::PRESSED)).text_color(rgb(theme::TEXT)))
                .child(t(label))
        };
        let (name, own) = (user.name.clone(), users::own_session() == session);
        let sign_out = small("sign out", "Sign out").on_click(cx.listener(move |this, _, _, cx| {
            this.confirm = Some(Confirm::sign_out(&name, session, own));
            cx.stop_propagation();
            cx.notify();
        }));
        let disconnect = small("disconnect", "Disconnect").on_click(cx.listener(move |this, _, _, cx| {
            if let Err(error) = users::disconnect(session) {
                this.fail(t("Cannot disconnect"), &error, cx);
            }
            cx.stop_propagation();
        }));
        div()
            .id(("user", session))
            .group("user")
            .w_full()
            .h(ROW)
            .flex()
            .items_center()
            .pl(px(14.))
            .pr(px(12.))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.users.closed.remove(&session) {
                    this.users.closed.insert(session);
                }
                this.build_users();
                cx.notify();
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .pl(px(4.))
                    .child(icon(if open { "chevron-down" } else { "chevron-right" }, 13., theme::TEXT_3))
                    .child(div().size(px(22.)).flex_none().rounded(px(11.)).bg(rgb(theme::EDGE)).flex().items_center().justify_center().child(icon("user", 13., theme::TEXT)))
                    .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(SharedString::from(user.name)))
                    .child(div().flex_none().text_size(px(12.)).text_color(rgb(theme::TEXT_3)).child(count.to_string()))
                    .when(!user.active, |d| d.child(div().text_size(px(12.)).text_color(rgb(theme::TEXT_3)).child(t("Disconnected"))))
                    .child(div().flex().opacity(0.).group_hover("user", |s| s.opacity(1.)).child(sign_out).child(disconnect)),
            )
            .children(self.load_cells(&load))
            .into_any_element()
    }
}
