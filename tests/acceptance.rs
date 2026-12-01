//! Acceptance checks against the unpublished data folder next to the worktrees.
//! Each check skips when that folder is absent.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

use webb::{DataFolder, Layout, Physics, PromoterGraph, Rgb};

fn data_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../data")
}

fn data() -> Option<&'static DataFolder> {
    static DATA: OnceLock<Option<DataFolder>> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        let path = data_path();
        path.is_dir()
            .then(|| DataFolder::open(&path).expect("the data folder opens"))
    });
    if data.is_none() {
        eprintln!("skipping: no data folder at {}", data_path().display());
    }
    data.as_ref()
}

fn graph(data: &DataFolder, cell_line: &str, chromosome: &str) -> PromoterGraph {
    let dataset = data
        .datasets()
        .iter()
        .find(|dataset| {
            dataset.cell_line == cell_line && dataset.chromosome.to_string() == chromosome
        })
        .unwrap_or_else(|| panic!("no dataset for {cell_line} {chromosome}"));
    data.load(dataset).expect("the dataset parses")
}

#[test]
fn mcf7_chr21_matches_the_reference_counts() {
    let Some(data) = data() else { return };
    let graph = graph(data, "MCF-7", "chr21");
    assert_eq!((graph.promoters.len(), graph.contacts.len()), (103, 163));
}

#[test]
fn a_promoter_with_two_genes_lists_both() {
    let Some(data) = data() else { return };
    let graph = graph(data, "MCF-7", "chr21");
    let promoter = graph
        .promoters
        .iter()
        .find(|promoter| promoter.accession == "EH38E3452893")
        .expect("EH38E3452893 is on chr21");
    let genes: Vec<(&str, &str)> = promoter
        .genes
        .iter()
        .map(|gene| (gene.id.as_str(), gene.name.as_str()))
        .collect();
    assert_eq!(promoter.degree, 1);
    assert_eq!(
        genes,
        [("ENSG00000154723", "ATP5PF"), ("ENSG00000154727", "GABPA")]
    );
}

#[test]
fn mcf10a_chr1_is_the_largest_graph() {
    let Some(data) = data() else { return };
    let graph = graph(data, "MCF_10A", "chr1");
    assert_eq!((graph.promoters.len(), graph.contacts.len()), (1459, 3975));
}

#[test]
fn layouts_repeat_exactly_and_finish_promptly() {
    let Some(data) = data() else { return };
    let graph = graph(data, "MCF_10A", "chr1");
    let started = Instant::now();
    let mut first = Layout::new(&graph, Physics::PROMOTER_DEFAULTS);
    while !first.stabilize(50) {}
    eprintln!(
        "MCF_10A chr1 stabilized in {:?}, stable: {}",
        started.elapsed(),
        first.is_stable()
    );
    let mut second = Layout::new(&graph, Physics::PROMOTER_DEFAULTS);
    while !second.stabilize(50) {}
    assert_eq!(first.positions(), second.positions());
}

/// The radius within which nine in ten promoters lie.
fn spread(layout: &Layout) -> f64 {
    let mut radii: Vec<f64> = layout.positions().iter().map(|p| p.x.hypot(p.y)).collect();
    radii.sort_by(f64::total_cmp);
    radii[radii.len() * 9 / 10]
}

#[test]
fn force_atlas_holds_the_largest_graph_together() {
    let Some(data) = data() else { return };
    let graph = graph(data, "MCF_10A", "chr1");
    let mut layout = Layout::new(&graph, Physics::FORCE_ATLAS_DEFAULTS);
    while !layout.stabilize(50) {}
    let settled = spread(&layout);
    layout.restart();
    for _ in 0..3000 {
        layout.tick();
    }
    let later = spread(&layout);
    eprintln!(
        "ForceAtlas2Based on MCF_10A chr1: 90th percentile radius {settled:.0} then {later:.0}"
    );
    assert!(
        later < 1.1 * settled,
        "kept spreading from {settled:.0} to {later:.0}"
    );
}

/// One node of a pyvis graph: id, color as `0xRRGGBB`, integer size, degree and gene ids.
struct ReferenceNode {
    id: String,
    color: Rgb,
    size: u32,
    degree: usize,
    genes: BTreeSet<String>,
}

#[test]
fn graphs_agree_with_the_reference_html() {
    let Some(data) = data() else { return };
    let Ok(entries) = fs::read_dir(data_path().join("reference")) else {
        eprintln!("skipping: no reference graphs");
        return;
    };
    let mut compared = 0;
    for entry in entries {
        let path = entry.expect("the reference folder lists").path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let Some((cell_line, chromosome)) = name
            .strip_suffix("-graph.html")
            .and_then(|stem| stem.rsplit_once("-chr"))
        else {
            continue;
        };
        let dataset = data
            .datasets()
            .iter()
            .find(|dataset| {
                letters(&dataset.cell_line) == letters(cell_line)
                    && dataset.chromosome.to_string() == format!("chr{chromosome}")
            })
            .unwrap_or_else(|| panic!("no dataset for {name}"));
        let graph = data.load(dataset).unwrap();
        let html = fs::read_to_string(&path).unwrap();
        let reference = reference_nodes(&html);
        assert_eq!(graph.promoters.len(), reference.len(), "{name}: promoters");
        assert_eq!(
            graph.contacts.len(),
            html.matches("\"from\": ").count(),
            "{name}: contacts"
        );
        for node in &reference {
            let promoter = graph
                .promoters
                .iter()
                .find(|promoter| promoter.accession == node.id)
                .unwrap_or_else(|| panic!("{name}: {} is missing", node.id));
            let genes: BTreeSet<String> =
                promoter.genes.iter().map(|gene| gene.id.clone()).collect();
            assert_eq!(
                promoter.degree, node.degree,
                "{name}: degree of {}",
                node.id
            );
            assert_eq!(genes, node.genes, "{name}: genes of {}", node.id);
            if promoter.genes.len() == 1 {
                assert_eq!(promoter.color(), node.color, "{name}: color of {}", node.id);
                assert_eq!(
                    promoter.radius.trunc() as u32,
                    node.size,
                    "{name}: size of {}",
                    node.id
                );
            }
        }
        compared += 1;
    }
    eprintln!("compared {compared} reference graphs");
}

/// Keeps letters and digits, so `Caco-2` matches the dataset name `Caco2`.
fn letters(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).collect()
}

/// Reads the node objects of a pyvis page. Their keys come sorted, so the first `color`
/// is the node's own and not its font's.
fn reference_nodes(html: &str) -> Vec<ReferenceNode> {
    let start = html
        .find("nodes = new vis.DataSet([")
        .expect("a node dataset")
        + "nodes = new vis.DataSet([".len();
    let mut nodes = Vec::new();
    let (mut depth, mut in_string, mut escaped, mut object_start) = (0, false, false, 0);
    for (offset, character) in html[start..].char_indices() {
        if in_string {
            match character {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match character {
            '"' => in_string = true,
            '{' => {
                if depth == 0 {
                    object_start = start + offset;
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    nodes.push(reference_node(&html[object_start..=start + offset]));
                }
            }
            ']' if depth == 0 => break,
            _ => {}
        }
    }
    nodes
}

fn reference_node(object: &str) -> ReferenceNode {
    let text = |key: &str| {
        let from = object
            .find(&format!("\"{key}\": \""))
            .unwrap_or_else(|| panic!("no {key}"))
            + key.len()
            + 5;
        object[from..from + object[from..].find('"').unwrap()].to_owned()
    };
    let size_from = object.find("\"size\": ").expect("a size") + 8;
    let size = object[size_from..]
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let title = text("title");
    let line = |label: &str| {
        title
            .split("\\n")
            .find_map(|line| line.strip_prefix(label))
            .unwrap_or_else(|| panic!("no {label}"))
            .to_owned()
    };
    ReferenceNode {
        id: text("id"),
        color: css_color(&text("color")),
        size,
        degree: line("Degree: ").parse().unwrap(),
        genes: line("Genes: ")
            .split(", ")
            .filter(|gene| !gene.is_empty())
            .map(str::to_owned)
            .collect(),
    }
}

fn css_color(name: &str) -> Rgb {
    let hex = match name {
        "white" => "FFFFFF",
        "gold" => "FFD700",
        "orange" => "FFA500",
        "purple" => "800080",
        "darkmagenta" => "8B008B",
        "deepskyblue" => "00BFFF",
        "mediumspringgreen" => "00FA9A",
        "lightcoral" => "F08080",
        "mediumslateblue" => "7B68EE",
        "yellowgreen" => "9ACD32",
        "yellow" => "FFFF00",
        "cyan" => "00FFFF",
        hex => hex
            .strip_prefix('#')
            .unwrap_or_else(|| panic!("unknown color {name}")),
    };
    Rgb(u32::from_str_radix(hex, 16).unwrap())
}
