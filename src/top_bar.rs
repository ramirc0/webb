use gpui::{
    Context, Entity, InteractiveElement as _, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, WeakEntity, Window, div, px,
};
use gpui_component::button::Button;
use gpui_component::progress::Progress;
use gpui_component::select::{Select, SelectState};
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex};

use crate::graph_view::{GraphEvent, GraphView};
use crate::viewer::Viewer;

/// The dataset pickers, counts, stabilization progress, and the Open folder and Fit
/// buttons. It renders as its own view, so the graph's frames do not rebuild it.
pub(crate) struct TopBar {
    cell_lines: Entity<SelectState<Vec<SharedString>>>,
    chromosomes: Entity<SelectState<Vec<SharedString>>>,
    graph_view: Entity<GraphView>,
    viewer: WeakEntity<Viewer>,
    counts: Option<(usize, usize)>,
    _subscription: Subscription,
}

impl TopBar {
    pub(crate) fn new(
        cell_lines: Entity<SelectState<Vec<SharedString>>>,
        chromosomes: Entity<SelectState<Vec<SharedString>>>,
        graph_view: Entity<GraphView>,
        viewer: WeakEntity<Viewer>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscription = cx.subscribe(&graph_view, |_, _, event: &GraphEvent, cx| {
            if *event == GraphEvent::Progress {
                cx.notify();
            }
        });
        TopBar {
            cell_lines,
            chromosomes,
            graph_view,
            viewer,
            counts: None,
            _subscription: subscription,
        }
    }

    /// Shows the promoter and contact counts of the graph on screen.
    pub(crate) fn set_counts(&mut self, counts: (usize, usize), cx: &mut Context<Self>) {
        self.counts = Some(counts);
        cx.notify();
    }
}

impl Render for TopBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let progress = self.graph_view.read(cx).progress();
        h_flex()
            .size_full()
            .gap_3()
            .px_3()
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
            .children(self.counts.map(|(promoters, contacts)| {
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(format!("{promoters} promoters · {contacts} contacts"))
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
                Button::new("open")
                    .label("Open folder…")
                    .small()
                    .on_click(cx.listener(|bar, _, window, cx| {
                        bar.viewer
                            .update(cx, |viewer, cx| viewer.choose_folder(window, cx))
                            .ok();
                    })),
            )
            .child(Button::new("fit").label("Fit").small().on_click(
                cx.listener(|bar, _, _, cx| bar.graph_view.update(cx, |view, cx| view.fit(cx))),
            ))
    }
}
