//! The process list: apps, background processes and Windows processes with their load.

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    ops::Range,
    sync::Arc,
};

use gpui::{prelude::*, *};

use super::{
    root::Root,
    series::Resource,
    widgets::{ThumbDrag, button, chart_box, heat_cell, hint, icon, name_label, program_icon, scrollbar, segmented},
};
use crate::{
    format,
    i18n::t,
    sys::{actions, exe::Exe, process::Kind, process::Process},
    theme,
};

pub const ROW: Pixels = px(33.);
pub const CELL: Pixels = px(116.);
/// Free rows at the end, so the floating actions never cover the last process.
const SPACE_BELOW: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub pid: u32,
    /// The whole app, not one process of it.
    pub whole: bool,
}

pub struct ProcessesPage {
    filter: Option<Kind>,
    pub sort: Sort,
    collapsed: HashSet<Kind>,
    pub expanded: HashSet<u32>,
    pub selected: Option<Selection>,
    rows: Vec<Row>,
    counts: [usize; 4],
    pub scroll: UniformListScrollHandle,
    drag: ThumbDrag,
}

impl Default for ProcessesPage {
    fn default() -> Self {
        Self {
            filter: None,
            sort: Sort { column: Column::Cpu, descending: true },
            collapsed: Default::default(),
            expanded: Default::default(),
            selected: None,
            rows: Vec::new(),
            counts: [0; 4],
            scroll: UniformListScrollHandle::new(),
            drag: Default::default(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Sort {
    pub column: Column,
    pub descending: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
}

impl Sort {
    /// A second click on the same column turns the order around.
    pub fn click(&mut self, column: Column) {
        let descending = if self.column == column { !self.descending } else { column != Column::Name };
        *self = Self { column, descending };
    }

    pub fn compare(&self, a: &ProcessRow, b: &ProcessRow) -> Ordering {
        // Compare what is on screen. Differences that nobody can see must not make rows jump.
        let tenths = |v: f32| (v * 10.0).round() as i64;
        let order = match self.column {
            Column::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            Column::Cpu => tenths(a.load.cpu).cmp(&tenths(b.load.cpu)),
            Column::Memory => (a.load.memory >> 20).cmp(&(b.load.memory >> 20)),
            Column::Disk => tenths(a.load.disk / 1048576.0).cmp(&tenths(b.load.disk / 1048576.0)),
            Column::Network => tenths(a.load.network.unwrap_or(0.0) / 125_000.0).cmp(&tenths(b.load.network.unwrap_or(0.0) / 125_000.0)),
            Column::Gpu => tenths(a.load.gpu).cmp(&tenths(b.load.gpu)),
        };
        let order = if self.descending { order.reverse() } else { order };
        order.then_with(|| a.name.cmp(&b.name)).then_with(|| a.pid.cmp(&b.pid))
    }
}

#[derive(Clone, Copy, Default)]
pub struct Load {
    pub cpu: f32,
    pub memory: u64,
    pub disk: f32,
    pub network: Option<f32>,
    pub gpu: f32,
}

impl Load {
    pub fn of<'a>(processes: impl IntoIterator<Item = &'a Process>) -> Self {
        processes.into_iter().fold(Self::default(), |sum, p| Self {
            cpu: sum.cpu + p.cpu,
            memory: sum.memory + p.memory,
            disk: sum.disk + p.disk,
            network: p.network.map(|n| n + sum.network.unwrap_or(0.0)),
            gpu: (sum.gpu + p.gpu).min(100.0),
        })
    }
}

#[derive(Clone)]
pub enum Row {
    Group { kind: Kind, count: usize, open: bool },
    Process(ProcessRow),
    Space,
}

#[derive(Clone)]
pub struct ProcessRow {
    pub pid: u32,
    /// Stands for the app and carries its sum.
    pub whole: bool,
    pub name: SharedString,
    pub exe: Option<Arc<Exe>>,
    pub count: usize,
    pub open: bool,
    pub load: Load,
    pub suspended: bool,
    pub efficiency: bool,
}

impl ProcessRow {
    pub fn selection(&self) -> Selection {
        Selection { pid: self.pid, whole: self.whole }
    }

    fn app(root: &Process, members: &[&Process], open: bool) -> Self {
        Self {
            pid: root.pid,
            whole: true,
            name: root.name.clone().into(),
            exe: root.exe.clone(),
            count: members.len(),
            open: open && members.len() > 1,
            load: Load::of(members.iter().copied()),
            suspended: members.iter().all(|p| p.suspended),
            efficiency: members.iter().any(|p| p.efficiency),
        }
    }

    fn member(process: &Process) -> Self {
        let title = process.windows.first().map(|w| SharedString::from(w.title.clone()));
        Self {
            pid: process.pid,
            whole: false,
            name: title.or_else(|| role(process).map(Into::into)).unwrap_or_else(|| process.name.clone().into()),
            exe: None,
            count: 1,
            open: false,
            load: Load::of([process]),
            suspended: process.suspended,
            efficiency: process.efficiency,
        }
    }
}

/// What one of the many processes of a Chromium based app does. Its command line tells.
fn role(process: &Process) -> Option<&'static str> {
    let line = actions::command_line(process.pid)?;
    let value = |key: &str| line.split_once(key).map(|(_, rest)| rest.split([' ', '"']).next().unwrap_or(""));
    let role = match value("--type=")? {
        "gpu-process" => "GPU process",
        "renderer" if line.contains("--extension-process") => "Extension",
        "renderer" => "Page",
        "crashpad-handler" => "Crash handler",
        "utility" => match value("--utility-sub-type=")?.split('.').next()? {
            "network" => "Network service",
            "audio" => "Audio service",
            "storage" => "Storage service",
            "video_capture" => "Video capture service",
            "node" => "Node service",
            _ => "Utility service",
        },
        _ => return None,
    };
    Some(t(role))
}

/// Rows for some processes: one per app, followed by its members when it is open.
pub fn app_rows<'a>(processes: impl Iterator<Item = &'a Process>, sort: Sort, expanded: &HashSet<u32>) -> Vec<(Kind, ProcessRow, Vec<ProcessRow>)> {
    let mut apps: HashMap<u32, Vec<&Process>> = HashMap::new();
    processes.for_each(|p| apps.entry(p.root).or_default().push(p));
    let mut rows: Vec<_> = apps
        .into_iter()
        .filter_map(|(pid, members)| {
            let root = members.iter().find(|p| p.pid == pid).or(members.first())?;
            let app = ProcessRow::app(root, &members, expanded.contains(&pid));
            let mut children = Vec::new();
            if app.open {
                children.extend(members.iter().map(|p| ProcessRow::member(p)));
                children.sort_by(|a, b| sort.compare(a, b));
            }
            Some((root.kind, app, children))
        })
        .collect();
    rows.sort_by(|a, b| sort.compare(&a.1, &b.1));
    rows
}

impl Root {
    pub fn build_processes(&mut self) {
        let page = &mut self.processes;
        let processes = &self.snapshot.processes;
        page.expanded.retain(|pid| processes.iter().any(|p| p.pid == *pid));
        if page.selected.is_some_and(|s| !processes.iter().any(|p| if s.whole { p.root == s.pid } else { p.pid == s.pid })) {
            page.selected = None;
        }
        let of = |kind| processes.iter().filter(|p| p.kind == kind).count();
        page.counts = [processes.len(), of(Kind::App), of(Kind::Background), of(Kind::Windows)];

        let mut apps = app_rows(processes.iter(), page.sort, &page.expanded);
        page.rows.clear();
        for kind in [Kind::App, Kind::Background, Kind::Windows] {
            if page.filter.is_some_and(|f| f != kind) {
                continue;
            }
            let group: Vec<_> = apps.extract_if(.., |a| a.0 == kind).collect();
            if group.is_empty() {
                continue;
            }
            let open = !page.collapsed.contains(&kind);
            page.rows.push(Row::Group { kind, count: group.len(), open });
            if open {
                for (_, app, children) in group {
                    page.rows.push(Row::Process(app));
                    page.rows.extend(children.into_iter().map(Row::Process));
                }
            }
        }
        page.rows.extend((0..SPACE_BELOW).map(|_| Row::Space));
    }

    pub fn step_processes(&mut self, step: isize) {
        let page = &mut self.processes;
        let rows: Vec<_> = page.rows.iter().enumerate().filter_map(|(i, r)| if let Row::Process(r) = r { Some((i, r.selection())) } else { None }).collect();
        let current = rows.iter().position(|(_, s)| Some(*s) == page.selected);
        let next = current.map_or(0, |i| (i as isize + step).clamp(0, rows.len() as isize - 1) as usize);
        if let Some((index, selection)) = rows.get(next) {
            page.selected = Some(*selection);
            page.scroll.scroll_to_item(*index, ScrollStrategy::Nearest);
        }
    }

    /// Shows a process on this page, whatever filter or closed group hides it now.
    pub fn select_process(&mut self, selection: Selection) {
        let page = &mut self.processes;
        page.filter = None;
        page.collapsed.clear();
        if !selection.whole
            && let Some(process) = self.snapshot.processes.iter().find(|p| p.pid == selection.pid)
        {
            page.expanded.insert(process.root);
        }
        page.selected = Some(selection);
        self.build_processes();
        let page = &self.processes;
        if let Some(index) = page.rows.iter().position(|r| matches!(r, Row::Process(r) if r.selection() == selection)) {
            page.scroll.scroll_to_item(index, ScrollStrategy::Center);
        }
    }

    pub fn processes_tools(&self, cx: &mut Context<Self>) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let [all, apps, background, windows] = self.processes.counts;
        let filter = self.processes.filter;
        let option = |value, label: &'static str, count: usize| (value, if value == filter { format!("{} {count}", t(label)) } else { t(label).to_owned() }.into());
        let options = vec![
            option(None, "All", all),
            option(Some(Kind::App), "Apps", apps),
            option(Some(Kind::Background), "Background", background),
            option(Some(Kind::Windows), "Windows", windows),
        ];
        let pick = cx.listener(|this, filter: &Option<Kind>, _, cx| {
            this.processes.filter = *filter;
            this.build_processes();
            this.processes.scroll.scroll_to_item(0, ScrollStrategy::Top);
            cx.notify();
        });
        let left = segmented("filter", options, filter, move |value, window, cx| pick(&value, window, cx)).into_any_element();
        let run = button("run", "plus", t("Run new task")).on_click(cx.listener(|this, _, window, cx| this.open_run_dialog(window, cx))).into_any_element();
        (vec![left], vec![self.translate_button(cx).into_any_element(), run])
    }

    /// The switch that adds a translation beside every name. Every page with names has it.
    pub fn translate_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let on = self.settings.translate_names;
        button("translate", "languages", t("Translate names"))
            .when(on, |d| d.bg(theme::alpha(theme::CPU, 0.18)).border_color(theme::alpha(theme::CPU, 0.55)).text_color(rgb(0xcfe4ff)))
            .tooltip(hint(t("Shows Windows names in both languages. Key: T")))
            .on_click(cx.listener(move |this, _, _, cx| this.set_translate(!on, cx)))
    }

    pub fn processes_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = &self.processes;
        let list = uniform_list(
            "processes",
            page.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let rows: Vec<_> = this.processes.rows[range].to_vec();
                rows.into_iter().map(|row| this.process_list_row(row, cx)).collect::<Vec<_>>()
            }),
        )
        .size_full()
        .track_scroll(&page.scroll);
        let handle = page.scroll.0.borrow().base_handle.clone();
        let sort = cx.listener(|this, column: &Column, _, cx| {
            this.processes.sort.click(*column);
            this.build_processes();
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

    fn process_list_row(&self, row: Row, cx: &mut Context<Self>) -> AnyElement {
        match row {
            Row::Space => div().h(ROW).into_any_element(),
            Row::Group { kind, count, open } => {
                let title = match kind {
                    Kind::App => "Apps",
                    Kind::Background => "Background processes",
                    Kind::Windows => "Windows processes",
                };
                div()
                    .id(title)
                    .w_full()
                    .h(ROW)
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pt(px(3.))
                    .pl(px(20.))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let collapsed = &mut this.processes.collapsed;
                        if !collapsed.remove(&kind) {
                            collapsed.insert(kind);
                        }
                        this.build_processes();
                        cx.notify();
                    }))
                    .child(icon(if open { "chevron-down" } else { "chevron-right" }, 13., theme::TEXT_3))
                    .child(t(title))
                    .child(div().font_weight(FontWeight::NORMAL).text_color(rgb(theme::TEXT_3)).child(count.to_string()))
                    .into_any_element()
            }
            Row::Process(row) => {
                let selected = self.processes.selected == Some(row.selection());
                self.process_row(&row, selected, cx).into_any_element()
            }
        }
    }

    /// One line with name, icon and heat-mapped load. The user list draws its processes the same way.
    pub fn process_row(&self, row: &ProcessRow, selected: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let (selection, pid, has_children) = (row.selection(), row.pid, row.whole && row.count > 1);
        let chevron = match has_children {
            true => div()
                .id("toggle")
                .flex_none()
                .size(px(21.))
                .m(px(-4.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .hover(|s| s.bg(rgb(theme::PRESSED)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_expanded(pid, cx);
                    cx.stop_propagation();
                }))
                .child(icon(if row.open { "chevron-down" } else { "chevron-right" }, 13., theme::TEXT_3))
                .into_any_element(),
            false => div().w(px(13.)).flex_none().into_any_element(),
        };
        let name = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(10.))
            .pr(px(10.))
            .when(row.whole, |d| d.pl(px(4.)).child(chevron).child(program_icon(row.exe.as_ref(), &row.name, 22.)))
            .when(!row.whole, |d| {
                let line = div().absolute().left(px(47.)).top_0().bottom_0().w(px(1.)).bg(rgb(theme::EDGE));
                d.pl(px(59.)).text_color(rgb(theme::TEXT_2)).child(line)
            })
            .child(name_label(&row.name, self.settings.translate_names))
            .when(has_children, |d| d.child(div().ml(px(-3.)).flex_none().text_size(px(12.)).text_color(rgb(theme::TEXT_3)).child(row.count.to_string())))
            .when(row.efficiency, |d| d.child(icon("leaf", 13., 0x4cc38a)))
            .when(row.suspended, |d| d.child(icon("pause", 12., theme::TEXT_3)));
        div()
            .id(("process", (row.pid as usize) << 1 | row.whole as usize))
            .w_full()
            .h(ROW)
            .relative()
            .flex()
            .items_center()
            .pl(px(14.))
            .pr(px(12.))
            .when(!selected, |d| d.hover(|s| s.bg(rgb(0x111111))))
            .when(selected, |d| {
                d.child(div().absolute().top_0().bottom_0().left(px(8.)).right(px(8.)).rounded(px(7.)).bg(rgb(0x1f1f1f)).border_1().border_color(rgb(0x3a3a3a)))
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.set_selection(selection);
                if event.click_count() == 2 {
                    this.activate(window, cx);
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.set_selection(selection);
                    this.open_process_menu(event.position, window, cx);
                }),
            )
            .child(name)
            .children(self.load_cells(&row.load))
    }

    pub fn load_cells(&self, load: &Load) -> [Div; 5] {
        let total = self.snapshot.machine.memory.total.max(1) as f32;
        let one = |value: f32| if value < 0.05 { "0".into() } else { format!("{value:.1}") };
        let network = match load.network {
            Some(rate) => heat_cell(rate * 8e-6, 4.5, theme::NETWORK, format::bit_rate(rate)),
            None => div().m(px(1.)).h(px(31.)).px(px(11.)).flex().items_center().justify_end().text_color(rgb(0x4d4d4d)).child("–"),
        };
        [
            heat_cell(load.cpu, 24.0, theme::CPU, (one(load.cpu), "%")),
            heat_cell(load.memory as f32, total * 0.11, theme::MEMORY, format::bytes(load.memory)),
            heat_cell(load.disk / 1048576.0, 5.0, theme::DISK, format::disk_rate(load.disk)),
            network,
            heat_cell(load.gpu, 42.0, theme::GPU, (one(load.gpu), "%")),
        ]
        .map(|cell| cell.w(CELL - px(2.)).flex_none())
    }

    /// Column heads with the total of the PC and its last minute.
    pub fn load_header(&self, sort: Sort, on_sort: impl Fn(&Column, &mut Window, &mut App) + 'static) -> AnyElement {
        let m = &self.snapshot.machine;
        let on_sort = std::rc::Rc::new(on_sort);
        let disk: f32 = m.disks.iter().map(|d| d.read + d.write).sum();
        let network: f32 = m.networks.iter().map(|n| n.sent + n.received).sum();
        let gpu = m.gpus.iter().map(|g| g.load).fold(0.0, f32::max);
        let ((disk, disk_unit), (network, network_unit)) = (format::disk_rate(disk), format::bit_rate(network));
        let room = |resource, least: f32| (self.series.peak(resource, 60.0) * 1.5).max(least);
        let gpu_index = m.gpus.iter().position(|g| g.load == gpu).unwrap_or(0);
        let memory_total = format!("{} {}", t("of"), format::bytes_text(m.memory.total).replace(".0", ""));
        let used = format!("{:.1}", m.memory.used as f64 / (1u64 << 30) as f64);
        let estimate = (!actions::is_elevated()).then_some("Estimate: Windows gives exact disk numbers per process to administrators only.");
        let locked = (!actions::is_elevated()).then_some("Windows shows network use per process to administrators only. You can restart as administrator in Settings.");
        let columns = [
            (Column::Cpu, "CPU", format!("{:.0}", m.cpu), "%".to_owned(), theme::CPU, Resource::Cpu, 100.0, None),
            (Column::Memory, "Memory", used, memory_total, theme::MEMORY, Resource::Memory, 100.0, None),
            (Column::Disk, "Disk", disk, disk_unit.into(), theme::DISK, Resource::DiskTotal, room(Resource::DiskTotal, 4e6), estimate),
            (Column::Network, "Network", network, network_unit.into(), theme::NETWORK, Resource::NetworkTotal, room(Resource::NetworkTotal, 1e5), locked),
            (Column::Gpu, "GPU", format!("{gpu:.0}"), "%".to_owned(), theme::GPU, Resource::Gpu(gpu_index), 100.0, None),
        ];
        let arrow = |column| (sort.column == column).then(|| icon(if sort.descending { "arrow-down" } else { "arrow-up" }, 12., 0xffffff));
        let pick = on_sort.clone();
        div()
            .flex()
            .flex_none()
            .h(px(98.))
            .pl(px(14.))
            .pr(px(12.))
            .border_b_1()
            .border_color(rgb(theme::LINE))
            .child(
                div().id("sort-name").flex_1().min_w_0().flex().items_end().pl(px(41.)).pb(px(10.)).on_click(move |_, window, cx| pick(&Column::Name, window, cx)).child(
                    div().flex().items_center().gap(px(5.)).text_size(px(12.)).line_height(px(17.)).text_color(rgb(theme::TEXT_2)).child(t("Name")).children(arrow(Column::Name)),
                ),
            )
            .children(columns.map(|(column, title, value, unit, color, resource, max, note)| {
                let pick = on_sort.clone();
                let points = self.series.points(resource, 60.0, max);
                div()
                    .id(title)
                    .w(CELL)
                    .flex_none()
                    .flex()
                    .flex_col()
                    .pt(px(8.))
                    .px(px(4.))
                    .on_click(move |_, window, cx| pick(&column, window, cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .px(px(8.))
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(rgb(theme::TEXT_2))
                            .child(t(title))
                            .children(arrow(column))
                            .children(note.map(|note| div().id("note").child(icon("info", 11., theme::TEXT_3)).tooltip(hint(t(note))))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(3.))
                            .px(px(8.))
                            .text_size(px(20.))
                            .line_height(px(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .child(value)
                            .child(div().text_size(px(12.5)).font_weight(FontWeight::NORMAL).text_color(rgb(theme::TEXT_2)).child(unit)),
                    )
                    .child(chart_box(points, color, 1.5).w_full().h(px(38.)).mt_auto())
            }))
            .into_any_element()
    }
}
