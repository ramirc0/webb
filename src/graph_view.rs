use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext as _, BorderStyle, Bounds, ContentMask, Context, Corners, Edges, EventEmitter,
    Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, PathBuilder, PinchEvent, Pixels, Point, Render, ScrollDelta,
    ScrollEvent, SharedString, StatefulInteractiveElement, Styled, Task, TextAlign, TextRun,
    Window, canvas, div, font, point, px, quad, rgb, size, transparent_black,
};
use gpui_component::{ActiveTheme as _, h_flex, v_flex};
use hubble::{Layout, Physics, Point as WorldPoint, Promoter, PromoterGraph, Rgb};

use crate::UI_FONT;
use crate::camera::Camera;

const BACKGROUND: u32 = 0x1A1A2E;
const SELECTION_RING: u32 = 0xFF5C8A;
const SELECTION_RING_PX: f32 = 2.0;
const SELECTED_CONTACT_WIDTH: f64 = 2.0;
const THINNEST_LINE_PX: f64 = 0.3;
/// Keeps a selection visible when the fitted zoom shrinks every contact to the 0.3 px floor.
const THINNEST_SELECTED_LINE_PX: f64 = 1.5;
const SMALLEST_RADIUS_PX: f64 = 0.5;
const LABEL_SIZE: f64 = 14.0;
const LABEL_HIDDEN_BELOW_PX: f64 = 7.0;
const LABEL_MAX_PX: f64 = 30.0;
const LABEL_GAP: f64 = 3.0;
/// Label sizes snap to this step, so frames of a smooth zoom reuse gpui's shaped text.
const LABEL_SIZE_STEP_PX: f64 = 0.5;
/// Most labels drawn in one frame, as in Scoria. Beyond it, shaping dominates the frame.
const MAX_LABELS: usize = 400;
const HIT_SLOP_PX: f64 = 4.0;
const CLICK_SLOP_PX: f32 = 3.0;
const TOOLTIP_DELAY: Duration = Duration::from_millis(300);
const TOOLTIP_OFFSET_PX: f32 = 14.0;
const ZOOM_PER_NOTCH: f64 = 1.1;
const PIXELS_PER_NOTCH: f64 = 50.0;
/// Linux reports 3 lines per wheel notch, and Windows its system setting, 3 by default.
#[cfg(not(target_os = "macos"))]
const LINES_PER_NOTCH: f64 = 3.0;
#[cfg(target_os = "macos")]
const LINES_PER_NOTCH: f64 = 1.0;
const STABILIZATION_BATCH: usize = 50;
/// The interval between live physics steps, one 60 Hz frame.
const FRAME: Duration = Duration::from_millis(16);
/// vis-network runs a second tick in a frame when the first took under 40 % of the frame.
const SECOND_TICK_BUDGET: Duration = Duration::from_micros(6_600);

/// Tells the panels around the graph that something they show has changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GraphEvent {
    /// Stabilization progress moved, started or ended.
    Progress,
    /// Live physics turned on or off.
    Live,
}

/// What the pointer is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Promoter(usize),
    Contact(usize),
}

/// A pointer drag in progress.
enum Gesture {
    Pan {
        start: Point<Pixels>,
        last: Point<Pixels>,
    },
    Move {
        promoter: usize,
        grip: WorldPoint,
    },
}

/// A graph and the parts of its drawing that stay fixed while it is shown.
struct Drawing {
    graph: Arc<PromoterGraph>,
    labels: Vec<SharedString>,
    promoter_colors: Vec<Rgb>,
    contact_colors: Vec<Rgb>,
}

impl Drawing {
    fn new(graph: Arc<PromoterGraph>) -> Self {
        Drawing {
            labels: graph
                .promoters
                .iter()
                .map(|promoter| promoter.accession.clone().into())
                .collect(),
            promoter_colors: graph.promoters.iter().map(Promoter::color).collect(),
            contact_colors: graph
                .contacts
                .iter()
                .map(|contact| graph.contact_color(contact))
                .collect(),
            graph,
        }
    }
}

/// The interactive canvas of one promoter graph.
pub(crate) struct GraphView {
    drawing: Option<Rc<Drawing>>,
    /// Shared with the background simulation once stabilization ends.
    layout: Option<Arc<Mutex<Layout>>>,
    /// The promoter positions last read from the layout, for painting and hit testing.
    positions: Vec<WorldPoint>,
    simulating: bool,
    physics: Physics,
    physics_live: bool,
    progress: Option<f64>,
    camera: Camera,
    viewport: Rc<Cell<Bounds<Pixels>>>,
    fit_pending: bool,
    selected: Option<usize>,
    gesture: Option<Gesture>,
    hovered: Option<Target>,
    tooltip: Option<(Target, Point<Pixels>)>,
    pointer: Point<Pixels>,
    tooltip_timer: Option<Task<()>>,
    stabilization: Option<Task<()>>,
    simulation: Option<Task<()>>,
}

impl GraphView {
    pub(crate) fn new(_cx: &mut Context<Self>) -> Self {
        GraphView {
            drawing: None,
            layout: None,
            positions: Vec::new(),
            simulating: false,
            physics: Physics::PROMOTER_DEFAULTS,
            physics_live: false,
            progress: None,
            camera: Camera::default(),
            viewport: Rc::default(),
            fit_pending: false,
            selected: None,
            gesture: None,
            hovered: None,
            tooltip: None,
            pointer: Point::default(),
            tooltip_timer: None,
            stabilization: None,
            simulation: None,
        }
    }

    /// Replaces the graph and stabilizes it in the background, then fits it.
    pub(crate) fn show(
        &mut self,
        graph: Arc<PromoterGraph>,
        physics: Physics,
        cx: &mut Context<Self>,
    ) {
        let mut layout = Layout::new(&graph, physics);
        self.drawing = Some(Rc::new(Drawing::new(graph)));
        self.layout = None;
        self.positions.clear();
        self.simulation = None;
        self.simulating = false;
        self.physics = physics;
        self.physics_live = false;
        self.progress = Some(0.0);
        self.selected = None;
        self.gesture = None;
        self.forget_hover();
        cx.emit(GraphEvent::Progress);
        cx.emit(GraphEvent::Live);
        self.stabilization = Some(cx.spawn(async move |this, cx| {
            loop {
                let (stabilized, finished) = cx
                    .background_spawn(async move {
                        let finished = layout.stabilize(STABILIZATION_BATCH);
                        (layout, finished)
                    })
                    .await;
                layout = stabilized;
                let progress = layout.progress();
                let shown = this.update(cx, |view, cx| {
                    view.progress = Some(progress);
                    cx.emit(GraphEvent::Progress);
                    cx.notify();
                });
                if finished || shown.is_err() {
                    break;
                }
            }
            this.update(cx, |view, cx| {
                layout.set_physics(view.physics);
                view.positions = layout.positions().to_vec();
                view.layout = Some(Arc::new(Mutex::new(layout)));
                view.progress = None;
                view.fit_pending = true;
                cx.emit(GraphEvent::Progress);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Stabilization progress from 0 to 1, while it runs.
    pub(crate) fn progress(&self) -> Option<f64> {
        self.progress
    }

    pub(crate) fn is_live(&self) -> bool {
        self.physics_live
    }

    /// Turns live physics on or off. Turning it on wakes the simulation.
    pub(crate) fn set_live(&mut self, live: bool, cx: &mut Context<Self>) {
        self.physics_live = live && self.layout.is_some();
        if self.physics_live {
            self.with_layout(Layout::restart);
            self.simulate(cx);
        }
        cx.emit(GraphEvent::Live);
        cx.notify();
    }

    /// Applies new physics and turns live physics on, so the change shows.
    pub(crate) fn set_physics(&mut self, physics: Physics, cx: &mut Context<Self>) {
        self.physics = physics;
        if self.layout.is_some() {
            self.with_layout(|layout| layout.set_physics(physics));
            self.physics_live = true;
            self.simulate(cx);
        }
        cx.emit(GraphEvent::Live);
        cx.notify();
    }

    pub(crate) fn fit(&mut self, cx: &mut Context<Self>) {
        self.fit_pending = true;
        cx.notify();
    }

    fn with_layout(&self, change: impl FnOnce(&mut Layout)) {
        if let Some(layout) = &self.layout {
            change(&mut layout.lock().unwrap_or_else(PoisonError::into_inner));
        }
    }

    /// Steps live physics on the background executor until the layout is stable or physics
    /// turns off, and repaints after each step. The UI thread only paints.
    fn simulate(&mut self, cx: &mut Context<Self>) {
        let Some(layout) = self.layout.clone() else {
            return;
        };
        if self.simulating || !self.physics_live {
            return;
        }
        self.simulating = true;
        self.simulation = Some(cx.spawn(async move |this, cx| {
            loop {
                let started = Instant::now();
                let stepping = layout.clone();
                let (positions, stable) = cx
                    .background_spawn(async move {
                        let mut layout = stepping.lock().unwrap_or_else(PoisonError::into_inner);
                        let started = Instant::now();
                        layout.tick();
                        if started.elapsed() < SECOND_TICK_BUDGET {
                            layout.tick();
                        }
                        (layout.positions().to_vec(), layout.is_stable())
                    })
                    .await;
                let live = this
                    .update(cx, |view, cx| {
                        view.positions = positions;
                        cx.notify();
                        view.physics_live
                    })
                    .unwrap_or(false);
                if stable || !live {
                    this.update(cx, |view, _| view.simulating = false).ok();
                    break;
                }
                // Sleep only for what is left of the frame, so steps keep pace with the display.
                let rest = FRAME.saturating_sub(started.elapsed());
                cx.background_executor().timer(rest).await;
            }
        }));
    }

    fn apply_pending_fit(&mut self, window: &mut Window) {
        if !self.fit_pending {
            return;
        }
        let viewport = self.viewport.get();
        if viewport.size.width <= px(0.0) || viewport.size.height <= px(0.0) {
            window.request_animation_frame();
            return;
        }
        let Some(drawing) = &self.drawing else {
            return;
        };
        let mut min = WorldPoint {
            x: f64::INFINITY,
            y: f64::INFINITY,
        };
        let mut max = WorldPoint {
            x: f64::NEG_INFINITY,
            y: f64::NEG_INFINITY,
        };
        for (promoter, at) in drawing.graph.promoters.iter().zip(&self.positions) {
            min.x = min.x.min(at.x - promoter.radius);
            min.y = min.y.min(at.y - promoter.radius);
            max.x = max.x.max(at.x + promoter.radius);
            max.y = max.y.max(at.y + promoter.radius);
        }
        if min.x.is_finite() {
            self.camera = Camera::fitting(min, max, viewport);
        }
        self.fit_pending = false;
    }

    fn target_at(&self, position: Point<Pixels>) -> Option<Target> {
        let viewport = self.viewport.get();
        if !viewport.contains(&position) {
            return None;
        }
        let drawing = self.drawing.as_ref()?;
        // Positions arrive only when stabilization ends.
        self.layout.as_ref()?;
        let positions = &self.positions;
        let world = self.camera.to_world(position, viewport);
        let slop = HIT_SLOP_PX / self.camera.zoom;
        let promoter = drawing
            .graph
            .promoters
            .iter()
            .zip(positions)
            .rposition(|(promoter, at)| distance(world, *at) <= promoter.radius + slop)
            .map(Target::Promoter);
        promoter.or_else(|| {
            drawing
                .graph
                .contacts
                .iter()
                .enumerate()
                .map(|(index, contact)| {
                    (
                        index,
                        segment_distance(world, positions[contact.a], positions[contact.b]),
                    )
                })
                .filter(|(_, gap)| *gap <= slop)
                .min_by(|left, right| left.1.total_cmp(&right.1))
                .map(|(index, _)| Target::Contact(index))
        })
    }

    fn press(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.forget_hover();
        let viewport = self.viewport.get();
        if !viewport.contains(&event.position) {
            return;
        }
        let grabbed = match self.target_at(event.position) {
            Some(Target::Promoter(promoter)) => {
                let at = self.positions[promoter];
                let pointer = self.camera.to_world(event.position, viewport);
                Some((
                    promoter,
                    WorldPoint {
                        x: at.x - pointer.x,
                        y: at.y - pointer.y,
                    },
                ))
            }
            _ => None,
        };
        self.gesture = Some(match grabbed {
            Some((promoter, grip)) => {
                self.selected = Some(promoter);
                Gesture::Move { promoter, grip }
            }
            None => Gesture::Pan {
                start: event.position,
                last: event.position,
            },
        });
        cx.notify();
    }

    fn pointer_moved(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.pointer = event.position;
        if !event.dragging() {
            self.hover(event.position, cx);
            return;
        }
        let viewport = self.viewport.get();
        match self.gesture.as_mut() {
            Some(Gesture::Pan { last, .. }) => {
                let delta = event.position - *last;
                *last = event.position;
                self.camera.pan(delta);
            }
            Some(Gesture::Move { promoter, grip }) => {
                let pointer = self.camera.to_world(event.position, viewport);
                let to = WorldPoint {
                    x: pointer.x + grip.x,
                    y: pointer.y + grip.y,
                };
                let promoter = *promoter;
                self.positions[promoter] = to;
                self.with_layout(|layout| layout.drag(promoter, to));
                self.simulate(cx);
            }
            None => return,
        }
        cx.notify();
    }

    fn lift(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        match self.gesture.take() {
            Some(Gesture::Move { .. }) => {
                self.with_layout(Layout::release);
                self.simulate(cx);
            }
            Some(Gesture::Pan { start, last }) => {
                let moved = last - start;
                if moved.x.abs() < px(CLICK_SLOP_PX) && moved.y.abs() < px(CLICK_SLOP_PX) {
                    self.selected = None;
                }
            }
            None => return,
        }
        cx.notify();
    }

    fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let notches = wheel_notches(event.delta);
        if notches != 0.0 {
            self.zoom(event.position, ZOOM_PER_NOTCH.powf(notches), cx);
        }
    }

    fn pinch(&mut self, event: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom(event.position, 1.0 + f64::from(event.delta), cx);
    }

    fn zoom(&mut self, position: Point<Pixels>, factor: f64, cx: &mut Context<Self>) {
        self.camera
            .zoom_about(position, factor, self.viewport.get());
        self.forget_hover();
        self.hover(position, cx);
        cx.notify();
    }

    /// Starts the tooltip delay when the pointer reaches a new promoter or contact.
    fn hover(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let target = self.target_at(position);
        if target == self.hovered {
            return;
        }
        self.hovered = target;
        self.tooltip = None;
        self.tooltip_timer = target.map(|target| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(TOOLTIP_DELAY).await;
                this.update(cx, |view, cx| {
                    if view.hovered == Some(target) && view.gesture.is_none() {
                        view.tooltip = Some((target, view.pointer));
                        cx.notify();
                    }
                })
                .ok();
            })
        });
        cx.notify();
    }

    fn forget_hover(&mut self) {
        self.hovered = None;
        self.tooltip = None;
        self.tooltip_timer = None;
    }

    fn frame(&self) -> Option<Frame> {
        let drawing = self.drawing.as_ref()?;
        self.layout.as_ref()?;
        Some(Frame {
            drawing: drawing.clone(),
            positions: self.positions.clone(),
            camera: self.camera,
            selected: self.selected,
        })
    }

    fn tooltip_card(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let (target, at) = self.tooltip?;
        let drawing = self.drawing.as_ref()?;
        let viewport = self.viewport.get();
        let theme = cx.theme();
        let mono = theme.mono_font_family.clone();
        let body = match target {
            Target::Promoter(index) => {
                promoter_card(&drawing.graph.promoters[index], mono).into_any_element()
            }
            Target::Contact(index) => contact_card(&drawing.graph, index, mono).into_any_element(),
        };
        let offset = px(TOOLTIP_OFFSET_PX);
        let local = at - viewport.origin;
        let card = div()
            .absolute()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .text_xs()
            .shadow_md()
            .child(body);
        let card = if local.x > viewport.size.width / 2.0 {
            card.right(viewport.size.width - local.x + offset)
        } else {
            card.left(local.x + offset)
        };
        let card = if local.y > viewport.size.height / 2.0 {
            card.bottom(viewport.size.height - local.y + offset)
        } else {
            card.top(local.y + offset)
        };
        Some(card)
    }
}

impl EventEmitter<GraphEvent> for GraphView {}

impl Render for GraphView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.apply_pending_fit(window);
        let viewport = self.viewport.clone();
        let frame = self.frame();
        let muted = cx.theme().muted_foreground;
        div()
            .id("graph")
            .relative()
            .size_full()
            .bg(rgb(BACKGROUND))
            .child(
                canvas(
                    move |bounds, _, _| viewport.set(bounds),
                    move |bounds, (), window, cx| {
                        if let Some(frame) = frame {
                            frame.paint(bounds, window, cx);
                        }
                    },
                )
                .size_full(),
            )
            .children(self.progress.map(|progress| {
                h_flex()
                    .absolute()
                    .size_full()
                    .top_0()
                    .left_0()
                    .justify_center()
                    .items_center()
                    .text_color(muted)
                    .child(format!("Laying out the graph… {:.0} %", 100.0 * progress))
            }))
            .children(self.tooltip_card(cx))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_move(cx.listener(Self::pointer_moved))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::lift))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::lift))
            .on_scroll(cx.listener(Self::scroll))
            .on_pinch(cx.listener(Self::pinch))
            .on_hover(cx.listener(|view, hovered: &bool, _, cx| {
                if !hovered {
                    view.forget_hover();
                    cx.notify();
                }
            }))
    }
}

/// One frame's snapshot of what to paint.
struct Frame {
    drawing: Rc<Drawing>,
    positions: Vec<WorldPoint>,
    camera: Camera,
    selected: Option<usize>,
}

impl Frame {
    fn paint(&self, viewport: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        window.with_content_mask(Some(ContentMask { bounds: viewport }), |window| {
            let screen: Vec<Point<Pixels>> = self
                .positions
                .iter()
                .map(|at| self.camera.to_screen(*at, viewport))
                .collect();
            self.paint_contacts(&screen, viewport, window);
            self.paint_promoters(&screen, viewport, window);
            self.paint_labels(&screen, viewport, window, cx);
        });
    }

    /// Strokes contacts in one path per color, then the selected promoter's contacts on top.
    fn paint_contacts(
        &self,
        screen: &[Point<Pixels>],
        viewport: Bounds<Pixels>,
        window: &mut Window,
    ) {
        let graph = &self.drawing.graph;
        let colored = graph.contacts.iter().zip(&self.drawing.contact_colors);
        let mut paths: BTreeMap<(bool, u32), PathBuilder> = BTreeMap::new();
        for (contact, color) in colored {
            if !may_cross(screen[contact.a], screen[contact.b], viewport) {
                continue;
            }
            let selected = self
                .selected
                .is_some_and(|promoter| promoter == contact.a || promoter == contact.b);
            let width = contact_width_px(selected, self.camera.zoom);
            let path = paths
                .entry((selected, color.0))
                .or_insert_with(|| PathBuilder::stroke(px(width as f32)));
            path.move_to(screen[contact.a]);
            path.line_to(screen[contact.b]);
        }
        for ((_, color), path) in paths {
            if let Ok(path) = path.build() {
                window.paint_path(path, hsla(Rgb(color)));
            }
        }
    }

    fn paint_promoters(
        &self,
        screen: &[Point<Pixels>],
        viewport: Bounds<Pixels>,
        window: &mut Window,
    ) {
        let promoters = &self.drawing.graph.promoters;
        for (index, (promoter, center)) in promoters.iter().zip(screen).enumerate() {
            let radius = px((promoter.radius * self.camera.zoom).max(SMALLEST_RADIUS_PX) as f32);
            let bounds = Bounds::new(
                point(center.x - radius, center.y - radius),
                size(radius * 2.0, radius * 2.0),
            );
            if !bounds.intersects(&viewport) {
                continue;
            }
            let (ring, ring_color) = if self.selected == Some(index) {
                (px(SELECTION_RING_PX), hsla(Rgb(SELECTION_RING)))
            } else {
                (px(0.0), transparent_black())
            };
            window.paint_quad(quad(
                bounds,
                Corners::all(radius),
                hsla(self.drawing.promoter_colors[index]),
                Edges::all(ring),
                ring_color,
                BorderStyle::Solid,
            ));
        }
    }

    /// Labels scale with zoom up to 30 px, fade out from 8 to 7 px, and are hidden below.
    fn paint_labels(
        &self,
        screen: &[Point<Pixels>],
        viewport: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let on_screen = LABEL_SIZE * self.camera.zoom;
        let Some(size) = label_font_px(self.camera.zoom) else {
            return;
        };
        let font_size = px(size as f32);
        let line_height = font_size * 1.2;
        let color = Hsla {
            a: (on_screen - LABEL_HIDDEN_BELOW_PX).min(1.0) as f32,
            ..gpui::white()
        };
        let label_font = font(UI_FONT);
        let promoters = &self.drawing.graph.promoters;
        let mut drawn = 0;
        for ((promoter, center), text) in promoters.iter().zip(screen).zip(&self.drawing.labels) {
            if drawn == MAX_LABELS {
                break;
            }
            let top = center.y + px(((promoter.radius + LABEL_GAP) * self.camera.zoom) as f32);
            let reach = font_size * 10.0;
            let visible = top < viewport.bottom()
                && top + line_height > viewport.top()
                && center.x + reach > viewport.left()
                && center.x - reach < viewport.right();
            if !visible {
                continue;
            }
            let run = TextRun {
                len: text.len(),
                font: label_font.clone(),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window
                .text_system()
                .shape_line(text.clone(), font_size, &[run], None);
            let origin = point(center.x - line.width / 2.0, top);
            let _ = line.paint(origin, line_height, TextAlign::Left, None, window, cx);
            drawn += 1;
        }
    }
}

fn promoter_card(promoter: &Promoter, mono: SharedString) -> impl IntoElement {
    let types: Vec<String> = promoter.types.iter().map(ToString::to_string).collect();
    let header = ["Gene", "Id", "RPKM sense", "RPKM antisense", "TPM"].map(str::to_owned);
    let rows: Vec<[String; 5]> = promoter
        .genes
        .iter()
        .map(|gene| {
            [
                gene.name.clone(),
                gene.id.clone(),
                measurement(gene.rpkm_sense),
                measurement(gene.rpkm_antisense),
                measurement(gene.tpm),
            ]
        })
        .collect();
    let mut widths = header.each_ref().map(|cell| cell.chars().count());
    for row in &rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let line = |cells: &[String; 5]| {
        cells
            .iter()
            .zip(widths)
            .map(|(cell, width)| format!("{cell:<width$}"))
            .collect::<Vec<_>>()
            .join("  ")
            .trim_end()
            .to_owned()
    };
    v_flex()
        .gap_0p5()
        .child(
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(promoter.accession.clone()),
        )
        .child(format!("Types: {}", types.join(", ")))
        .child(format!("Degree: {}", promoter.degree))
        .child(
            v_flex()
                .mt_1()
                .font_family(mono)
                .whitespace_nowrap()
                .child(line(&header))
                .children(rows.iter().map(line)),
        )
}

fn contact_card(graph: &PromoterGraph, index: usize, mono: SharedString) -> impl IntoElement {
    let contact = graph.contacts[index];
    let end = |promoter: &Promoter| {
        let names: Vec<&str> = promoter
            .genes
            .iter()
            .map(|gene| gene.name.as_str())
            .collect();
        format!("{}  {}", promoter.accession, names.join(", "))
    };
    v_flex()
        .font_family(mono)
        .whitespace_nowrap()
        .child(end(&graph.promoters[contact.a]))
        .child(end(&graph.promoters[contact.b]))
}

/// The label size on screen for a zoom, or `None` when labels are hidden.
fn label_font_px(zoom: f64) -> Option<f64> {
    let on_screen = LABEL_SIZE * zoom;
    let snapped = (on_screen / LABEL_SIZE_STEP_PX).round() * LABEL_SIZE_STEP_PX;
    (on_screen >= LABEL_HIDDEN_BELOW_PX).then(|| snapped.min(LABEL_MAX_PX))
}

/// Whether a segment's bounding box meets the viewport. Contacts outside it are not
/// tessellated, which matters when zoomed in and most of them are off screen.
fn may_cross(start: Point<Pixels>, end: Point<Pixels>, viewport: Bounds<Pixels>) -> bool {
    start.x.max(end.x) >= viewport.left()
        && start.x.min(end.x) <= viewport.right()
        && start.y.max(end.y) >= viewport.top()
        && start.y.min(end.y) <= viewport.bottom()
}

/// Screen width of a contact: 1 world unit, or 2 when selected, with a floor in pixels.
fn contact_width_px(selected: bool, zoom: f64) -> f64 {
    if selected {
        (SELECTED_CONTACT_WIDTH * zoom).max(THINNEST_SELECTED_LINE_PX)
    } else {
        zoom.max(THINNEST_LINE_PX)
    }
}

/// Wheel notches in a scroll event. Smooth scrolling counts in fractions of a notch.
fn wheel_notches(delta: ScrollDelta) -> f64 {
    match delta {
        ScrollDelta::Lines(lines) => f64::from(lines.y) / LINES_PER_NOTCH,
        ScrollDelta::Pixels(pixels) => f64::from(pixels.y) / PIXELS_PER_NOTCH,
    }
}

/// A value in its shortest exact form, or `NA` when missing.
fn measurement(value: Option<f64>) -> String {
    value.map_or_else(|| "NA".to_owned(), |value| value.to_string())
}

fn hsla(color: Rgb) -> Hsla {
    rgb(color.0).into()
}

fn distance(a: WorldPoint, b: WorldPoint) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn segment_distance(point: WorldPoint, start: WorldPoint, end: WorldPoint) -> f64 {
    let (dx, dy) = (end.x - start.x, end.y - start.y);
    let length_squared = dx * dx + dy * dy;
    let along = if length_squared == 0.0 {
        0.0
    } else {
        (((point.x - start.x) * dx + (point.y - start.y) * dy) / length_squared).clamp(0.0, 1.0)
    };
    distance(
        point,
        WorldPoint {
            x: start.x + along * dx,
            y: start.y + along * dy,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use hubble::GeneTable;

    #[test]
    fn contacts_off_screen_are_skipped() {
        let viewport = Bounds::new(point(px(0.0), px(0.0)), size(px(100.0), px(100.0)));
        let at = |x: f32, y: f32| point(px(x), px(y));
        assert!(!may_cross(at(200.0, 10.0), at(300.0, 90.0), viewport));
        assert!(!may_cross(at(-50.0, -5.0), at(150.0, -1.0), viewport));
        assert!(may_cross(at(-50.0, 50.0), at(150.0, 50.0), viewport));
        assert!(may_cross(at(10.0, 10.0), at(20.0, 20.0), viewport));
    }

    #[test]
    fn nearby_zooms_share_a_label_size() {
        // gpui caches shaped text by size, so a smooth zoom must not shape every frame anew.
        assert_eq!(label_font_px(0.50), label_font_px(0.51));
        assert_eq!(label_font_px(0.2), None);
        // Labels under 7 px were hard to read on the laptop, so they stay hidden.
        assert_eq!(label_font_px(6.0 / LABEL_SIZE), None);
        assert_eq!(label_font_px(7.5 / LABEL_SIZE), Some(7.5));
        assert_eq!(label_font_px(5.0), Some(LABEL_MAX_PX));
    }

    #[test]
    fn selected_contacts_stay_visibly_thicker_when_zoomed_out() {
        let zoom = 0.047;
        assert!(contact_width_px(true, zoom) >= 3.0 * contact_width_px(false, zoom));
    }

    #[test]
    fn one_wheel_notch_is_one_zoom_step() {
        let notch = ScrollDelta::Lines(point(0.0, LINES_PER_NOTCH as f32));
        assert_eq!(wheel_notches(notch), 1.0);
    }

    fn two_promoters() -> Arc<PromoterGraph> {
        let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
                    RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
                    EH38E1\tEH38E2\t\t\t\t\t\t\t\t\t\t\n";
        Arc::new(PromoterGraph::parse(text, &GeneTable::default()).unwrap())
    }

    #[gpui::test]
    fn live_physics_moves_promoters_without_rendering(cx: &mut gpui::TestAppContext) {
        let view = cx.new(GraphView::new);
        view.update(cx, |view, cx| {
            view.show(two_promoters(), Physics::PROMOTER_DEFAULTS, cx)
        });
        cx.run_until_parked();
        let partner = view.update(cx, |view, cx| {
            view.set_live(true, cx);
            let far = WorldPoint { x: 2000.0, y: 0.0 };
            view.with_layout(|layout| layout.drag(0, far));
            view.with_layout(Layout::release);
            view.simulate(cx);
            view.positions[1]
        });
        for _ in 0..50 {
            cx.executor().advance_clock(FRAME);
            cx.run_until_parked();
        }
        let moved = view.read_with(cx, |view, _| view.positions[1]);
        assert!(moved.x > partner.x + 50.0, "{partner:?} -> {moved:?}");
    }

    #[gpui::test]
    fn hovering_during_layout_finds_nothing(cx: &mut gpui::TestAppContext) {
        let view = cx.new(GraphView::new);
        let target = view.update(cx, |view, cx| {
            view.show(two_promoters(), Physics::PROMOTER_DEFAULTS, cx);
            let viewport = Bounds::new(point(px(0.0), px(0.0)), size(px(800.0), px(600.0)));
            view.viewport.set(viewport);
            view.target_at(viewport.center())
        });
        assert_eq!(target, None);
    }

    #[gpui::test]
    fn the_tooltip_returns_after_a_zoom_under_a_still_pointer(cx: &mut gpui::TestAppContext) {
        let view = cx.new(GraphView::new);
        view.update(cx, |view, cx| {
            view.show(two_promoters(), Physics::PROMOTER_DEFAULTS, cx)
        });
        cx.run_until_parked();
        let at = view.update(cx, |view, cx| {
            let viewport = Bounds::new(point(px(0.0), px(0.0)), size(px(800.0), px(600.0)));
            view.viewport.set(viewport);
            let at = view.camera.to_screen(view.positions[0], viewport);
            view.pointer = at;
            view.hover(at, cx);
            at
        });
        cx.executor().advance_clock(TOOLTIP_DELAY);
        cx.run_until_parked();
        assert!(view.read_with(cx, |view, _| view.tooltip.is_some()));
        view.update(cx, |view, cx| view.zoom(at, 1.1, cx));
        cx.executor().advance_clock(TOOLTIP_DELAY);
        cx.run_until_parked();
        assert!(view.read_with(cx, |view, _| view.tooltip.is_some()));
    }

    #[test]
    fn missing_measurements_print_na() {
        assert_eq!(measurement(None), "NA");
        assert_eq!(measurement(Some(0.0)), "0");
        assert_eq!(measurement(Some(0.81846)), "0.81846");
    }

    #[test]
    fn segment_distance_clamps_to_the_ends() {
        let start = WorldPoint { x: 0.0, y: 0.0 };
        let end = WorldPoint { x: 10.0, y: 0.0 };
        assert_eq!(
            segment_distance(WorldPoint { x: 5.0, y: 3.0 }, start, end),
            3.0
        );
        assert_eq!(
            segment_distance(WorldPoint { x: 13.0, y: 4.0 }, start, end),
            5.0
        );
    }
}
