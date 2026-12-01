# webb

A desktop viewer for 3D contacts between gene promoters, one chromosome of one cell line at a time.

## Description

webb is a native port of HUBble, a set of Jupyter notebooks that drew these graphs as pyvis HTML pages. Each node is a promoter (a PLS cCRE), and each edge is a contact between two promoters. Color shows the biotype of the promoter's genes. Size shows nascent transcription from Bru-seq. Hovering a promoter lists its genes with their RPKM and TPM.

The layout reproduces the physics of vis-network 9.1.2, which the original pages used, so the same parameters give a similar picture. It is deterministic: a graph opens the same way every time. A panel exposes the physics, and live physics can run after the first layout.

webb is written in Rust on gpui. It targets Linux, macOS and Windows.

## Getting Started

### Dependencies

* Rust 1.100.0. `rust-toolchain.toml` pins it, so rustup installs it on first use.
* Linux: the xkbcommon, xkbcommon-x11, wayland and x11-xcb development packages, and a Vulkan or OpenGL driver.
* macOS: Xcode.
* Windows: the MSVC build tools and the Windows SDK.
* A data folder (see below). The data is unpublished and does not ship with webb.

### Installing

* Clone the repository and build it:
```
cargo build --release
```
* The data folder holds the GENCODE gene table, `gencode_separated.tsv`, and one `annotated-{cell}-chr{chrom}.txt` file per cell line and chromosome, at any depth. A copy of `gencode_separated.tsv` with only its `gene` rows is enough.

### Executing program

* Pass the data folder as the argument:
```
cargo run --release -- path/to/data
```
* Without an argument, webb asks for the folder once its window is active.
* Pick a cell line and a chromosome at the top. Scroll or pinch to zoom, drag the background to pan, and drag a promoter to move it.
* Click a promoter to open its Promoter tab: its genes with expression values, links to SCREEN, GeneCards and Ensembl, and its contacts. Click a contact to walk to it. Backspace steps back, and Esc clears the selection.
* The right panel turns live physics on and tunes it. Hover an (i) badge for what each parameter does.

## Help

* Run `cargo test` to check the data parsing and layout. If the data folder sits next to the checkout as `../data`, the tests also compare every graph with the original HTML pages in `../data/reference/`. Without the folder, those tests skip.
* Debug builds optimize dependencies, so the first debug build takes about as long as a release build.

## Authors

Christian Ramirez

## License

This project is licensed under the MIT License. See [LICENSE](LICENSE) for details. The bundled fonts keep their own SIL Open Font License.

## Acknowledgments

* The layout follows vis-network 9.1.2.
* Hanken Grotesk and Commit Mono are bundled under the SIL Open Font License. The licenses are in `assets/fonts/`.
