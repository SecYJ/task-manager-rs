//! Things on top of the page: the run box, questions before risky steps, and short messages.

use std::time::Duration;

use gpui::{prelude::*, *};

use super::{
    input::TextInput,
    root::Root,
    target::{ProcessId, danger_button},
    widgets::{button, icon, toggle},
};
use crate::{
    i18n::{self, t},
    sys::{actions, users},
    theme,
};

pub struct RunDialog {
    input: Entity<TextInput>,
    as_admin: bool,
}

pub struct Confirm {
    title: String,
    text: String,
    button: &'static str,
    action: ConfirmAction,
}

#[derive(Clone)]
enum ConfirmAction {
    End { name: String, pids: Vec<ProcessId> },
    SignOut(u32),
}

impl Confirm {
    pub fn end_critical(name: String, pids: Vec<ProcessId>) -> Self {
        Self {
            title: i18n::fill("End {}?", &[&name]),
            text: t("Windows needs this process. Ending it can make Windows unstable or shut it down at once, and you lose unsaved work.").into(),
            button: "End anyway",
            action: ConfirmAction::End { name, pids },
        }
    }

    pub fn end_tree(name: String, pids: Vec<ProcessId>) -> Self {
        Self {
            title: i18n::fill("End {} and everything it started?", &[&name]),
            text: i18n::fill("This ends {} processes. Unsaved work in them is lost.", &[&pids.len().to_string()]),
            button: "End process tree",
            action: ConfirmAction::End { name, pids },
        }
    }

    pub fn sign_out(user: &str, session: u32, own: bool) -> Self {
        let text = if own { "All your programs close, and unsaved work is lost." } else { "All programs of this user close, and unsaved work is lost." };
        Self { title: i18n::fill("Sign out {}?", &[user]), text: t(text).into(), button: "Sign out", action: ConfirmAction::SignOut(session) }
    }
}

pub struct Toast {
    text: SharedString,
    /// Offers to restart with administrator rights.
    needs_admin: bool,
    number: u32,
}

impl Toast {
    pub fn info(text: impl Into<SharedString>) -> Self {
        Self { text: text.into(), needs_admin: false, number: 0 }
    }
}

/// A dark layer over the window with something on it. A click beside it closes it.
pub fn overlay(cx: &mut Context<Root>, content: impl IntoElement) -> Stateful<Div> {
    div()
        .id("overlay")
        .absolute()
        .inset_0()
        .occlude()
        .bg(theme::alpha(0, 0.66))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                this.close_overlays();
                this.focus.focus(window, cx);
                cx.notify();
            }),
        )
        .child(content)
}

fn card(width: f32) -> Div {
    div()
        .w(px(width))
        .p(px(20.))
        .rounded(px(14.))
        .bg(rgb(theme::RAISED))
        .border_1()
        .border_color(rgb(0x333333))
        .shadow(vec![BoxShadow::new(px(0.), px(30.), theme::alpha(0, 1.0)).blur_radius(px(90.))])
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

impl Root {
    pub fn show_toast(&mut self, mut toast: Toast, cx: &mut Context<Self>) {
        thread_local!(static NUMBER: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
        let number = NUMBER.get() + 1;
        NUMBER.set(number);
        toast.number = number;
        let wait = Duration::from_secs(if toast.needs_admin { 10 } else { 4 });
        self.toast = Some(toast);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| {
                if this.toast.as_ref().is_some_and(|t| t.number == number) {
                    this.toast = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Tells what went wrong, and offers administrator rights when they are what is missing.
    pub fn fail(&mut self, what: &str, error: &windows::core::Error, cx: &mut Context<Self>) {
        let needs_admin = actions::is_denied(error) && !actions::is_elevated();
        let why = match () {
            _ if needs_admin => t("Windows allows this to administrators only").to_owned(),
            _ if actions::is_denied(error) => t("Windows protects it").to_owned(),
            _ if actions::is_missing(error) => t("Windows cannot find it").to_owned(),
            _ => error.message().trim_end_matches(['.', '。', '\r', '\n', ' ']).to_owned(),
        };
        self.show_toast(Toast { text: format!("{what}{}{why}", t(": ")).into(), needs_admin, number: 0 }, cx);
    }

    pub fn render_toast(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let toast = self.toast.as_ref()?;
        let bar = div()
            .occlude()
            .flex()
            .items_center()
            .gap(px(12.))
            .max_w(px(760.))
            .min_h(px(40.))
            .py(px(5.))
            .pl(px(14.))
            .pr(px(if toast.needs_admin { 6. } else { 14. }))
            .rounded(px(10.))
            .bg(rgb(0x1f1f1f))
            .border_1()
            .border_color(rgb(0x3a3a3a))
            .shadow(vec![BoxShadow::new(px(0.), px(12.), theme::alpha(0, 0.7)).blur_radius(px(30.))])
            .child(div().min_w_0().child(toast.text.clone()))
            .when(toast.needs_admin, |d| {
                d.child(button("elevate", "shield", t("Restart as administrator")).on_click(cx.listener(|this, _, window, cx| this.restart_as_admin(window, cx))))
            });
        // Centred over the page, not over the sidebar, and above every dialog.
        Some(div().absolute().left(self.sidebar_width()).right_0().bottom(px(78.)).flex().justify_center().child(bar))
    }

    pub fn open_run_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_overlays();
        let input = cx.new(|cx| TextInput::new(t("Program, folder, document or web address"), cx));
        input.read(cx).focus.clone().focus(window, cx);
        self.run = Some(RunDialog { input, as_admin: false });
        cx.notify();
    }

    pub fn submit_run_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &self.run else { return };
        let command = dialog.input.read(cx).text.trim().to_owned();
        if command.is_empty() {
            return;
        }
        match actions::run(&command, dialog.as_admin) {
            // Saying no to the administrator question is not a mistake.
            Err(error) if !actions::was_cancelled(&error) => self.fail(&i18n::fill("Cannot open {}", &[&command]), &error, cx),
            _ => {
                self.run = None;
                self.focus.focus(window, cx);
                self.pace.refresh();
            }
        }
        cx.notify();
    }

    pub fn render_run_dialog(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let dialog = self.run.as_ref()?;
        let as_admin = dialog.as_admin;
        let browse = cx.listener(|_, _: &ClickEvent, window, cx| {
            let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
            cx.spawn_in(window, async move |this, cx| {
                let Ok(Ok(Some(paths))) = paths.await else { return };
                let Some(path) = paths.first().map(|p| p.to_string_lossy().into_owned()) else { return };
                this.update_in(cx, |this, window, cx| {
                    if let Some(dialog) = &this.run {
                        dialog.input.update(cx, |input, cx| input.set(path, window, cx));
                    }
                })
                .ok();
            })
            .detach();
        });
        let field = div().flex().items_center().h(px(36.)).px(px(11.)).rounded(px(8.)).border_1().border_color(rgb(0x444444)).bg(rgb(theme::BG)).child(dialog.input.clone());
        let admin = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(toggle("run as admin", as_admin).on_click(cx.listener(|this, _, _, cx| {
                if let Some(dialog) = &mut this.run {
                    dialog.as_admin = !dialog.as_admin;
                }
                cx.notify();
            })))
            .child(t("With administrator rights"));
        let content = card(480.)
            .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).mb(px(14.)).child(t("Run new task")))
            .child(field)
            .child(div().mt(px(16.)).child(admin))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .mt(px(20.))
                    .child(button("browse", "folder-open", t("Browse")).on_click(browse))
                    .child(button("go", "play", t("Run")).on_click(cx.listener(|this, _, window, cx| this.submit_run_dialog(window, cx)))),
            );
        Some(overlay(cx, div().absolute().top(px(150.)).left_0().right_0().flex().justify_center().child(content)))
    }

    pub fn render_confirm(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let confirm = self.confirm.as_ref()?;
        let action = confirm.action.clone();
        let yes = danger_button("yes", t(confirm.button), None).h(px(30.)).text_size(px(12.5)).on_click(cx.listener(move |this, _, _, cx| {
            this.confirm = None;
            match &action {
                ConfirmAction::End { name, pids } => this.end_processes(name, pids, cx),
                ConfirmAction::SignOut(session) => {
                    if let Err(error) = users::sign_out(*session) {
                        this.fail(t("Cannot sign out"), &error, cx);
                    }
                }
            }
            cx.notify();
        }));
        let no = button("no", "x", t("Cancel")).on_click(cx.listener(|this, _, _, cx| {
            this.confirm = None;
            cx.notify();
        }));
        let title = div().flex().items_center().gap(px(10.)).text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(icon("triangle-alert", 18., theme::RED)).child(confirm.title.clone());
        let content = card(460.)
            .child(title)
            .child(div().mt(px(10.)).text_color(rgb(theme::TEXT_2)).child(confirm.text.clone()))
            .child(div().flex().justify_end().gap(px(8.)).mt(px(20.)).child(no).child(yes));
        Some(overlay(cx, div().absolute().top(px(200.)).left_0().right_0().flex().justify_center().child(content)))
    }
}
