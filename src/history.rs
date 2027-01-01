//! Remembers the last few minutes of readings and draws them as line graphs.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk4::cairo;
use gtk4::gdk::RGBA;
use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, DrawingArea, EventControllerMotion, Grid, Label, Orientation, Window};

use crate::monitor::format_bytes;
use crate::settings::Settings;

/// How far back the graphs go.
const SPAN: Duration = Duration::from_secs(5 * 60);

/// A longer wait than this between two readings leaves a gap in the line.
const LONGEST_STEP: Duration = Duration::from_secs(10);

pub struct Sample {
    pub at: Instant,
    pub cpu: f32,
    pub memory: u64,
    /// None if no sensor could be read.
    pub celsius: Option<f32>,
}

#[derive(Default)]
pub struct History {
    samples: VecDeque<Sample>,
    memory_total: u64,
    /// The temperature sensor's name when it isn't the CPU's.
    other_sensor: Option<String>,
}

impl History {
    pub fn add(&mut self, sample: Sample, memory_total: u64, other_sensor: Option<String>) {
        // A different sensor's readings can't share a line with the old ones.
        if sample.celsius.is_some() && other_sensor != self.other_sensor {
            for old in &mut self.samples {
                old.celsius = None;
            }
            self.other_sensor = other_sensor;
        }
        self.memory_total = memory_total;

        let now = sample.at;
        self.samples.push_back(sample);
        while self
            .samples
            .front()
            .is_some_and(|oldest| now.duration_since(oldest.at) > SPAN)
        {
            self.samples.pop_front();
        }
    }

    fn age(&self, sample: &Sample) -> Duration {
        self.samples
            .back()
            .map(|newest| newest.at.duration_since(sample.at))
            .unwrap_or_default()
    }

    /// How far across the graph a reading goes, from 0 (oldest) to 1 (now).
    fn across(&self, sample: &Sample) -> f64 {
        1.0 - self.age(sample).as_secs_f64() / SPAN.as_secs_f64()
    }

    /// The reading closest to a place on the graph.
    fn nearest(&self, across: f64) -> Option<&Sample> {
        self.samples.iter().min_by(|a, b| {
            let distance = |sample| (self.across(sample) - across).abs();
            distance(a).total_cmp(&distance(b))
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Metric {
    Cpu,
    Memory,
    Temperature,
}

impl Metric {
    fn value(self, sample: &Sample) -> Option<f64> {
        match self {
            Metric::Cpu => Some(sample.cpu.into()),
            Metric::Memory => Some(sample.memory as f64),
            Metric::Temperature => sample.celsius.map(f64::from),
        }
    }

    fn highest(self, history: &History) -> Option<f64> {
        history
            .samples
            .iter()
            .filter_map(|sample| self.value(sample))
            .reduce(f64::max)
    }

    /// The bottom and top of the graph.
    fn range(self, history: &History) -> (f64, f64) {
        match self {
            Metric::Cpu => (0.0, 100.0),
            Metric::Memory => (0.0, history.memory_total.max(1) as f64),
            Metric::Temperature => (0.0, self.highest(history).unwrap_or(0.0).max(100.0)),
        }
    }

    fn title(self, history: &History) -> String {
        match (self, &history.other_sensor) {
            (Metric::Cpu, _) => "CPU".to_string(),
            (Metric::Memory, _) => "Memory".to_string(),
            (Metric::Temperature, None) => "Temperature".to_string(),
            (Metric::Temperature, Some(name)) => format!("Temperature ({name})"),
        }
    }

    fn show(self, value: f64) -> String {
        match self {
            Metric::Cpu => format!("{value:.1}%"),
            Metric::Memory => format_bytes(value as u64),
            Metric::Temperature => format!("{value:.1} °C"),
        }
    }

    /// Like `show`, but shorter where the scale is in whole numbers.
    fn show_on_scale(self, value: f64) -> String {
        match self {
            Metric::Cpu => format!("{value:.0}%"),
            Metric::Memory if value == 0.0 => "0".to_string(),
            Metric::Memory => self.show(value),
            Metric::Temperature => format!("{value:.0} °C"),
        }
    }
}

struct Graph {
    metric: Metric,
    title: Label,
    reading: Label,
    top: Label,
    bottom: Label,
    area: DrawingArea,
}

pub struct HistoryView {
    pub window: Window,
    history: Rc<RefCell<History>>,
    /// Where the mouse pointer is on the graphs, from 0 (oldest) to 1 (now).
    pointer: Rc<Cell<Option<f64>>>,
    graphs: Vec<Graph>,
}

impl HistoryView {
    pub fn new(history: Rc<RefCell<History>>, settings: Rc<RefCell<Settings>>) -> Rc<Self> {
        let window = Window::builder()
            .title("Ward's System Monitor — History")
            .default_width(560)
            .default_height(520)
            .build();

        let grid = Grid::builder()
            .row_spacing(4)
            .column_spacing(8)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(14)
            .margin_end(14)
            .build();

        let pointer = Rc::new(Cell::new(None));
        let mut graphs = Vec::new();
        for (i, metric) in [Metric::Cpu, Metric::Memory, Metric::Temperature]
            .into_iter()
            .enumerate()
        {
            let title = Label::new(None);
            title.set_halign(Align::Start);
            title.set_hexpand(true);
            title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            title.set_xalign(0.0);
            let reading = Label::new(None);
            let header = GtkBox::new(Orientation::Horizontal, 12);
            if i > 0 {
                header.set_margin_top(10);
            }
            header.append(&title);
            header.append(&reading);

            let top = small_label(Align::End);
            let bottom = small_label(Align::End);
            bottom.set_vexpand(true);
            bottom.set_valign(Align::End);
            let scale = GtkBox::new(Orientation::Vertical, 0);
            scale.append(&top);
            scale.append(&bottom);

            let area = DrawingArea::new();
            area.set_hexpand(true);
            area.set_vexpand(true);
            area.set_content_height(70);
            {
                let history = Rc::clone(&history);
                let settings = Rc::clone(&settings);
                let pointer = Rc::clone(&pointer);
                area.set_draw_func(move |_, cr, width, height| {
                    let color = RGBA::parse(&settings.borrow().fg_color).unwrap_or(RGBA::BLACK);
                    let size = (f64::from(width), f64::from(height));
                    // A failed drawing is tried again at the next reading.
                    let _ = draw(cr, size, metric, &history.borrow(), &color, pointer.get());
                });
            }

            let row = i as i32 * 2;
            grid.attach(&header, 0, row, 2, 1);
            grid.attach(&scale, 0, row + 1, 1, 1);
            grid.attach(&area, 1, row + 1, 1, 1);
            graphs.push(Graph { metric, title, reading, top, bottom, area });
        }

        let oldest = small_label(Align::Start);
        oldest.set_text("5 min ago");
        oldest.set_hexpand(true);
        let now = small_label(Align::End);
        now.set_text("Now");
        let times = GtkBox::new(Orientation::Horizontal, 0);
        times.append(&oldest);
        times.append(&now);
        grid.attach(&times, 1, graphs.len() as i32 * 2, 1, 1);

        window.set_child(Some(&grid));

        let view = Rc::new(Self { window, history, pointer, graphs });
        for graph in &view.graphs {
            let motion = EventControllerMotion::new();
            let area = graph.area.downgrade();
            let weak = Rc::downgrade(&view);
            let point = move |x: f64| {
                if let (Some(area), Some(view)) = (area.upgrade(), weak.upgrade()) {
                    view.pointer.set(Some(x / f64::from(area.width().max(1))));
                    view.update();
                }
            };
            motion.connect_enter({
                let point = point.clone();
                move |_, x, _| point(x)
            });
            motion.connect_motion(move |_, x, _| point(x));
            let weak = Rc::downgrade(&view);
            motion.connect_leave(move |_| {
                if let Some(view) = weak.upgrade() {
                    view.pointer.set(None);
                    view.update();
                }
            });
            graph.area.add_controller(motion);
        }
        view.update();
        view
    }

    /// Shows the newest readings, or the ones under the mouse pointer.
    pub fn update(&self) {
        let history = self.history.borrow();
        let pointed = self.pointer.get().and_then(|across| history.nearest(across));

        for graph in &self.graphs {
            let metric = graph.metric;
            let show = |sample| match metric.value(sample) {
                Some(value) => metric.show(value),
                None => "N/A".to_string(),
            };
            let reading = match (pointed, history.samples.back()) {
                (Some(sample), _) => {
                    format!("{}, {}", show(sample), describe_age(history.age(sample)))
                }
                (None, Some(newest)) => match metric.highest(&history) {
                    Some(highest) => {
                        format!("{} now, highest {}", show(newest), metric.show(highest))
                    }
                    None => "N/A".to_string(),
                },
                (None, None) => "Starting...".to_string(),
            };

            let (low, high) = metric.range(&history);
            graph.title.set_text(&metric.title(&history));
            graph.reading.set_text(&reading);
            graph.top.set_text(&metric.show_on_scale(high));
            graph.bottom.set_text(&metric.show_on_scale(low));
            graph.area.queue_draw();
        }
    }
}

fn small_label(align: Align) -> Label {
    let label = Label::new(None);
    label.set_halign(align);
    label.add_css_class("proc-desc");
    label
}

fn describe_age(age: Duration) -> String {
    let seconds = age.as_secs_f64().round() as u64;
    match (seconds / 60, seconds % 60) {
        (0, 0) => "now".to_string(),
        (0, s) => format!("{s} sec ago"),
        (m, 0) => format!("{m} min ago"),
        (m, s) => format!("{m} min {s} sec ago"),
    }
}

fn draw(
    cr: &cairo::Context,
    (width, height): (f64, f64),
    metric: Metric,
    history: &History,
    color: &RGBA,
    pointer: Option<f64>,
) -> Result<(), cairo::Error> {
    let ink = |opacity: f64| {
        cr.set_source_rgba(
            color.red().into(),
            color.green().into(),
            color.blue().into(),
            opacity,
        );
    };

    ink(0.2);
    cr.set_line_width(1.0);
    for y in [0.5, (height / 2.0).floor() + 0.5, height - 0.5] {
        cr.move_to(0.0, y);
        cr.line_to(width, y);
    }
    cr.stroke()?;

    // Leave room for the line's own thickness at the top, bottom and right.
    const EDGE: f64 = 2.0;
    let (low, high) = metric.range(history);
    let x_of = |sample: &Sample| history.across(sample) * (width - EDGE);
    let y_of = |value: f64| {
        let up = ((value - low) / (high - low)).clamp(0.0, 1.0);
        height - EDGE - up * (height - 2.0 * EDGE)
    };

    for line in unbroken_lines(history, metric) {
        let trace = || {
            for &(sample, value) in &line {
                cr.line_to(x_of(sample), y_of(value));
            }
        };
        if let (Some((first, _)), Some((last, _))) = (line.first(), line.last()) {
            trace();
            cr.line_to(x_of(last), height);
            cr.line_to(x_of(first), height);
            cr.close_path();
            ink(0.12);
            cr.fill()?;
        }
        trace();
        ink(1.0);
        cr.set_line_width(2.0);
        cr.set_line_join(cairo::LineJoin::Round);
        cr.stroke()?;
    }

    if let Some(sample) = pointer.and_then(|across| history.nearest(across)) {
        let x = x_of(sample);
        ink(0.6);
        cr.set_line_width(1.0);
        cr.move_to(x.floor() + 0.5, 0.0);
        cr.line_to(x.floor() + 0.5, height);
        cr.stroke()?;
        if let Some(value) = metric.value(sample) {
            ink(1.0);
            cr.arc(x, y_of(value), 4.0, 0.0, std::f64::consts::TAU);
            cr.fill()?;
        }
    }
    Ok(())
}

/// Splits the readings wherever some are missing, so that the graph shows a
/// gap instead of a made-up line.
fn unbroken_lines(history: &History, metric: Metric) -> Vec<Vec<(&Sample, f64)>> {
    let mut lines: Vec<Vec<(&Sample, f64)>> = vec![Vec::new()];
    let mut previous: Option<Instant> = None;
    for sample in &history.samples {
        let late = previous.is_some_and(|at| sample.at.duration_since(at) > LONGEST_STEP);
        previous = Some(sample.at);
        let value = metric.value(sample);
        if late || value.is_none() {
            lines.push(Vec::new());
        }
        if let (Some(value), Some(line)) = (value, lines.last_mut()) {
            line.push((sample, value));
        }
    }
    lines.retain(|line| !line.is_empty());
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Readings at these seconds, each with its own temperature.
    fn history(readings: &[(u64, Option<f32>)]) -> History {
        let start = Instant::now();
        let mut history = History::default();
        for &(second, celsius) in readings {
            let at = start + Duration::from_secs(second);
            history.add(Sample { at, cpu: 1.0, memory: 1, celsius }, 2, None);
        }
        history
    }

    #[test]
    fn only_the_last_five_minutes_are_kept() {
        let readings: Vec<_> = (0..1000).map(|i| (i * 2, None)).collect();
        let history = history(&readings);
        assert_eq!(history.samples.len(), 151);
        assert_eq!(history.age(&history.samples[0]), SPAN);
        assert_eq!(history.across(&history.samples[0]), 0.0);
        assert_eq!(history.across(&history.samples[150]), 1.0);
    }

    #[test]
    fn missing_readings_leave_a_gap() {
        let t = Some(40.0);
        let history = history(&[(0, t), (2, t), (4, None), (6, t), (60, t), (62, t)]);
        let lengths = |metric| -> Vec<usize> {
            unbroken_lines(&history, metric).iter().map(Vec::len).collect()
        };
        assert_eq!(lengths(Metric::Temperature), [2, 1, 2]);
        assert_eq!(lengths(Metric::Cpu), [4, 2]);
    }

    #[test]
    fn a_new_sensor_starts_a_new_line() {
        let mut history = history(&[(0, Some(40.0)), (2, Some(41.0))]);
        let at = history.samples[1].at + Duration::from_secs(2);
        let sample = Sample { at, cpu: 1.0, memory: 1, celsius: Some(30.0) };
        history.add(sample, 2, Some("nvme".to_string()));
        assert_eq!(Metric::Temperature.highest(&history), Some(30.0));
        assert_eq!(Metric::Temperature.title(&history), "Temperature (nvme)");
    }

    #[test]
    fn ages_read_naturally() {
        let age = |seconds| describe_age(Duration::from_secs(seconds));
        assert_eq!(age(0), "now");
        assert_eq!(age(42), "42 sec ago");
        assert_eq!(age(120), "2 min ago");
        assert_eq!(age(130), "2 min 10 sec ago");
    }
}
