//! One big chart for the chosen resource, with everything Windows knows about it.

use std::{cell::Cell, rc::Rc};

use gpui::{prelude::*, *};

use super::{
    dialogs::Toast,
    root::Root,
    series::Resource,
    widgets::{button, chart_box, program_icon, segmented},
};
use crate::{
    format,
    i18n::{self, t},
    sys::machine::ENGINES,
    theme,
};

pub struct PerformancePage {
    pub resource: Resource,
    /// Seconds on the horizontal axis.
    range: f64,
    /// Pointer position over the big chart, from 0 on the left to 1 on the right.
    hover: Option<f32>,
    chart: Rc<Cell<Bounds<Pixels>>>,
}

impl Default for PerformancePage {
    fn default() -> Self {
        Self { resource: Resource::Cpu, range: 60.0, hover: None, chart: Default::default() }
    }
}

/// Everything one resource shows.
struct Sheet {
    resource: Resource,
    title: String,
    /// Under the title in the list.
    summary: String,
    /// Big number next to the title.
    value: String,
    model: String,
    color: u32,
    facts: Vec<(&'static str, String)>,
}

impl Root {
    fn sheets(&self) -> Vec<Sheet> {
        let m = &self.snapshot.machine;
        let h = &self.hardware;
        let yes_no = |value| t(if value { "Yes" } else { "No" }).to_owned();
        let ghz = |mhz: f32| format!("{:.2} GHz", mhz / 1000.0);
        let cache = |bytes: u64| format::bytes_text(bytes).replace(".0", "");
        let mut sheets = vec![
            Sheet {
                resource: Resource::Cpu,
                title: "CPU".into(),
                summary: format!("{}, {}", format::percent(m.cpu), ghz(m.cpu_mhz)),
                value: format::percent(m.cpu),
                model: h.cpu_name.clone(),
                color: theme::CPU,
                facts: vec![
                    ("Speed", ghz(m.cpu_mhz)),
                    ("Base speed", ghz(h.base_mhz)),
                    ("Cores", h.cores.to_string()),
                    ("Logical processors", h.logical.to_string()),
                    ("Processes", format::thousands(m.processes as u64)),
                    ("Threads", format::thousands(m.threads as u64)),
                    ("Handles", format::thousands(m.handles as u64)),
                    ("Up time", format::duration(m.uptime_secs)),
                    ("L1 cache", cache(h.cache[0])),
                    ("L2 cache", cache(h.cache[1])),
                    ("L3 cache", cache(h.cache[2])),
                    ("Virtualization", t(if h.virtualization { "On" } else { "Off" }).into()),
                ],
            },
            Sheet {
                resource: Resource::Memory,
                title: t("Memory").into(),
                summary: i18n::fill("{} of {}", &[&format!("{:.1}", m.memory.used as f64 / (1u64 << 30) as f64), &format::bytes_text(m.memory.total)]),
                value: format::percent(m.memory.percent()),
                model: [format::bytes_text(h.memory_installed).replace(".0", ""), h.memory_kind.into()].join(" "),
                color: theme::MEMORY,
                facts: vec![
                    ("In use", format::bytes_text(m.memory.used)),
                    ("Available", format::bytes_text(m.memory.available)),
                    ("Committed", i18n::fill("{} of {}", &[&format::bytes_text(m.memory.committed), &format::bytes_text(m.memory.commit_limit)])),
                    ("Cached", format::bytes_text(m.memory.cached)),
                    ("Paged pool", format::bytes_text(m.memory.paged_pool)),
                    ("Non-paged pool", format::bytes_text(m.memory.nonpaged_pool)),
                    ("Speed", if h.memory_mts > 0 { format!("{} MT/s", h.memory_mts) } else { "–".into() }),
                    ("Slots used", i18n::fill("{} of {}", &[&h.memory_slots.0.to_string(), &h.memory_slots.1.to_string()])),
                ],
            },
        ];
        for d in &m.disks {
            let rate = |r: f32| {
                let (value, unit) = format::disk_rate(r);
                format!("{value} {unit}")
            };
            let letters = if d.info.letters.is_empty() { String::new() } else { format!(" ({})", d.info.letters) };
            let kind = match d.info.solid_state {
                Some(true) => "SSD",
                Some(false) => t("Hard disk"),
                None => "",
            };
            sheets.push(Sheet {
                resource: Resource::Disk(d.info.number),
                title: format!("{} {}{letters}", t("Disk"), d.info.number),
                summary: format!("{}, {}", format::percent(d.active), rate(d.read + d.write)),
                value: format::percent(d.active),
                model: d.info.model.clone(),
                color: theme::DISK,
                facts: vec![
                    ("Read speed", rate(d.read)),
                    ("Write speed", rate(d.write)),
                    ("Response time", format!("{:.1} ms", d.response_ms)),
                    ("Capacity", format::disk_size(d.info.bytes)),
                    ("Type", [kind, d.info.bus].join(" ").trim().to_owned()),
                    ("System disk", yes_no(d.info.system)),
                    ("Page file", yes_no(d.info.page_file)),
                ],
            });
        }
        for (i, n) in m.networks.iter().enumerate() {
            let rate = |r: f32| {
                let (value, unit) = format::bit_rate(r);
                format!("{value} {unit}")
            };
            sheets.push(Sheet {
                resource: Resource::Network(i),
                title: n.info.name.clone(),
                summary: rate(n.received + n.sent),
                value: rate(n.received + n.sent),
                model: n.info.adapter.clone(),
                color: theme::NETWORK,
                facts: vec![
                    ("Receive", rate(n.received)),
                    ("Send", rate(n.sent)),
                    ("Link speed", rate(n.info.link_bits as f32 / 8.0).replace(".0", "")),
                    ("Connection", if n.info.wifi { "Wi-Fi".into() } else { t("Ethernet").to_owned() }),
                    ("IPv4 address", or_dash(&n.info.ipv4)),
                    ("IPv6 address", or_dash(&n.info.ipv6)),
                ],
            });
        }
        for (i, g) in m.gpus.iter().enumerate() {
            let heat = g.celsius.map(|c| format!("{c:.0} °C"));
            let used = |used: u64, total: u64| i18n::fill("{} of {}", &[&format::bytes_text(used), &format::bytes_text(total)]);
            sheets.push(Sheet {
                resource: Resource::Gpu(i),
                title: format!("GPU {i}"),
                summary: [Some(format::percent(g.load)), heat.clone()].into_iter().flatten().collect::<Vec<_>>().join(", "),
                value: format::percent(g.load),
                model: g.info.name.clone(),
                color: theme::GPU,
                facts: vec![
                    ("Own memory", used(g.dedicated, g.info.dedicated)),
                    ("Shared memory", used(g.shared, g.info.shared)),
                    ("Temperature", heat.unwrap_or("–".into())),
                    ("Driver version", or_dash(&g.info.driver)),
                ],
            });
        }
        sheets
    }

    pub fn step_performance(&mut self, step: isize) {
        let resources: Vec<_> = self.sheets().iter().map(|s| s.resource).collect();
        let current = resources.iter().position(|r| *r == self.performance.resource).unwrap_or(0);
        self.performance.resource = resources[(current as isize + step).clamp(0, resources.len() as isize - 1) as usize];
    }

    /// Text of the whole page for the clipboard.
    fn details_text(&self) -> String {
        let mut text = String::new();
        for sheet in self.sheets() {
            text += &format!("{} {}\r\n{}\r\n", sheet.title, sheet.value, sheet.model);
            sheet.facts.iter().for_each(|(name, value)| text += &format!("{}: {value}\r\n", t(name)));
            text += "\r\n";
        }
        text
    }

    pub fn performance_tools(&self, cx: &mut Context<Self>) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let copy = button("copy", "copy", t("Copy details")).on_click(cx.listener(|this, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(this.details_text()));
            this.show_toast(Toast::info(t("Details of all resources are on the clipboard")), cx);
        }));
        (Vec::new(), vec![copy.into_any_element()])
    }

    pub fn performance_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let sheets = self.sheets();
        // A disk or adapter can disappear.
        let index = sheets.iter().position(|s| s.resource == self.performance.resource).unwrap_or(0);
        self.performance.resource = sheets[index].resource;
        let list = div()
            .id("resources")
            .w(px(236.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(rgb(theme::LINE))
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .children(sheets.iter().enumerate().map(|(i, sheet)| self.resource_item(sheet, i == index, cx)));
        let detail = self.sheet(&sheets[index], cx);
        div().flex_1().min_h_0().flex().border_t_1().border_color(rgb(theme::LINE)).child(list).child(detail)
    }

    /// Highest value of the vertical axis, and its label.
    fn scale(&self, resource: Resource, range: f64) -> (f32, String) {
        match resource {
            Resource::Network(_) => rate_scale(self.series.peak(resource, range)),
            _ => (100.0, "100%".into()),
        }
    }

    fn resource_item(&self, sheet: &Sheet, on: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let resource = sheet.resource;
        let points = self.series.points(resource, 60.0, self.scale(resource, 60.0).0);
        div()
            .id(SharedString::from(format!("{resource:?}")))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .h(px(64.))
            .px(px(10.))
            .rounded(px(9.))
            .when(on, |d| d.bg(rgb(theme::HOVER)))
            .when(!on, |d| d.hover(|s| s.bg(rgb(0x121212))))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.performance.resource = resource;
                this.performance.hover = None;
                cx.notify();
            }))
            .child(mini_chart(points, sheet.color, 1.5).w(px(70.)).h(px(38.)).flex_none())
            .child(
                div()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(sheet.title.clone()))
                    .child(div().truncate().text_size(px(12.)).line_height(px(17.)).text_color(rgb(theme::TEXT_2)).child(sheet.summary.clone())),
            )
    }

    fn sheet(&self, sheet: &Sheet, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = &self.performance;
        let resource = sheet.resource;
        let options = vec![(60, t("1 min").into()), (300, t("5 min").into()), (3600, t("1 hour").into())];
        let pick = cx.listener(|this, range: &i32, _, cx| {
            this.performance.range = *range as f64;
            cx.notify();
        });
        let head = div()
            .flex()
            .items_end()
            .gap(px(12.))
            .mb(px(14.))
            .child(div().text_size(px(24.)).line_height(px(28.)).font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().child(format!("{} {}", sheet.title, sheet.value)))
            .child(div().flex_1().truncate().text_color(rgb(theme::TEXT_2)).pb(px(1.)).child(sheet.model.clone()))
            .child(segmented("range", options, page.range as i32, move |value, window, cx| pick(&value, window, cx)));
        let extra = match resource {
            Resource::Cpu => self.core_charts().into_any_element(),
            Resource::Memory => self.memory_bar().into_any_element(),
            Resource::Disk(_) => self.rate_chart(resource, sheet.color).into_any_element(),
            Resource::Gpu(index) => self.engine_charts(index).into_any_element(),
            _ => div().into_any_element(),
        };
        let facts = div().grid().grid_cols(4).mt(px(20.)).border_t_1().border_color(rgb(theme::LINE)).children(sheet.facts.iter().enumerate().map(|(i, (name, value))| {
            let last_line = i / 4 == (sheet.facts.len() - 1) / 4;
            div()
                .pt(px(11.))
                .pb(px(10.))
                .pr(px(10.))
                .min_w_0()
                .when(!last_line, |d| d.border_b_1().border_color(rgb(theme::LINE)))
                .child(div().text_size(px(12.5)).line_height(px(17.)).text_color(rgb(theme::TEXT_2)).child(t(name)))
                .child(div().truncate().text_size(px(16.)).font_weight(FontWeight::MEDIUM).font_features(theme::tabular()).child(value.clone()))
        }));
        div()
            .id("sheet")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .child(div().px(px(24.)).pt(px(18.)).pb(px(16.)).child(head).child(self.big_chart(sheet, cx)).child(extra).child(facts))
    }

    fn big_chart(&self, sheet: &Sheet, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        const PLOT: f32 = 278.0;
        let (resource, range) = (sheet.resource, self.performance.range);
        let (max, top) = self.scale(resource, range);
        let points = self.series.points(resource, range, max);
        let second = matches!(resource, Resource::Network(_)).then(|| self.series.second_points(resource, range, max));
        let (middle, bottom) = if max == 100.0 { ("50%".to_owned(), "0%".to_owned()) } else { (String::new(), "0".to_owned()) };
        let times = match range as u32 {
            60 => ["60 s ago", "30 s"],
            300 => ["5 min ago", "2.5 min"],
            _ => ["1 hour ago", "30 min"],
        };
        let line = |share: f32| div().absolute().left_0().right_0().top(relative(share)).h(px(1.)).bg(rgb(theme::LINE));
        let label = |text: String, y: f32| div().absolute().left_full().ml(px(10.)).top(px(y)).text_size(px(11.5)).line_height(px(12.)).whitespace_nowrap().text_color(rgb(theme::TEXT_3)).child(text);
        let bounds = self.performance.chart.clone();
        let crosshair = self.performance.hover.and_then(|x| self.crosshair(sheet, x, max, range));
        let plot = div()
            .id("plot")
            .relative()
            .h(px(PLOT))
            .children([0.0, 0.25, 0.5, 0.75, 1.0].map(line))
            .child(canvas(move |area, _, _| bounds.set(area), |_, _, _, _| {}).absolute().inset_0())
            .child(chart_box(points, sheet.color, 2.0).absolute().inset_0())
            .children(second.map(|points| chart_box(points, 0xf5d48b, 1.25).absolute().inset_0()))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let area = this.performance.chart.get();
                let x = (event.position.x - area.left()) / area.size.width;
                this.performance.hover = Some(x.clamp(0.0, 1.0));
                cx.notify();
            }))
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                if !inside {
                    this.performance.hover = None;
                    cx.notify();
                }
            }))
            .children([label(top, -6.0), label(middle, PLOT / 2.0 - 6.0), label(bottom, PLOT - 6.0)])
            .children(crosshair);
        let axis = div().flex().justify_between().mt(px(8.)).text_size(px(11.5)).line_height(px(14.)).text_color(rgb(theme::TEXT_3)).children([times[0], times[1], "Now"].map(|label| div().child(t(label))));
        let legend = matches!(resource, Resource::Network(_)).then(|| {
            let entry = |color: u32, label: &'static str| {
                div().flex().items_center().gap(px(7.)).child(div().w(px(14.)).h(px(2.)).rounded(px(1.)).bg(rgb(color))).child(t(label))
            };
            div().flex().gap(px(18.)).mt(px(12.)).text_size(px(12.5)).text_color(rgb(theme::TEXT_2)).child(entry(sheet.color, "Received and sent")).child(entry(0xf5d48b, "Sent"))
        });
        div().mr(px(56.)).child(plot).child(axis).children(legend)
    }

    /// A line at the pointer with the value and the heaviest programs of that moment.
    fn crosshair(&self, sheet: &Sheet, x: f32, max: f32, range: f64) -> Option<impl IntoElement + use<>> {
        let (age, value, second) = self.series.nearest(sheet.resource, (1.0 - x as f64) * range)?;
        if age > range {
            return None;
        }
        let at = 1.0 - (age / range) as f32;
        let rate = |r: f32| {
            let (value, unit) = format::bit_rate(r);
            format!("{value} {unit}")
        };
        let show = |value: f32| match sheet.resource {
            Resource::Network(_) => rate(value),
            _ => format::percent(value),
        };
        let when = match age.round() as u64 {
            0 => t("Now").to_owned(),
            s if s < 120 => i18n::fill("{} s ago", &[&s.to_string()]),
            s => i18n::fill("{} min ago", &[&(s / 60).to_string()]),
        };
        let line = |left: AnyElement, right: String| div().flex().items_center().gap(px(8.)).line_height(px(24.)).child(left).child(div().ml_auto().font_weight(FontWeight::MEDIUM).font_features(theme::tabular()).child(right));
        let programs = self.series.top_at(sheet.resource, age).into_iter().map(|(program, value)| {
            let text = match sheet.resource {
                Resource::Memory => format::bytes_text(value as u64),
                Resource::Disk(_) => {
                    let (value, unit) = format::disk_rate(value);
                    format!("{value} {unit}")
                }
                _ => format!("{value:.1}%"),
            };
            let name = i18n::shown_name(&program.name, self.settings.translate_names);
            line(div().flex().items_center().gap(px(8.)).min_w_0().child(program_icon(program.exe.as_ref(), &program.name, 17.)).child(div().truncate().child(name)).into_any_element(), text)
        });
        let sent = matches!(sheet.resource, Resource::Network(_)).then(|| line(div().text_color(rgb(theme::TEXT_2)).child(t("Sent")).into_any_element(), rate(second)));
        let tip = div()
            .absolute()
            .top(px(14.))
            // On the side with more room.
            .when(at > 0.5, |d| d.right(relative(1.0 - at)).mr(px(14.)))
            .when(at <= 0.5, |d| d.left(relative(at)).ml(px(14.)))
            .w(px(230.))
            .px(px(12.))
            .pt(px(9.))
            .pb(px(10.))
            .rounded(px(9.))
            .bg(rgb(0x1a1a1a))
            .border_1()
            .border_color(rgb(0x333333))
            .shadow(vec![BoxShadow::new(px(0.), px(12.), theme::alpha(0, 0.7)).blur_radius(px(30.))])
            .text_size(px(12.5))
            .child(line(div().text_color(rgb(theme::TEXT_2)).child(when).into_any_element(), show(value)))
            .children(sent)
            .children(programs);
        let dot = div().absolute().left(relative(at)).top(relative(1.0 - (value / max).clamp(0.0, 1.0))).ml(px(-7.)).mt(px(-7.)).size(px(14.)).rounded(px(7.)).bg(rgb(sheet.color)).border_2().border_color(rgb(theme::BG));
        Some(div().absolute().inset_0().child(div().absolute().left(relative(at)).top_0().bottom_0().w(px(1.)).bg(rgb(theme::TEXT_3))).child(dot).child(tip))
    }

    fn core_charts(&self) -> impl IntoElement + use<> {
        let cores = &self.snapshot.machine.cores;
        let columns = match cores.len() {
            n if n > 64 => 16,
            n if n > 32 => 12,
            n if n.is_multiple_of(8) => 8,
            n if n.is_multiple_of(6) => 6,
            n => n.clamp(1, 8),
        };
        section("Logical processors", columns as u16, cores.iter().enumerate().map(|(i, load)| (self.series.points(Resource::Core(i), 60.0, 100.0), theme::CPU, format::percent(*load))).collect())
    }

    fn engine_charts(&self, gpu: usize) -> impl IntoElement + use<> {
        let engines = self.snapshot.machine.gpus.get(gpu).map(|g| g.engines).unwrap_or_default();
        let charts = ENGINES.iter().enumerate().map(|(e, (_, name))| {
            let points = self.series.points(Resource::Engine(gpu, e), 60.0, 100.0);
            (points, theme::GPU, format!("{} {}", t(name), format::percent(engines[e])))
        });
        section("Engines", 4, charts.collect())
    }

    fn rate_chart(&self, resource: Resource, color: u32) -> impl IntoElement + use<> {
        let range = self.performance.range;
        let peak = self.series.second_peak(resource, range).max(1048576.0);
        let points = self.series.second_points(resource, range, peak * 1.1);
        let (value, unit) = format::disk_rate(peak);
        let title = div()
            .flex()
            .justify_between()
            .mt(px(20.))
            .mr(px(56.))
            .text_size(px(12.5))
            .text_color(rgb(theme::TEXT_2))
            .child(t("Read and write speed"))
            .child(format!("{} {value} {unit}", t("Highest")));
        div().child(title).child(mini_chart(points, color, 1.5).mt(px(8.)).mr(px(56.)).h(px(84.)))
    }

    /// Used, cached and free memory as one bar.
    fn memory_bar(&self) -> impl IntoElement + use<> {
        let m = &self.snapshot.machine.memory;
        let total = m.total.max(1) as f32;
        let cached = m.cached.min(m.available);
        let parts = [("In use", m.used, 0.8), ("Cached", cached, 0.3), ("Free", m.available - cached, 0.0)];
        let bar = div().flex().gap(px(2.)).h(px(28.)).mt(px(8.)).children(parts.map(|(_, bytes, ink)| {
            div().h_full().min_w(px(2.)).w(relative(bytes as f32 / total)).rounded(px(5.)).bg(if ink > 0.0 { theme::alpha(theme::MEMORY, ink) } else { rgb(theme::HOVER).into() })
        }));
        let legend = div().flex().gap(px(22.)).mt(px(8.)).text_size(px(12.5)).text_color(rgb(theme::TEXT_2)).children(parts.map(|(name, bytes, ink)| {
            let dot = div().size(px(9.)).rounded(px(3.)).bg(if ink > 0.0 { theme::alpha(theme::MEMORY, ink) } else { rgb(theme::PRESSED).into() });
            div().flex().items_center().gap(px(7.)).child(dot).child(t(name)).child(div().text_color(rgb(theme::TEXT)).child(format::bytes_text(bytes)))
        }));
        div().mt(px(20.)).child(div().text_size(px(12.5)).text_color(rgb(theme::TEXT_2)).child(t("How memory is used"))).child(bar).child(legend)
    }
}

fn or_dash(text: &str) -> String {
    if text.is_empty() { "–".into() } else { text.into() }
}

/// A round number of bits per second above the peak, so the axis does not jump with every sample.
fn rate_scale(peak: f32) -> (f32, String) {
    let bits = (peak * 8.0).max(1e5);
    let step = 10f32.powf(bits.log10().floor());
    let round = [1.0, 2.0, 5.0, 10.0].into_iter().map(|n| n * step).find(|top| *top >= bits * 1.05).unwrap_or(step * 20.0);
    let label = if round >= 1e9 { format!("{} Gbps", round / 1e9) } else if round >= 1e6 { format!("{} Mbps", round / 1e6) } else { format!("{} Kbps", round / 1e3) };
    (round / 8.0, label)
}

fn mini_chart(points: super::chart::Points, color: u32, width: f32) -> Div {
    div().rounded(px(6.)).bg(rgb(0x111111)).border_1().border_color(rgb(theme::LINE)).overflow_hidden().child(chart_box(points, color, width).size_full())
}

fn section(title: &'static str, columns: u16, charts: Vec<(super::chart::Points, u32, String)>) -> impl IntoElement {
    let charts = charts.into_iter().map(|(points, color, label)| {
        div().min_w_0().child(mini_chart(points, color, 1.25).h(px(44.))).child(div().text_size(px(12.)).line_height(px(19.)).text_color(rgb(theme::TEXT_2)).font_features(theme::tabular()).child(label))
    });
    div()
        .mt(px(20.))
        .child(div().text_size(px(12.5)).text_color(rgb(theme::TEXT_2)).child(t(title)))
        .child(div().grid().grid_cols(columns).gap(px(6.)).mt(px(8.)).children(charts))
}

#[cfg(test)]
mod tests {
    use super::rate_scale;

    #[test]
    fn round_axis() {
        assert_eq!(rate_scale(0.0).1, "200 Kbps");
        assert_eq!(rate_scale(3e6 / 8.0).1, "5 Mbps");
        assert_eq!(rate_scale(9.8e6 / 8.0).1, "20 Mbps");
    }
}
