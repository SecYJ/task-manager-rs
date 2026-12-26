//! Small building blocks that every page uses.

use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui::{prelude::*, *};

use crate::{i18n, sys::exe::Exe, theme};

pub fn icon(name: &str, size: f32, color: u32) -> Svg {
    svg().path(name.to_owned()).size(px(size)).flex_none().text_color(rgb(color))
}

/// The program's own icon, or a quiet glyph when its exe has none.
pub fn program_icon(exe: Option<&Arc<Exe>>, name: &str, size: f32) -> AnyElement {
    match exe.and_then(|e| e.loaded_icon()) {
        Some(image) => img(image).size(px(size)).flex_none().into_any_element(),
        None => {
            let glyph = match name {
                "Desktop Window Manager" | "Application Frame Host" => "app-window",
                "System" | "Registry" | "Memory Compression" | "Secure System" => "cpu",
                "Console Window Host" | "Windows Command Processor" => "square-terminal",
                n if n.contains("Audio") => "volume-2",
                n if n.contains("Defender") || n.contains("Security") => "shield",
                _ => "cog",
            };
            div().size(px(size)).flex_none().flex().items_center().justify_center().child(icon(glyph, size * 0.77, 0x8f8f8f)).into_any_element()
        }
    }
}

pub fn kbd(keys: impl Into<SharedString>) -> Div {
    div()
        .font_family(theme::MONO)
        .text_size(px(11.))
        .line_height(px(18.))
        .px(px(5.))
        .border_1()
        .border_color(rgb(theme::EDGE))
        .rounded(px(4.))
        .text_color(rgb(theme::TEXT_2))
        .whitespace_nowrap()
        .child(keys.into())
}

/// One key cap per key of a shortcut such as `Ctrl PgUp`.
pub fn shortcut(keys: &str) -> Div {
    div().flex().gap(px(4.)).children(keys.split(' ').map(|k| kbd(k.to_owned()).bg(rgb(theme::HOVER)).border_color(rgb(0x363636))))
}

pub fn button(id: impl Into<ElementId>, glyph: &str, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(7.))
        .h(px(30.))
        .px(px(11.))
        .rounded(px(7.))
        .border_1()
        .border_color(rgb(theme::EDGE))
        .bg(rgb(theme::BG))
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .hover(|s| s.bg(rgb(theme::HOVER)))
        .active(|s| s.bg(rgb(theme::PRESSED)))
        .child(icon(glyph, 14., theme::TEXT))
        .child(label.into())
}

/// A row of choices of which one is on.
pub fn segmented<T: Copy + PartialEq + 'static>(id: &'static str, options: Vec<(T, SharedString)>, current: T, pick: impl Fn(T, &mut Window, &mut App) + 'static) -> Div {
    let pick = Rc::new(pick);
    div()
        .flex()
        .flex_none()
        .occlude()
        .p(px(2.))
        .rounded(px(7.))
        .bg(rgb(theme::RAISED))
        .border_1()
        .border_color(rgb(theme::LINE))
        .children(options.into_iter().enumerate().map(|(index, (value, label))| {
            let (on, pick) = (value == current, pick.clone());
            div()
                .id((id, index))
                .px(px(11.))
                .py(px(2.))
                .rounded(px(5.))
                .text_size(px(12.5))
                .whitespace_nowrap()
                .text_color(rgb(if on { 0xffffff } else { theme::TEXT_2 }))
                .when(on, |d| d.bg(rgb(theme::PRESSED)))
                .when(!on, |d| d.hover(|s| s.text_color(rgb(theme::TEXT))))
                .on_click(move |_, window, cx| pick(value, window, cx))
                .child(label)
        }))
}

pub fn toggle(id: impl Into<ElementId>, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .w(px(34.))
        .h(px(20.))
        .p(px(2.))
        .rounded(px(10.))
        .flex()
        .when(on, |d| d.justify_end().bg(rgb(0xededed)))
        .when(!on, |d| d.bg(rgb(theme::EDGE)))
        .child(div().size(px(16.)).rounded(px(8.)).bg(rgb(if on { 0x0a0a0a } else { 0xa1a1a1 })))
}

/// A program or service name. With translation on, the other language follows in grey.
pub fn name_label(name: &SharedString, translate: bool) -> Div {
    let translated = translate.then(|| i18n::program_name(name)).flatten().map(SharedString::from).filter(|t| t != name);
    let (first, second) = match translated {
        None => (name.clone(), None),
        Some(chinese) if i18n::is_chinese() => (chinese, Some(name.clone())),
        Some(chinese) => (name.clone(), Some(chinese)),
    };
    div()
        .flex()
        .items_center()
        .min_w_0()
        // The first name matters more, so the second gives way when there is little room.
        .child(div().flex_none().max_w_full().truncate().child(first))
        .children(second.map(|s| div().ml(px(9.)).min_w_0().truncate().text_size(px(12.)).text_color(rgb(theme::TEXT_3)).child(s)))
}

/// A number on a heat-mapped tile. The colour grows with the share of `max`.
pub fn heat_cell(value: f32, max: f32, color: u32, text: (String, &'static str)) -> Div {
    let cell = div().m(px(1.)).h(px(31.)).px(px(11.)).rounded(px(5.)).flex().items_center().justify_end().text_size(px(12.5)).font_features(theme::tabular());
    if text.0 == "0" || value <= 0.0 {
        return cell.text_color(rgb(0x4d4d4d)).child("0");
    }
    let share = (value / max).powf(0.72).min(1.0);
    let ink = if share > 0.3 { 0xffffff } else { 0xc4c4c4 };
    cell.bg(theme::alpha(color, share * 0.7))
        .text_color(rgb(ink))
        .child(text.0)
        .child(div().ml(px(3.)).text_size(px(11.5)).text_color(theme::alpha(ink, 0.62)).child(text.1))
}

/// Position of a scroll bar thumb that is being dragged, measured from the top of the thumb.
pub type ThumbDrag = Rc<Cell<Option<Pixels>>>;

/// A thin scroll bar on top of a list.
pub fn scrollbar(handle: ScrollHandle, drag: ThumbDrag) -> impl IntoElement {
    const WIDTH: Pixels = px(10.);
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let view = handle.bounds().size.height;
            let content = view + handle.max_offset().y;
            if view <= px(0.) || content <= view + px(1.) {
                return;
            }
            let track = bounds.size.height;
            let thumb = (track * (view / content)).max(px(32.));
            let room = track - thumb;
            let top = bounds.top() + room * (-handle.offset().y / (content - view));
            let area = Bounds::new(point(bounds.right() - WIDTH, top), size(WIDTH, thumb));
            let hovered = area.contains(&window.mouse_position()) || drag.get().is_some();
            let shape = Bounds::new(point(bounds.right() - px(6.), top + px(2.)), size(px(4.), thumb - px(4.)));
            window.paint_quad(fill(shape, rgb(if hovered { 0x6a6a6a } else { 0x3a3a3a })).corner_radii(px(2.)));

            window.on_mouse_event({
                let drag = drag.clone();
                move |event: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left && area.contains(&event.position) {
                        drag.set(Some(event.position.y - area.top()));
                        cx.stop_propagation();
                        window.refresh();
                    }
                }
            });
            window.on_mouse_event({
                let drag = drag.clone();
                move |_: &MouseUpEvent, phase, window, _| {
                    if phase == DispatchPhase::Capture && drag.take().is_some() {
                        window.refresh();
                    }
                }
            });
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _| {
                if let (DispatchPhase::Capture, Some(grip)) = (phase, drag.get()) {
                    let share = ((event.position.y - grip - bounds.top()) / room).clamp(0.0, 1.0);
                    handle.set_offset(point(handle.offset().x, -(content - view) * share));
                    window.refresh();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .bottom_0()
    .right_0()
    .w(WIDTH)
}

/// Text for the pointer to explain something.
pub struct Hint(SharedString);

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().pt(px(6.)).child(
            div()
                .max_w(px(320.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(7.))
                .bg(rgb(0x1a1a1a))
                .border_1()
                .border_color(rgb(0x333333))
                .font(theme::ui_font())
                .text_size(px(12.5))
                .line_height(px(18.))
                .text_color(rgb(theme::TEXT))
                .child(self.0.clone()),
        )
    }
}

pub fn hint(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Hint(text.clone())).into()
}

pub use super::chart::chart as chart_box;
