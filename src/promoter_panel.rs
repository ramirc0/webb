use std::collections::BTreeMap;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    ClipboardItem, Context, Entity, InteractiveElement as _, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement as _, Styled, Subscription, Window, div, px, rgb,
};
use gpui_component::button::Button;
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use webb::{Gene, PromoterGraph};

use crate::graph_view::{GraphEvent, GraphView};

/// The Promoter tab: the selected promoter's genes and contacts, with links out and a way to
/// walk to its neighbors.
pub(crate) struct PromoterPanel {
    graph_view: Entity<GraphView>,
    _subscription: Subscription,
}

impl PromoterPanel {
    pub(crate) fn new(graph_view: Entity<GraphView>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe(&graph_view, |_, _, event: &GraphEvent, cx| {
            if *event == GraphEvent::Selection {
                cx.notify();
            }
        });
        PromoterPanel {
            graph_view,
            _subscription: subscription,
        }
    }

    /// Moves the selection to a contact and gives the graph the keyboard, so Esc and
    /// Backspace keep working.
    fn walk_to(&mut self, promoter: usize, window: &mut Window, cx: &mut Context<Self>) {
        let graph_view = self.graph_view.clone();
        graph_view.update(cx, |view, cx| {
            view.set_hint(None, cx);
            view.select(Some(promoter), cx);
        });
        window.focus(&graph_view.read(cx).focus_handle(), cx);
    }
}

/// A contact of the selection, as the panel lists it.
#[derive(Debug, PartialEq)]
struct ContactRow {
    promoter: usize,
    degree: usize,
}

/// The selection's contacts, most connected first, then by accession.
fn contact_rows(graph: &PromoterGraph, promoter: usize) -> Vec<ContactRow> {
    let mut rows: Vec<ContactRow> = graph
        .neighbors(promoter)
        .into_iter()
        .map(|neighbor| ContactRow {
            promoter: neighbor,
            degree: graph.promoters[neighbor].degree,
        })
        .collect();
    rows.sort_by(|left, right| {
        right
            .degree
            .cmp(&left.degree)
            .then(left.promoter.cmp(&right.promoter))
    });
    rows
}

/// How many other promoters lie one or two contacts away.
fn within_two_steps(graph: &PromoterGraph, promoter: usize) -> usize {
    let mut reached = vec![false; graph.promoters.len()];
    reached[promoter] = true;
    for neighbor in graph.neighbors(promoter) {
        reached[neighbor] = true;
        for next in graph.neighbors(neighbor) {
            reached[next] = true;
        }
    }
    reached.iter().filter(|&&reached| reached).count() - 1
}

/// Gene names carried by two or more of the selection's contacts, with those contacts.
fn shared_genes(graph: &PromoterGraph, promoter: usize) -> Vec<(String, Vec<usize>)> {
    let mut carriers: BTreeMap<&str, (&str, Vec<usize>)> = BTreeMap::new();
    for neighbor in graph.neighbors(promoter) {
        for gene in &graph.promoters[neighbor].genes {
            carriers
                .entry(gene.id.as_str())
                .or_insert((gene.name.as_str(), Vec::new()))
                .1
                .push(neighbor);
        }
    }
    carriers
        .into_values()
        .filter(|(_, neighbors)| neighbors.len() > 1)
        .map(|(name, neighbors)| (name.to_owned(), neighbors))
        .collect()
}

fn screen_url(accession: &str) -> String {
    format!("https://screen.wenglab.org/GRCh38/ccre/{accession}")
}

fn gene_cards_url(name: &str) -> String {
    format!("https://www.genecards.org/cgi-bin/carddisp.pl?gene={name}")
}

fn ensembl_url(id: &str) -> String {
    format!("https://www.ensembl.org/Homo_sapiens/Gene/Summary?g={id}")
}

fn measurement(value: Option<f64>) -> String {
    value.map_or_else(|| "NA".to_owned(), |value| value.to_string())
}

/// A small outlined button that opens a link.
fn link(id: impl Into<SharedString>, label: &'static str, url: String) -> Button {
    Button::new(id.into())
        .label(label)
        .xsmall()
        .on_click(move |_, _, cx| cx.open_url(&url))
}

fn section(title: &'static str) -> impl IntoElement {
    div()
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(gpui::rgb(0x8B8B97))
        .child(title.to_uppercase())
}

fn gene_card(
    index: usize,
    gene: &Gene,
    mono: SharedString,
    cx: &Context<PromoterPanel>,
) -> impl IntoElement {
    let theme = cx.theme();
    let value = |label: &'static str, value: Option<f64>| {
        v_flex()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(label),
            )
            .child(div().font_family(mono.clone()).child(measurement(value)))
    };
    let has_symbol = gene.name != gene.id;
    v_flex()
        .gap_2()
        .p_2p5()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .justify_between()
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(gene.name.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .font_family(mono.clone())
                        .text_color(theme.muted_foreground)
                        .child(gene.id.clone()),
                ),
        )
        .child(
            h_flex()
                .gap_4()
                .text_sm()
                .child(value("RPKM sense", gene.rpkm_sense))
                .child(value("antisense", gene.rpkm_antisense))
                .child(value("TPM", gene.tpm)),
        )
        .child(
            h_flex()
                .gap_1p5()
                .when_some(
                    has_symbol.then(|| gene_cards_url(&gene.name)),
                    |row, url| row.child(link(format!("genecards-{index}"), "GeneCards ↗", url)),
                )
                .child(link(
                    format!("ensembl-{index}"),
                    "Ensembl ↗",
                    ensembl_url(&gene.id),
                )),
        )
}

impl Render for PromoterPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let Some((graph, selected)) = self.graph_view.read(cx).selection() else {
            return v_flex()
                .size_full()
                .p_4()
                .gap_2()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("Click a promoter to see its genes and contacts.")
                .child("Click a contact here to walk to it. Backspace steps back, and Esc clears the selection.")
                .into_any_element();
        };
        let promoter = &graph.promoters[selected];
        let mono = theme.mono_font_family.clone();
        let accession = promoter.accession.clone();
        let types: Vec<String> = promoter.types.iter().map(ToString::to_string).collect();
        let sense: f64 = promoter
            .genes
            .iter()
            .filter_map(|gene| gene.rpkm_sense)
            .sum();
        let stat = |label: &'static str, value: String| {
            v_flex()
                .flex_1()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .child(div().text_lg().child(value))
        };
        let rows = contact_rows(&graph, selected).into_iter().map(|row| {
            let contact = &graph.promoters[row.promoter];
            let names: Vec<&str> = contact
                .genes
                .iter()
                .map(|gene| gene.name.as_str())
                .collect();
            let index = row.promoter;
            h_flex()
                .id(("contact", index))
                .gap_2()
                .px_2()
                .py_1p5()
                .rounded_md()
                .cursor_pointer()
                .hover(|row| row.bg(gpui::rgb(0x1C1C26)))
                .child(
                    div()
                        .size(px(10.0))
                        .flex_none()
                        .rounded_full()
                        .bg(rgb(contact.color().0)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_family(mono.clone())
                                .child(contact.accession.clone()),
                        )
                        .child(div().text_xs().text_color(theme.muted_foreground).child(
                            if names.is_empty() {
                                "no gene".to_owned()
                            } else {
                                names.join(", ")
                            },
                        )),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{} ›", row.degree)),
                )
                .on_hover(cx.listener(move |panel, hovered: &bool, _, cx| {
                    let hint = hovered.then_some(index);
                    panel
                        .graph_view
                        .update(cx, |view, cx| view.set_hint(hint, cx));
                }))
                .on_click(cx.listener(move |panel, _, window, cx| panel.walk_to(index, window, cx)))
        });
        let shared = shared_genes(&graph, selected)
            .into_iter()
            .map(|(name, carriers)| {
                let accessions: Vec<&str> = carriers
                    .iter()
                    .map(|&index| graph.promoters[index].accession.as_str())
                    .collect();
                div()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{name} is shared by {} contacts: {}.",
                        carriers.len(),
                        accessions.join(", ")
                    ))
            });
        let graph_view = self.graph_view.clone();
        v_flex()
            .id("promoter-panel")
            .size_full()
            .overflow_y_scroll()
            .p_3()
            .gap_4()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .justify_between()
                            .child(
                                div()
                                    .text_lg()
                                    .font_family(mono.clone())
                                    .child(accession.clone()),
                            )
                            .child(
                                Button::new("close")
                                    .label("✕")
                                    .xsmall()
                                    .on_click(cx.listener(|panel, _, _, cx| {
                                        panel
                                            .graph_view
                                            .update(cx, |view, cx| view.select(None, cx));
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(
                                div()
                                    .size(px(8.0))
                                    .rounded_full()
                                    .bg(rgb(promoter.color().0)),
                            )
                            .child(types.join(", "))
                            .child("· PLS cCRE"),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .child(link("screen", "SCREEN ↗", screen_url(&accession)))
                            .child(
                                Button::new("copy")
                                    .label("Copy accession")
                                    .xsmall()
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            accession.clone(),
                                        ));
                                    }),
                            )
                            .child(
                                Button::new("focus")
                                    .label("Focus neighborhood")
                                    .xsmall()
                                    .on_click(move |_, _, cx| {
                                        graph_view.update(cx, |view, cx| {
                                            view.focus_neighborhood(selected, cx)
                                        });
                                    }),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(stat("Contacts", promoter.degree.to_string()))
                    .child(stat(
                        "Within 2 steps",
                        within_two_steps(&graph, selected).to_string(),
                    ))
                    .child(stat(
                        "Sense RPKM",
                        if promoter.genes.iter().any(|gene| gene.rpkm_sense.is_some()) {
                            format!("{sense:.2}")
                        } else {
                            "NA".to_owned()
                        },
                    )),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(section("Genes"))
                    .children(if promoter.genes.is_empty() {
                        Some(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child("No gene annotated."),
                        )
                    } else {
                        None
                    })
                    .children(
                        promoter
                            .genes
                            .iter()
                            .enumerate()
                            .map(|(index, gene)| gene_card(index, gene, mono.clone(), cx)),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(section(if promoter.degree == 1 {
                        "Contact"
                    } else {
                        "Contacts"
                    }))
                    .children(rows),
            )
            .children(shared)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use webb::GeneTable;

    /// E1 contacts E2, E3 and E4. E2 and E3 share gene ENSG02. E4 contacts E5.
    fn star() -> PromoterGraph {
        let genes = GeneTable::parse("chr1\tgene\t1\t9\tENSG02.1\tlncRNA\tSHARED\n").unwrap();
        let header = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
                      RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2";
        let rows = [
            "E1\tE2\tENSG01\tENSG02\t0\t1\tONE\t0\t1\tSHARED\t1\t1",
            "E1\tE3\tENSG01\tENSG02\t0\t1\tONE\t0\t1\tSHARED\t1\t1",
            "E1\tE4\tENSG01\tENSG04\t0\t1\tONE\t0\t1\tFOUR\t1\t1",
            "E4\tE5\tENSG04\tENSG05\t0\t1\tFOUR\t0\t1\tFIVE\t1\t1",
        ];
        PromoterGraph::parse(&format!("{header}\n{}\n", rows.join("\n")), &genes).unwrap()
    }

    #[test]
    fn contacts_list_the_most_connected_first() {
        let rows = contact_rows(&star(), 0);
        let order: Vec<usize> = rows.iter().map(|row| row.promoter).collect();
        assert_eq!(order, [3, 1, 2]);
        assert_eq!(rows[0].degree, 2);
    }

    #[test]
    fn two_steps_reach_the_neighbors_of_neighbors() {
        assert_eq!(within_two_steps(&star(), 0), 4);
        assert_eq!(within_two_steps(&star(), 4), 2);
    }

    #[test]
    fn genes_on_two_contacts_are_shared() {
        assert_eq!(
            shared_genes(&star(), 0),
            [("SHARED".to_owned(), vec![1, 2])]
        );
    }

    #[test]
    fn links_point_at_the_right_records() {
        assert_eq!(
            screen_url("EH38E3463063"),
            "https://screen.wenglab.org/GRCh38/ccre/EH38E3463063"
        );
        assert_eq!(
            ensembl_url("ENSG00000183255"),
            "https://www.ensembl.org/Homo_sapiens/Gene/Summary?g=ENSG00000183255"
        );
    }
}
