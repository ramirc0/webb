use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement as _, Styled, Subscription, Window, div, px,
};
use gpui_component::button::{Button, ButtonGroup};
use gpui_component::input::{InputEvent, InputState, NumberInput, NumberInputEvent, StepAction};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::switch::Switch;
use gpui_component::tooltip::Tooltip;
use gpui_component::{ActiveTheme as _, Selectable as _, Sizable as _, h_flex, v_flex};
use webb::{Physics, Solver};

use crate::graph_view::{GraphEvent, GraphView};

/// The solvers the panel offers, with their names and starting values.
const SOLVERS: [(Solver, &str, Physics); 2] = [
    (Solver::BarnesHut, "Barnes–Hut", Physics::PROMOTER_DEFAULTS),
    (
        Solver::ForceAtlas2Based,
        "ForceAtlas2",
        Physics::FORCE_ATLAS_DEFAULTS,
    ),
];

const SOLVER_DESCRIPTION: &str = "Barnes–Hut matches the original pages, but on large graphs \
    separate groups keep drifting outward. ForceAtlas2 pulls harder the farther a promoter is \
    from the center, so groups settle close together.";

/// A slider's range under one solver.
struct Range {
    minimum: f32,
    maximum: f32,
    step: f32,
    decimals: usize,
}

/// One slider of the physics panel.
struct Parameter {
    label: &'static str,
    /// What the parameter does, shown in its (i) tooltip.
    description: &'static str,
    /// The range under each solver, in the order of [`SOLVERS`].
    ranges: [Range; 2],
    value: fn(&Physics) -> f64,
    set: fn(&mut Physics, f64),
}

/// Ranges follow the vis-network configurator, except the Barnes–Hut gravitational
/// constant, whose configurator range stops at −30000 and cannot hold the promoter default.
const PARAMETERS: [Parameter; 6] = [
    Parameter {
        label: "Gravitational constant",
        description: "Repulsion between promoters. More negative values push them farther apart.",
        ranges: [
            Range {
                minimum: -100_000.0,
                maximum: 0.0,
                step: 500.0,
                decimals: 0,
            },
            Range {
                minimum: -500.0,
                maximum: 0.0,
                step: 1.0,
                decimals: 0,
            },
        ],
        value: |physics| physics.gravitational_constant,
        set: |physics, value| physics.gravitational_constant = value,
    },
    Parameter {
        label: "Central gravity",
        description: "Pull toward the center. Higher values keep separate clusters closer together.",
        ranges: [
            Range {
                minimum: 0.0,
                maximum: 10.0,
                step: 0.05,
                decimals: 2,
            },
            Range {
                minimum: 0.0,
                maximum: 1.0,
                step: 0.005,
                decimals: 3,
            },
        ],
        value: |physics| physics.central_gravity,
        set: |physics, value| physics.central_gravity = value,
    },
    Parameter {
        label: "Spring length",
        description: "Rest length of a contact. Longer springs spread connected promoters apart.",
        ranges: [
            Range {
                minimum: 0.0,
                maximum: 500.0,
                step: 5.0,
                decimals: 0,
            },
            Range {
                minimum: 0.0,
                maximum: 500.0,
                step: 5.0,
                decimals: 0,
            },
        ],
        value: |physics| physics.spring_length,
        set: |physics, value| physics.spring_length = value,
    },
    Parameter {
        label: "Spring constant",
        description: "Stiffness of a contact. Higher values pull connected promoters to the spring length harder.",
        ranges: [
            Range {
                minimum: 0.0,
                maximum: 1.2,
                step: 0.005,
                decimals: 3,
            },
            Range {
                minimum: 0.0,
                maximum: 1.2,
                step: 0.005,
                decimals: 3,
            },
        ],
        value: |physics| physics.spring_constant,
        set: |physics, value| physics.spring_constant = value,
    },
    Parameter {
        label: "Damping",
        description: "Share of velocity lost over time. Higher values settle sooner but move more sluggishly.",
        ranges: [
            Range {
                minimum: 0.0,
                maximum: 1.0,
                step: 0.01,
                decimals: 2,
            },
            Range {
                minimum: 0.0,
                maximum: 1.0,
                step: 0.01,
                decimals: 2,
            },
        ],
        value: |physics| physics.damping,
        set: |physics, value| physics.damping = value,
    },
    Parameter {
        label: "Avoid overlap",
        description: "From 0 to 1. Above 0, repulsion acts from a promoter's edge, so large promoters keep apart.",
        ranges: [
            Range {
                minimum: 0.0,
                maximum: 1.0,
                step: 0.01,
                decimals: 2,
            },
            Range {
                minimum: 0.0,
                maximum: 1.0,
                step: 0.01,
                decimals: 2,
            },
        ],
        value: |physics| physics.avoid_overlap,
        set: |physics, value| physics.avoid_overlap = value,
    },
];

/// The solver toggle, the physics switch, and a slider and a number field per parameter.
/// Each solver keeps its own values and controls. The panel renders as its own view, so the
/// graph's frames do not rebuild it.
pub(crate) struct PhysicsPanel {
    /// Index into [`SOLVERS`].
    solver: usize,
    physics: [Physics; 2],
    sliders: [Vec<Entity<SliderState>>; 2],
    fields: [Vec<Entity<InputState>>; 2],
    graph_view: Entity<GraphView>,
    _subscriptions: Vec<Subscription>,
}

impl PhysicsPanel {
    pub(crate) fn new(
        graph_view: Entity<GraphView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let physics = SOLVERS.map(|(_, _, defaults)| defaults);
        let sliders = [0, 1].map(|solver| {
            PARAMETERS
                .iter()
                .map(|parameter| {
                    let range = &parameter.ranges[solver];
                    let value = (parameter.value)(&physics[solver]) as f32;
                    cx.new(|_| {
                        SliderState::new()
                            .min(range.minimum)
                            .max(range.maximum)
                            .step(range.step)
                            .default_value(value)
                    })
                })
                .collect::<Vec<_>>()
        });
        let fields = [0, 1].map(|solver| {
            PARAMETERS
                .iter()
                .map(|parameter| {
                    let text = parameter.format(solver, &physics[solver]);
                    cx.new(|cx| InputState::new(window, cx).default_value(text))
                })
                .collect::<Vec<_>>()
        });
        let mut subscriptions = vec![cx.subscribe(&graph_view, |_, _, event: &GraphEvent, cx| {
            if *event == GraphEvent::Live {
                cx.notify();
            }
        })];
        for solver in 0..SOLVERS.len() {
            for index in 0..PARAMETERS.len() {
                subscriptions.push(cx.subscribe_in(
                    &sliders[solver][index],
                    window,
                    move |panel, _, event: &SliderEvent, window, cx| {
                        if let SliderEvent::Change(value) = event {
                            let step = f64::from(PARAMETERS[index].ranges[solver].step);
                            let snapped = (f64::from(value.start()) / step).round() * step;
                            panel.set(solver, index, snapped, window, cx);
                        }
                    },
                ));
                subscriptions.push(cx.subscribe_in(
                    &fields[solver][index],
                    window,
                    move |panel, _, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                            panel.commit_field(solver, index, window, cx);
                        }
                    },
                ));
                subscriptions.push(cx.subscribe_in(
                    &fields[solver][index],
                    window,
                    move |panel, _, event: &NumberInputEvent, window, cx| {
                        let NumberInputEvent::Step(action) = event;
                        let step = f64::from(PARAMETERS[index].ranges[solver].step);
                        let current = (PARAMETERS[index].value)(&panel.physics[solver]);
                        let next = match action {
                            StepAction::Increment => current + step,
                            StepAction::Decrement => current - step,
                        };
                        panel.set(solver, index, next, window, cx);
                    },
                ));
            }
        }
        PhysicsPanel {
            solver: 0,
            physics,
            sliders,
            fields,
            graph_view,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn physics(&self) -> Physics {
        self.physics[self.solver]
    }

    fn choose_solver(&mut self, solver: usize, cx: &mut Context<Self>) {
        if solver == self.solver || solver >= SOLVERS.len() {
            return;
        }
        self.solver = solver;
        self.apply(cx);
    }

    /// Reads a typed value. A number applies, clamped to the slider's range. Anything else
    /// puts the current value back in the field.
    fn commit_field(
        &mut self,
        solver: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.fields[solver][index].read(cx).value();
        match text.trim().parse::<f64>() {
            Ok(value) if value.is_finite() => self.set(solver, index, value, window, cx),
            _ => self.show(solver, index, window, cx),
        }
    }

    /// Sets one parameter of one solver, clamped to its slider's range, and updates both
    /// of its controls.
    fn set(
        &mut self,
        solver: usize,
        index: usize,
        value: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parameter = &PARAMETERS[index];
        let range = &parameter.ranges[solver];
        let value = value.clamp(f64::from(range.minimum), f64::from(range.maximum));
        (parameter.set)(&mut self.physics[solver], value);
        self.show(solver, index, window, cx);
        if solver == self.solver {
            self.apply(cx);
        }
    }

    /// Moves a parameter's slider and field to its current value.
    fn show(&mut self, solver: usize, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let parameter = &PARAMETERS[index];
        let value = (parameter.value)(&self.physics[solver]);
        let text = parameter.format(solver, &self.physics[solver]);
        self.sliders[solver][index]
            .update(cx, |slider, cx| slider.set_value(value as f32, window, cx));
        self.fields[solver][index].update(cx, |field, cx| field.set_value(text, window, cx));
        cx.notify();
    }

    /// Restores the current solver's starting values.
    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let solver = self.solver;
        self.physics[solver] = SOLVERS[solver].2;
        for index in 0..PARAMETERS.len() {
            self.show(solver, index, window, cx);
        }
        self.apply(cx);
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        let physics = self.physics();
        self.graph_view
            .update(cx, |view, cx| view.set_physics(physics, cx));
        cx.notify();
    }
}

impl Parameter {
    /// The parameter's value under `solver`, rounded to that solver's slider step.
    fn format(&self, solver: usize, physics: &Physics) -> String {
        format!("{:.*}", self.ranges[solver].decimals, (self.value)(physics))
    }
}

/// A small circled "i" that shows `text` on hover.
fn info_badge(
    id: impl Into<SharedString>,
    text: &'static str,
    cx: &Context<PhysicsPanel>,
) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    div()
        .id(id.into())
        .size(px(14.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(muted)
        .text_color(muted)
        .text_size(px(9.0))
        .child("i")
        .tooltip(move |window, cx| Tooltip::new(text).build(window, cx))
}

impl Render for PhysicsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let live = self.graph_view.read(cx).is_live();
        let solver = self.solver;
        let sliders = PARAMETERS
            .iter()
            .zip(&self.sliders[solver])
            .enumerate()
            .map(|(index, (parameter, slider))| {
                v_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .justify_between()
                            .text_sm()
                            .child(h_flex().gap_1p5().child(parameter.label).child(info_badge(
                                format!("parameter-info-{index}"),
                                parameter.description,
                                cx,
                            )))
                            .child(
                                div().w(px(84.0)).child(
                                    NumberInput::new(&self.fields[solver][index])
                                        .small()
                                        .stepper(false),
                                ),
                            ),
                    )
                    .child(Slider::new(slider))
            })
            .collect::<Vec<_>>();
        let toggle = ButtonGroup::new("solver")
            .small()
            .children(SOLVERS.iter().enumerate().map(|(index, (_, name, _))| {
                Button::new(("solver", index))
                    .label(*name)
                    .selected(index == solver)
            }))
            .on_click(cx.listener(|panel, selected: &Vec<usize>, _, cx| {
                if let Some(&solver) = selected.first() {
                    panel.choose_solver(solver, cx);
                }
            }));
        v_flex()
            .size_full()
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
                        |panel, checked: &bool, _, cx| {
                            let checked = *checked;
                            panel
                                .graph_view
                                .update(cx, |view, cx| view.set_live(checked, cx));
                        },
                    ))),
            )
            .child(h_flex().gap_2().child(toggle).child(info_badge(
                "solver-info",
                SOLVER_DESCRIPTION,
                cx,
            )))
            .children(sliders)
            .child(
                Button::new("reset")
                    .label("Reset")
                    .small()
                    .on_click(cx.listener(|panel, _, window, cx| panel.reset(window, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn each_solver_keeps_its_own_values(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let graph_view = cx.new(GraphView::new);
        let (panel, cx) =
            cx.add_window_view(|window, cx| PhysicsPanel::new(graph_view, window, cx));
        panel.update_in(cx, |panel, window, cx| {
            panel.set(0, 2, 350.0, window, cx);
            panel.choose_solver(1, cx);
            assert_eq!(panel.physics(), Physics::FORCE_ATLAS_DEFAULTS);
            panel.choose_solver(0, cx);
            assert_eq!(panel.physics().solver, Solver::BarnesHut);
            assert_eq!(panel.physics().spring_length, 350.0);
        });
    }

    #[gpui::test]
    fn typed_values_apply_and_clamp(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let graph_view = cx.new(GraphView::new);
        let (panel, cx) =
            cx.add_window_view(|window, cx| PhysicsPanel::new(graph_view, window, cx));
        panel.update_in(cx, |panel, window, cx| {
            let typed = |panel: &mut PhysicsPanel,
                         index: usize,
                         text: &str,
                         window: &mut Window,
                         cx: &mut Context<PhysicsPanel>| {
                panel.fields[0][index]
                    .update(cx, |field, cx| field.set_value(text.to_owned(), window, cx));
                panel.commit_field(0, index, window, cx);
            };
            typed(panel, 1, "0.4625", window, cx);
            assert_eq!(panel.physics().central_gravity, 0.4625);
            assert_eq!(panel.sliders[0][1].read(cx).value().start(), 0.4625);
            typed(panel, 4, "7", window, cx);
            assert_eq!(panel.physics().damping, 1.0);
            assert_eq!(panel.fields[0][4].read(cx).value().as_ref(), "1.00");
            typed(panel, 2, "abc", window, cx);
            assert_eq!(panel.fields[0][2].read(cx).value().as_ref(), "200");
        });
    }
}
