use std::path::PathBuf;
use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement, PathPromptOptions, Pixels,
    Render, SharedString, StyleRefinement, Styled, Subscription, Task, Window, div, px, rgb, rgba,
};
use gpui::{InteractiveElement as _, StatefulInteractiveElement as _};
use gpui_component::select::{SelectEvent, SelectState};
use gpui_component::{ActiveTheme as _, IndexPath, h_flex, v_flex};
use webb::{Biotype, DataFolder, PromoterGraph, Rgb};

use crate::UI_FONT;
use crate::graph_view::GraphEvent;
use crate::graph_view::GraphView;
use crate::physics_panel::PhysicsPanel;
use crate::promoter_panel::PromoterPanel;
use crate::top_bar::TopBar;

type Picker = SelectState<Vec<SharedString>>;

const TOP_BAR_HEIGHT: Pixels = px(44.0);
const SIDE_WIDTH: Pixels = px(340.0);
const TAB_HEIGHT: Pixels = px(38.0);

/// The tabs of the right-hand column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SideTab {
    Promoter,
    Physics,
}

/// The window: dataset pickers, the graph with its legend, and the physics panel.
pub(crate) struct Viewer {
    data: Option<Arc<DataFolder>>,
    cell_line: Option<SharedString>,
    chromosome: Option<SharedString>,
    graph: Option<Arc<PromoterGraph>>,
    legend: Vec<Biotype>,
    message: Option<SharedString>,
    cell_lines: Entity<Picker>,
    chromosomes: Entity<Picker>,
    graph_view: Entity<GraphView>,
    top_bar: Entity<TopBar>,
    physics_panel: Entity<PhysicsPanel>,
    promoter_panel: Entity<PromoterPanel>,
    side_tab: SideTab,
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
        let viewer = cx.weak_entity();
        let top_bar = cx.new(|cx| {
            TopBar::new(
                cell_lines.clone(),
                chromosomes.clone(),
                graph_view.clone(),
                viewer,
                cx,
            )
        });
        let physics_panel = cx.new(|cx| PhysicsPanel::new(graph_view.clone(), window, cx));
        let promoter_panel = cx.new(|cx| PromoterPanel::new(graph_view.clone(), cx));
        let subscriptions = vec![
            cx.subscribe(&graph_view, |viewer, graph_view, event: &GraphEvent, cx| {
                if *event == GraphEvent::Selection && graph_view.read(cx).selection().is_some() {
                    viewer.side_tab = SideTab::Promoter;
                    cx.notify();
                }
            }),
            cx.subscribe_in(&cell_lines, window, Self::pick_cell_line),
            cx.subscribe_in(&chromosomes, window, Self::pick_chromosome),
            // A picker opened before the window is active gets no parent, and the portal
            // shows it away from webb. So the startup prompt waits for activation.
            cx.observe_window_activation(window, |viewer, window, cx| {
                if viewer.folder_prompt_pending && window.is_window_active() {
                    viewer.folder_prompt_pending = false;
                    viewer.choose_folder(window, cx);
                }
            }),
        ];
        let mut viewer = Viewer {
            data: None,
            cell_line: None,
            chromosome: None,
            graph: None,
            legend: Vec::new(),
            message: None,
            cell_lines,
            chromosomes,
            graph_view,
            top_bar,
            physics_panel,
            promoter_panel,
            side_tab: SideTab::Physics,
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

    pub(crate) fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                    let counts = (graph.promoters.len(), graph.contacts.len());
                    viewer
                        .top_bar
                        .update(cx, |bar, cx| bar.set_counts(counts, cx));
                    let physics = viewer.physics_panel.read(cx).physics();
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

    fn fail(&mut self, message: String, cx: &mut Context<Self>) {
        self.message = Some(message.into());
        cx.notify();
    }

    fn legend(&self) -> Option<impl IntoElement> {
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
                ),
        )
    }
}

impl Viewer {
    /// The right-hand column: the Promoter and Physics tabs over the chosen panel.
    fn side_column(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let tab = |id: &'static str, label: &'static str, tab: SideTab| {
            let active = self.side_tab == tab;
            div()
                .id(id)
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_sm()
                .text_color(if active {
                    theme.foreground
                } else {
                    theme.muted_foreground
                })
                .when(active, |tab| tab.border_b_2().border_color(rgb(0xFF5C8A)))
                .on_click(cx.listener(move |viewer, _, _, cx| {
                    viewer.side_tab = tab;
                    cx.notify();
                }))
                .child(label)
        };
        let panel = match self.side_tab {
            SideTab::Promoter => self
                .promoter_panel
                .clone()
                .cached(StyleRefinement::default().size_full())
                .into_any_element(),
            SideTab::Physics => self
                .physics_panel
                .clone()
                .cached(StyleRefinement::default().size_full())
                .into_any_element(),
        };
        v_flex()
            .w(SIDE_WIDTH)
            .flex_none()
            .h_full()
            .border_l_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .h(TAB_HEIGHT)
                    .flex_none()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(tab("promoter-tab", "Promoter", SideTab::Promoter))
                    .child(tab("physics-tab", "Physics", SideTab::Physics)),
            )
            .child(div().flex_1().min_h_0().child(panel))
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
            .child(
                self.top_bar
                    .clone()
                    .cached(StyleRefinement::default().w_full().h(TOP_BAR_HEIGHT)),
            )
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
                            .children(self.legend())
                            .children(message),
                    )
                    .child(self.side_column(cx)),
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
    fn selecting_a_promoter_opens_its_tab(cx: &mut gpui::TestAppContext) {
        let (viewer, cx) = open_viewer(Some(PathBuf::from("/nonexistent")), cx);
        cx.run_until_parked();
        let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
                    RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
                    EH38E1\tEH38E2\t\t\t\t\t\t\t\t\t\t\n";
        let graph = Arc::new(PromoterGraph::parse(text, &webb::GeneTable::default()).unwrap());
        let graph_view = viewer.read_with(cx, |viewer, _| viewer.graph_view.clone());
        assert_eq!(
            viewer.read_with(cx, |viewer, _| viewer.side_tab),
            SideTab::Physics
        );
        graph_view.update(cx, |view, cx| {
            view.show(graph, webb::Physics::PROMOTER_DEFAULTS, cx);
            view.select(Some(1), cx);
        });
        cx.run_until_parked();
        assert_eq!(
            viewer.read_with(cx, |viewer, _| viewer.side_tab),
            SideTab::Promoter
        );
    }

    #[gpui::test]
    fn starting_without_a_folder_asks_for_one(cx: &mut gpui::TestAppContext) {
        let (viewer, cx) = open_viewer(None, cx);
        cx.run_until_parked();
        let message = viewer.read_with(cx, |viewer, _| viewer.message.clone());
        assert_eq!(message.as_deref(), Some("Choose a data folder to begin."));
    }
}
