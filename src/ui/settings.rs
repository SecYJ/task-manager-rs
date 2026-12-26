//! Settings, and the list of shortcuts.

use gpui::{prelude::*, *};

use super::{
    Tab,
    dialogs::Toast,
    root::Root,
    startup::admin_note,
    widgets::{button, segmented, shortcut, toggle},
};
use crate::{
    i18n::{Language, t},
    settings::Speed,
    sys::actions,
    theme,
};

const SHORTCUTS: [(&str, &str); 16] = [
    ("Go to tab 1 to 7", "Ctrl 1–7"),
    ("Last tab", "Ctrl 9"),
    ("Previous tab", "Ctrl PgUp"),
    ("Next tab", "Ctrl PgDn"),
    ("Search and commands", "Ctrl K"),
    ("Run new task", "Ctrl N"),
    ("Switch language", "Ctrl L"),
    ("Translate names", "T"),
    ("End task", "Del"),
    ("End process tree", "Shift Del"),
    ("Efficiency mode", "E"),
    ("Open file location", "O"),
    ("Open or close an app's processes", "← →"),
    ("Menu of the selected process", "Shift F10"),
    ("Update now", "F5"),
    ("Settings", "Ctrl ,"),
];

fn line(title: &'static str, note: &'static str, control: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(20.))
        .min_h(px(58.))
        .py(px(9.))
        .border_b_1()
        .border_color(rgb(theme::LINE))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::MEDIUM).child(t(title)))
                .when(!note.is_empty(), |d| d.child(div().text_size(px(12.5)).line_height(px(18.)).text_color(rgb(theme::TEXT_2)).child(t(note)))),
        )
        .child(control)
}

impl Root {
    pub fn set_always_on_top(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings.always_on_top = on;
        self.apply_always_on_top();
        self.save_settings();
        cx.notify();
    }

    fn set_replaces_task_manager(&mut self, on: bool, cx: &mut Context<Self>) {
        // Without administrator rights a second copy asks for them, changes the one setting and ends.
        let result = if actions::is_elevated() {
            actions::set_replaces_task_manager(on)
        } else {
            let argument = if on { "--replace-task-manager" } else { "--restore-task-manager" };
            if !actions::restart_as_admin(argument) {
                return;
            }
            Ok(())
        };
        if let Err(error) = result {
            return self.fail(t("Cannot change this setting"), &error, cx);
        }
        cx.spawn(async move |this, cx| {
            // The other copy needs a moment. Read back what Windows really has now.
            for _ in 0..20 {
                cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
                if actions::replaces_task_manager() == on {
                    break;
                }
            }
            this.update(cx, |this, cx| {
                this.replaces_task_manager = actions::replaces_task_manager();
                if this.replaces_task_manager == on {
                    let text = if on { "Ctrl+Shift+Esc now opens this app" } else { "Ctrl+Shift+Esc opens the Windows Task Manager again" };
                    this.show_toast(Toast::info(t(text)), cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn settings_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = &self.settings;
        let language = {
            let pick = cx.listener(|this, language: &Language, _, cx| this.set_language(*language, cx));
            segmented("language", vec![(Language::Chinese, "中文".into()), (Language::English, "English".into())], s.language, move |v, w, cx| pick(&v, w, cx))
        };
        let speed = {
            let pick = cx.listener(|this, speed: &Speed, _, cx| {
                this.settings.speed = *speed;
                this.pace.set(speed.interval());
                this.save_settings();
                cx.notify();
            });
            segmented("speed", Speed::ALL.map(|(speed, name)| (speed, t(name).into())).to_vec(), s.speed, move |v, w, cx| pick(&v, w, cx))
        };
        let start = {
            let pick = cx.listener(|this, tab: &Option<Tab>, _, cx| {
                this.settings.start_tab = *tab;
                this.save_settings();
                cx.notify();
            });
            let mut options = vec![(None, t("Last used").into())];
            options.extend([Tab::Processes, Tab::Performance, Tab::Startup, Tab::Details, Tab::Services].map(|tab| (Some(tab), t(tab.name()).into())));
            segmented("start tab", options, s.start_tab, move |v, w, cx| pick(&v, w, cx))
        };
        let (translate, on_top, replaces) = (s.translate_names, s.always_on_top, self.replaces_task_manager);
        let admin = if actions::is_elevated() {
            admin_note("Running as administrator").into_any_element()
        } else {
            button("admin", "shield", t("Restart as administrator")).on_click(cx.listener(|this, _, window, cx| this.restart_as_admin(window, cx))).into_any_element()
        };
        let keys = div().grid().grid_cols(2).gap_x(px(44.)).children(SHORTCUTS.map(|(label, keys)| {
            div().flex().items_center().justify_between().h(px(36.)).border_b_1().border_color(rgb(theme::LINE)).child(t(label)).child(shortcut(keys))
        }));
        let heading = |text| div().mt(px(30.)).mb(px(8.)).text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(t(text));
        div().id("settings").flex_1().min_h_0().overflow_y_scroll().border_t_1().border_color(rgb(theme::LINE)).child(
            div()
                .max_w(px(860.))
                .px(px(22.))
                .pt(px(6.))
                .pb(px(30.))
                .child(line("Language", "", language))
                .child(line(
                    "Translate names",
                    "Shows the names of Windows programs and services in both languages. Works without internet.",
                    toggle("translate names", translate).on_click(cx.listener(move |this, _, _, cx| this.set_translate(!translate, cx))),
                ))
                .child(line("Update speed", "", speed))
                .child(line("Open with", "", start))
                .child(line("Always on top", "", toggle("on top", on_top).on_click(cx.listener(move |this, _, _, cx| this.set_always_on_top(!on_top, cx)))))
                .child(line(
                    "Replace the Windows Task Manager",
                    "Ctrl+Shift+Esc and the taskbar menu open this app. Windows asks for permission once. You can turn it off again here.",
                    toggle("replace", replaces).on_click(cx.listener(move |this, _, _, cx| this.set_replaces_task_manager(!replaces, cx))),
                ))
                .child(line("Administrator", "Needed for network use per process, exact disk numbers, sign-in times, and for ending protected programs.", admin))
                .child(heading("Shortcuts"))
                .child(keys),
        )
    }
}
