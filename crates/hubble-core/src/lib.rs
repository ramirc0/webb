//! Data loading, graph model, styling and layout for hubble, a viewer of promoter–promoter
//! contacts.
//!
//! [`DataFolder`] finds the datasets and the GENCODE gene table. [`DataFolder::load`] turns
//! one dataset into a [`PromoterGraph`]. [`Layout`] places it with vis-network's Barnes–Hut
//! physics.
//!
//! # Examples
//!
//! ```
//! # use std::fs;
//! # let folder = std::env::temp_dir().join(format!("hubble-doc-crate-{}", std::process::id()));
//! # fs::create_dir_all(&folder).unwrap();
//! # fs::write(folder.join("gencode_separated.tsv"), "chr21\tgene\t1\t9\tENSG01.1\tlncRNA\tALPHA\n").unwrap();
//! # fs::write(folder.join("annotated-MCF-7-chr21.txt"), "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\t\
//! #     RPKM_sense_P1\tgene_name_P1\tRPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
//! #     EH38E1\tEH38E2\tENSG01\tENSG01\t0\t1\tALPHA\t0\t1\tALPHA\t1\t1\n").unwrap();
//! use hubble_core::{DataFolder, Layout, Physics};
//!
//! let data = DataFolder::open(&folder)?;
//! let graph = data.load(&data.datasets()[0])?;
//! let mut layout = Layout::new(&graph, Physics::PROMOTER_DEFAULTS);
//! while !layout.stabilize(50) {}
//! # fs::remove_dir_all(&folder).unwrap();
//! # Ok::<(), hubble_core::LoadError>(())
//! ```

mod biotype;
mod folder;
mod genes;
mod graph;
mod layout;
mod load_error;
mod tsv;

pub use biotype::{Biotype, Rgb};
pub use folder::{Chromosome, DataFolder, Dataset};
pub use genes::GeneTable;
pub use graph::{Contact, Gene, Promoter, PromoterGraph};
pub use layout::{Layout, Physics, Point};
pub use load_error::LoadError;
