use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement, Render,
    StatefulInteractiveElement as _, Styled, Subscription, Window, div, px,
};
use gpui_component::button::Button;
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::switch::Switch;
use gpui_component::tooltip::Tooltip;
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use hubble::Physics;

use crate::graph_view::{GraphEvent, GraphView};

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

/// The physics switch and one slider per parameter. It renders as its own view, so the
/// graph's frames do not rebuild it.
pub(crate) struct PhysicsPanel {
    physics: Physics,
    sliders: Vec<Entity<SliderState>>,
    graph_view: Entity<GraphView>,
    _subscriptions: Vec<Subscription>,
}

impl PhysicsPanel {
    pub(crate) fn new(graph_view: Entity<GraphView>, cx: &mut Context<Self>) -> Self {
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
        let mut subscriptions = vec![cx.subscribe(&graph_view, |_, _, event: &GraphEvent, cx| {
            if *event == GraphEvent::Live {
                cx.notify();
            }
        })];
        for (index, slider) in sliders.iter().enumerate() {
            subscriptions.push(
                cx.subscribe(slider, move |panel, _, event: &SliderEvent, cx| {
                    if let SliderEvent::Change(value) = event {
                        panel.adjust(index, value.start(), cx);
                    }
                }),
            );
        }
        PhysicsPanel {
            physics,
            sliders,
            graph_view,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn physics(&self) -> Physics {
        self.physics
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

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
}

impl Render for PhysicsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            .children(sliders)
            .child(
                Button::new("reset")
                    .label("Reset")
                    .small()
                    .on_click(cx.listener(|panel, _, window, cx| panel.reset(window, cx))),
            )
    }
}
