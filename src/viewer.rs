use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    AppContext as _, Context, Entity, Hsla, InteractiveElement as _, IntoElement, ParentElement,
    PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _, Styled, Subscription,
    Task, Window, div, px, rgb, rgba,
};
use gpui_component::button::Button;
use gpui_component::progress::Progress;
use gpui_component::select::{Select, SelectEvent, SelectState};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::switch::Switch;
use gpui_component::tooltip::Tooltip;
use gpui_component::{ActiveTheme as _, IndexPath, Sizable as _, h_flex, v_flex};
use hubble::{Biotype, DataFolder, Physics, PromoterGraph, Rgb};

use crate::UI_FONT;
use crate::graph_view::GraphView;

type Picker = SelectState<Vec<SharedString>>;

/// One slider of the physics panel.
struct Parameter {
    label: &'static str,
    /// What the parameter does, shown in its (i) tooltip.
    description: &'static str,
    minimum: f32,
    maximum: f32,
    step: f32,
    decimals: usize,
    value: fn(&Physics) -> f64,
    set: fn(&mut Physics, f64),
}

/// Ranges follow the vis-network configurator, except the gravitational constant, whose
/// configurator range stops at −30000 and cannot hold the promoter default.
const PARAMETERS: [Parameter; 6] = [
    Parameter {
        label: "Gravitational constant",
        description: "Repulsion between promoters. More negative values push them farther apart.",
        minimum: -100_000.0,
        maximum: 0.0,
        step: 500.0,
        decimals: 0,
        value: |physics| physics.gravitational_constant,
        set: |physics, value| physics.gravitational_constant = value,
    },
    Parameter {
        label: "Central gravity",
        description: "A constant pull toward the center. Higher values keep separate clusters closer together.",
        minimum: 0.0,
        maximum: 10.0,
        step: 0.05,
        decimals: 2,
        value: |physics| physics.central_gravity,
        set: |physics, value| physics.central_gravity = value,
    },
    Parameter {
        label: "Spring length",
        description: "Rest length of a contact. Longer springs spread connected promoters apart.",
        minimum: 0.0,
        maximum: 500.0,
        step: 5.0,
        decimals: 0,
        value: |physics| physics.spring_length,
        set: |physics, value| physics.spring_length = value,
    },
    Parameter {
        label: "Spring constant",
        description: "Stiffness of a contact. Higher values pull connected promoters to the spring length harder.",
        minimum: 0.0,
        maximum: 1.2,
        step: 0.005,
        decimals: 3,
        value: |physics| physics.spring_constant,
        set: |physics, value| physics.spring_constant = value,
    },
    Parameter {
        label: "Damping",
        description: "Share of velocity lost over time. Higher values settle sooner but move more sluggishly.",
        minimum: 0.0,
        maximum: 1.0,
        step: 0.01,
        decimals: 2,
        value: |physics| physics.damping,
        set: |physics, value| physics.damping = value,
    },
    Parameter {
        label: "Avoid overlap",
        description: "From 0 to 1. Above 0, repulsion acts from a promoter's edge, so large promoters keep apart.",
        minimum: 0.0,
        maximum: 1.0,
        step: 0.01,
        decimals: 2,
        value: |physics| physics.avoid_overlap,
        set: |physics, value| physics.avoid_overlap = value,
    },
];

/// The window: dataset pickers, the graph with its legend, and the physics panel.
pub(crate) struct Viewer {
    data: Option<Arc<DataFolder>>,
    cell_line: Option<SharedString>,
    chromosome: Option<SharedString>,
    graph: Option<Arc<PromoterGraph>>,
    legend: Vec<Biotype>,
    message: Option<SharedString>,
    physics: Physics,
    cell_lines: Entity<Picker>,
    chromosomes: Entity<Picker>,
    sliders: Vec<Entity<SliderState>>,
    graph_view: Entity<GraphView>,
    opening: Option<Task<()>>,
    loading: Option<Task<()>>,
    folder_prompt_pending: bool,
    folder_picker_open: bool,
    _subscriptions: Vec<Subscription>,
}

impl Viewer {
    /// Opens `folder`, or asks for one when it is `None`.
    pub(crate) fn new(
        folder: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let cell_lines = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let chromosomes = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let graph_view = cx.new(GraphView::new);
        let physics = Physics::PROMOTER_DEFAULTS;
        let sliders: Vec<Entity<SliderState>> = PARAMETERS
            .iter()
            .map(|parameter| {
                cx.new(|_| {
                    SliderState::new()
                        .min(parameter.minimum)
                        .max(parameter.maximum)
                        .step(parameter.step)
                        .default_value((parameter.value)(&physics) as f32)
                })
            })
            .collect();
        let mut subscriptions = vec![
            cx.subscribe_in(&cell_lines, window, Self::pick_cell_line),
            cx.subscribe_in(&chromosomes, window, Self::pick_chromosome),
            cx.observe(&graph_view, |_, _, cx| cx.notify()),
            // A picker opened before the window is active gets no parent, and the portal
            // shows it away from hubble. So the startup prompt waits for activation.
            cx.observe_window_activation(window, |viewer, window, cx| {
                if viewer.folder_prompt_pending && window.is_window_active() {
                    viewer.folder_prompt_pending = false;
                    viewer.choose_folder(window, cx);
                }
            }),
        ];
        for (index, slider) in sliders.iter().enumerate() {
            subscriptions.push(
                cx.subscribe(slider, move |viewer, _, event: &SliderEvent, cx| {
                    if let SliderEvent::Change(value) = event {
                        viewer.adjust(index, value.start(), cx);
                    }
                }),
            );
        }
        let mut viewer = Viewer {
            data: None,
            cell_line: None,
            chromosome: None,
            graph: None,
            legend: Vec::new(),
            message: None,
            physics,
            cell_lines,
            chromosomes,
            sliders,
            graph_view,
            opening: None,
            loading: None,
            folder_prompt_pending: false,
            folder_picker_open: false,
            _subscriptions: subscriptions,
        };
        match folder {
            Some(folder) => viewer.open(folder, window, cx),
            None => {
                viewer.message = Some("Choose a data folder to begin.".into());
                viewer.folder_prompt_pending = true;
            }
        }
        viewer
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder_picker_open {
            return;
        }
        self.folder_picker_open = true;
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open data folder".into()),
        });
        self.opening = Some(cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update(cx, |viewer, _| viewer.folder_picker_open = false)
                .ok();
            let folder = match chosen {
                Ok(Ok(Some(mut folders))) => folders.pop(),
                Ok(Err(error)) => {
                    this.update(cx, |viewer, cx| viewer.fail(error.to_string(), cx))
                        .ok();
                    None
                }
                _ => None,
            };
            if let Some(folder) = folder {
                this.update_in(cx, |viewer, window, cx| viewer.open(folder, window, cx))
                    .ok();
            }
        }));
    }

    fn open(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.message = Some(format!("Opening {}…", folder.display()).into());
        let opened = cx.background_spawn(async move { DataFolder::open(&folder) });
        self.opening = Some(cx.spawn_in(window, async move |this, cx| {
            let opened = opened.await;
            this.update_in(cx, |viewer, window, cx| match opened {
                Ok(data) => viewer.adopt(Arc::new(data), window, cx),
                Err(error) => viewer.fail(error.to_string(), cx),
            })
            .ok();
        }));
        cx.notify();
    }

    /// Fills the pickers from a freshly opened folder and shows its first dataset.
    fn adopt(&mut self, data: Arc<DataFolder>, window: &mut Window, cx: &mut Context<Self>) {
        let mut cell_lines: Vec<SharedString> = Vec::new();
        for dataset in data.datasets() {
            if cell_lines
                .last()
                .is_none_or(|last| last.as_ref() != dataset.cell_line)
            {
                cell_lines.push(dataset.cell_line.clone().into());
            }
        }
        let first = cell_lines.first().cloned();
        self.cell_lines.update(cx, |picker, cx| {
            picker.set_items(cell_lines, window, cx);
            picker.set_selected_index(Some(IndexPath::new(0)), window, cx);
        });
        self.data = Some(data);
        self.cell_line = None;
        self.message = None;
        if let Some(first) = first {
            self.show_cell_line(first, window, cx);
        }
        cx.notify();
    }

    fn pick_cell_line(
        &mut self,
        _: &Entity<Picker>,
        event: &SelectEvent<Vec<SharedString>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let SelectEvent::Confirm(Some(cell_line)) = event
            && self.cell_line.as_ref() != Some(cell_line)
        {
            self.show_cell_line(cell_line.clone(), window, cx);
        }
    }

    fn pick_chromosome(
        &mut self,
        _: &Entity<Picker>,
        event: &SelectEvent<Vec<SharedString>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let SelectEvent::Confirm(Some(chromosome)) = event
            && self.chromosome.as_ref() != Some(chromosome)
        {
            self.show(chromosome.clone(), cx);
        }
    }

    /// Lists the cell line's chromosomes, keeping the current one when it has it.
    fn show_cell_line(
        &mut self,
        cell_line: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(data) = &self.data else {
            return;
        };
        let chromosomes: Vec<SharedString> = data
            .datasets()
            .iter()
            .filter(|dataset| dataset.cell_line == cell_line.as_ref())
            .map(|dataset| dataset.chromosome.to_string().into())
            .collect();
        let index = self
            .chromosome
            .as_ref()
            .and_then(|current| {
                chromosomes
                    .iter()
                    .position(|chromosome| chromosome == current)
            })
            .unwrap_or(0);
        let chromosome = chromosomes.get(index).cloned();
        self.chromosomes.update(cx, |picker, cx| {
            picker.set_items(chromosomes, window, cx);
            picker.set_selected_index(Some(IndexPath::new(index)), window, cx);
        });
        self.cell_line = Some(cell_line);
        self.chromosome = None;
        if let Some(chromosome) = chromosome {
            self.show(chromosome, cx);
        }
    }

    /// Loads the current cell line's `chromosome` in the background and shows it.
    fn show(&mut self, chromosome: SharedString, cx: &mut Context<Self>) {
        let (Some(data), Some(cell_line)) = (self.data.clone(), self.cell_line.as_ref()) else {
            return;
        };
        let Some(dataset) = data
            .datasets()
            .iter()
            .find(|dataset| {
                dataset.cell_line == cell_line.as_ref()
                    && dataset.chromosome.to_string() == chromosome.as_ref()
            })
            .cloned()
        else {
            return;
        };
        self.chromosome = Some(chromosome);
        let loaded = cx.background_spawn(async move { data.load(&dataset) });
        self.loading = Some(cx.spawn(async move |this, cx| {
            let loaded = loaded.await;
            this.update(cx, |viewer, cx| match loaded {
                Ok(graph) => {
                    let graph = Arc::new(graph);
                    viewer.legend = graph.legend();
                    viewer.graph = Some(graph.clone());
                    viewer.message = None;
                    let physics = viewer.physics;
                    viewer
                        .graph_view
                        .update(cx, |view, cx| view.show(graph, physics, cx));
                    cx.notify();
                }
                Err(error) => viewer.fail(error.to_string(), cx),
            })
            .ok();
        }));
        cx.notify();
    }

    fn adjust(&mut self, index: usize, value: f32, cx: &mut Context<Self>) {
        let parameter = &PARAMETERS[index];
        let step = f64::from(parameter.step);
        (parameter.set)(&mut self.physics, (f64::from(value) / step).round() * step);
        let physics = self.physics;
        self.graph_view
            .update(cx, |view, cx| view.set_physics(physics, cx));
        cx.notify();
    }

    fn reset_physics(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.physics = Physics::PROMOTER_DEFAULTS;
        for (slider, parameter) in self.sliders.iter().zip(&PARAMETERS) {
            let value = (parameter.value)(&self.physics) as f32;
            slider.update(cx, |slider, cx| slider.set_value(value, window, cx));
        }
        let physics = self.physics;
        self.graph_view
            .update(cx, |view, cx| view.set_physics(physics, cx));
        cx.notify();
    }

    fn fail(&mut self, message: String, cx: &mut Context<Self>) {
        self.message = Some(message.into());
        cx.notify();
    }

    fn top_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let progress = self.graph_view.read(cx).progress();
        h_flex()
            .gap_3()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .debug_selector(|| "cell-line-picker".into())
                    .w(px(150.0))
                    .child(
                        Select::new(&self.cell_lines)
                            .placeholder("Cell line")
                            .small(),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "chromosome-picker".into())
                    .w(px(130.0))
                    .child(
                        Select::new(&self.chromosomes)
                            .placeholder("Chromosome")
                            .small(),
                    ),
            )
            .children(self.graph.as_ref().map(|graph| {
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{} promoters · {} contacts",
                        graph.promoters.len(),
                        graph.contacts.len()
                    ))
            }))
            .children(progress.map(|progress| {
                h_flex()
                    .gap_2()
                    .child(
                        Progress::new("stabilization")
                            .value(100.0 * progress as f32)
                            .w(px(120.0)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("Stabilizing"),
                    )
            }))
            .child(div().flex_1())
            .child(
                Button::new("open").label("Open folder…").small().on_click(
                    cx.listener(|viewer, _, window, cx| viewer.choose_folder(window, cx)),
                ),
            )
            .child(
                Button::new("fit")
                    .label("Fit")
                    .small()
                    .on_click(cx.listener(|viewer, _, _, cx| {
                        viewer.graph_view.update(cx, |view, cx| view.fit(cx))
                    })),
            )
    }

    fn legend(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        self.graph.as_ref()?;
        let swatch = |color: Rgb| div().size(px(10.0)).rounded_full().bg(rgb(color.0));
        let entries = self.legend.iter().map(|biotype| {
            h_flex()
                .gap_2()
                .child(swatch(biotype.color()))
                .child(biotype.to_string())
        });
        Some(
            v_flex()
                .absolute()
                .top_3()
                .left_3()
                .p_3()
                .gap_1()
                .rounded_md()
                .bg(rgba(0x000000A6))
                .text_xs()
                .text_color(gpui::white())
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child("Biotype"),
                )
                .children(entries)
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().w(px(10.0)).h(px(2.0)).bg(rgb(Rgb::FALLBACK.0)))
                        .child("Mixed contact"),
                )
        )
    }

    fn physics_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let live = self.graph_view.read(cx).is_live();
        let sliders =
            PARAMETERS
                .iter()
                .zip(&self.sliders)
                .enumerate()
                .map(|(index, (parameter, slider))| {
                    let description = parameter.description;
                    let info = div()
                        .id(("parameter-info", index))
                        .size(px(14.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .border_1()
                        .border_color(theme.muted_foreground)
                        .text_color(theme.muted_foreground)
                        .text_size(px(9.0))
                        .child("i")
                        .tooltip(move |window, cx| Tooltip::new(description).build(window, cx));
                    v_flex()
                        .gap_1()
                        .child(
                            h_flex()
                                .justify_between()
                                .text_sm()
                                .child(h_flex().gap_1p5().child(parameter.label).child(info))
                                .child(div().text_color(theme.muted_foreground).child(format!(
                                    "{:.*}",
                                    parameter.decimals,
                                    (parameter.value)(&self.physics)
                                ))),
                        )
                        .child(Slider::new(slider))
                });
        v_flex()
            .w(px(280.0))
            .h_full()
            .p_3()
            .gap_4()
            .border_l_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Physics"),
                    )
                    .child(Switch::new("physics").checked(live).on_click(cx.listener(
                        |viewer, checked: &bool, _, cx| {
                            let checked = *checked;
                            viewer
                                .graph_view
                                .update(cx, |view, cx| view.set_live(checked, cx));
                        },
                    ))),
            )
            .children(sliders)
            .child(
                Button::new("reset").label("Reset").small().on_click(
                    cx.listener(|viewer, _, window, cx| viewer.reset_physics(window, cx)),
                ),
            )
    }
}

impl Render for Viewer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let message = self.message.clone().map(|message| {
            h_flex()
                .absolute()
                .size_full()
                .top_0()
                .left_0()
                .justify_center()
                .items_center()
                .p_6()
                .text_color(theme.muted_foreground)
                .child(message)
        });
        v_flex()
            .size_full()
            .font_family(UI_FONT)
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.top_bar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .child(self.graph_view.clone())
                            .children(self.legend(cx))
                            .children(message),
                    )
                    .child(self.physics_panel(cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::VisualTestContext;

    fn open_viewer(
        folder: Option<PathBuf>,
        cx: &mut gpui::TestAppContext,
    ) -> (Entity<Viewer>, &mut VisualTestContext) {
        cx.update(gpui_component::init);
        cx.add_window_view(|window, cx| Viewer::new(folder, window, cx))
    }

    // gpui records debug selectors only in debug builds.
    #[cfg(debug_assertions)]
    #[gpui::test]
    fn pickers_keep_their_widths_at_the_left(cx: &mut gpui::TestAppContext) {
        let (_, cx) = open_viewer(Some(PathBuf::from("/nonexistent")), cx);
        cx.run_until_parked();
        let cell_lines = cx
            .debug_bounds("cell-line-picker")
            .expect("the cell line picker renders");
        let chromosomes = cx
            .debug_bounds("chromosome-picker")
            .expect("the chromosome picker renders");
        assert_eq!(cell_lines.size.width, px(150.0));
        assert_eq!(chromosomes.size.width, px(130.0));
        assert!(chromosomes.origin.x < cell_lines.right() + px(40.0));
    }

    #[gpui::test]
    fn open_folder_shows_one_picker_at_a_time(cx: &mut gpui::TestAppContext) {
        let (viewer, cx) = open_viewer(Some(PathBuf::from("/nonexistent")), cx);
        cx.run_until_parked();
        for _ in 0..2 {
            viewer.update_in(cx, |viewer, window, cx| viewer.choose_folder(window, cx));
        }
        cx.simulate_path_prompt_response(|_| None);
        cx.run_until_parked();
        assert!(!cx.did_prompt_for_paths());
    }

    #[gpui::test]
    fn starting_without_a_folder_asks_for_one(cx: &mut gpui::TestAppContext) {
        let (viewer, cx) = open_viewer(None, cx);
        cx.run_until_parked();
        let message = viewer.read_with(cx, |viewer, _| viewer.message.clone());
        assert_eq!(message.as_deref(), Some("Choose a data folder to begin."));
    }
}
