use std::cmp::Ordering;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use crate::{GeneTable, LoadError, PromoterGraph};

const GENE_TABLE: &str = "gencode_separated.tsv";

/// A folder with one GENCODE gene table and annotated interaction files, at any depth.
///
/// # Examples
///
/// ```
/// # use std::fs;
/// # let folder = std::env::temp_dir().join(format!("hubble-doc-folder-{}", std::process::id()));
/// # fs::create_dir_all(&folder).unwrap();
/// # fs::write(folder.join("gencode_separated.tsv"), "chr21\tgene\t1\t9\tENSG01.1\tprotein_coding\tALPHA\n").unwrap();
/// # fs::write(folder.join("annotated-MCF-7-chr21.txt"), "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\t\
/// #     RPKM_sense_P1\tgene_name_P1\tRPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
/// #     EH38E1\tEH38E2\tENSG01\tENSG01\t0\t1\tALPHA\t0\t1\tALPHA\t1\t1\n").unwrap();
/// use hubble_core::DataFolder;
///
/// let data = DataFolder::open(&folder)?;
/// let graph = data.load(&data.datasets()[0])?;
/// assert_eq!(graph.contacts.len(), 1);
/// # fs::remove_dir_all(&folder).unwrap();
/// # Ok::<(), hubble_core::LoadError>(())
/// ```
#[derive(Clone, Debug)]
pub struct DataFolder {
    genes: GeneTable,
    datasets: Vec<Dataset>,
}

/// One annotated interaction file, named `annotated-{cell}-chr{chrom}.txt`.
///
/// # Examples
///
/// ```
/// # use std::fs;
/// # let folder = std::env::temp_dir().join(format!("hubble-doc-dataset-{}", std::process::id()));
/// # fs::create_dir_all(&folder).unwrap();
/// # fs::write(folder.join("gencode_separated.tsv"), "").unwrap();
/// # fs::write(folder.join("annotated-MCF_10A-chrX.txt"), "").unwrap();
/// # let data = hubble_core::DataFolder::open(&folder)?;
/// let dataset = &data.datasets()[0];
/// assert_eq!(dataset.cell_line, "MCF_10A");
/// assert_eq!(dataset.chromosome.to_string(), "chrX");
/// # fs::remove_dir_all(&folder).unwrap();
/// # Ok::<(), hubble_core::LoadError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dataset {
    /// The cell line exactly as the filename writes it, such as `MCF-7`.
    pub cell_line: String,
    /// The chromosome.
    pub chromosome: Chromosome,
    path: PathBuf,
}

/// A chromosome name. It displays as `chr{name}` and sorts 1 to 22, then X, then others by name.
///
/// # Examples
///
/// ```
/// # use std::fs;
/// # let folder = std::env::temp_dir().join(format!("hubble-doc-chromosome-{}", std::process::id()));
/// # fs::create_dir_all(&folder).unwrap();
/// # fs::write(folder.join("gencode_separated.tsv"), "").unwrap();
/// # for name in ["chrX", "chr10", "chr2"] {
/// #     fs::write(folder.join(format!("annotated-K562-{name}.txt")), "").unwrap();
/// # }
/// # let data = hubble_core::DataFolder::open(&folder)?;
/// let names: Vec<String> = data.datasets().iter().map(|d| d.chromosome.to_string()).collect();
/// assert_eq!(names, ["chr2", "chr10", "chrX"]);
/// # fs::remove_dir_all(&folder).unwrap();
/// # Ok::<(), hubble_core::LoadError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Chromosome(String);

impl DataFolder {
    /// Finds the gene table and every dataset under `path`, and loads the gene table.
    ///
    /// Datasets sort by cell line, then chromosome. A repeated cell line and chromosome
    /// keeps its first file in path order.
    ///
    /// # Errors
    ///
    /// Fails when a directory cannot be read, when there is no `gencode_separated.tsv`
    /// or no dataset, or when the gene table does not parse.
    ///
    /// # Examples
    ///
    /// ```
    /// # use std::fs;
    /// # let folder = std::env::temp_dir().join(format!("hubble-doc-open-{}", std::process::id()));
    /// # fs::create_dir_all(folder.join("K562")).unwrap();
    /// # fs::write(folder.join("gencode_separated.tsv"), "").unwrap();
    /// # fs::write(folder.join("K562/annotated-K562-chr1.txt"), "").unwrap();
    /// use hubble_core::DataFolder;
    ///
    /// let data = DataFolder::open(&folder)?;
    /// assert_eq!(data.datasets().len(), 1);
    /// # fs::remove_dir_all(&folder).unwrap();
    /// # Ok::<(), hubble_core::LoadError>(())
    /// ```
    pub fn open(path: &Path) -> Result<Self, LoadError> {
        let mut files = Vec::new();
        collect_files(path, &mut files)?;
        let gene_table = files
            .iter()
            .find(|file| file.file_name().is_some_and(|name| name == GENE_TABLE))
            .ok_or_else(|| {
                LoadError::new(format!("no {GENE_TABLE} in this folder")).in_file(path)
            })?;
        let mut datasets: Vec<Dataset> = files
            .iter()
            .filter_map(|file| Dataset::named(file))
            .collect();
        if datasets.is_empty() {
            return Err(
                LoadError::new("no annotated-{cell}-chr{chrom}.txt files in this folder")
                    .in_file(path),
            );
        }
        datasets.sort_by(|a, b| {
            (&a.cell_line, &a.chromosome)
                .cmp(&(&b.cell_line, &b.chromosome))
                .then_with(|| a.path.cmp(&b.path))
        });
        datasets.dedup_by(|later, earlier| {
            later.cell_line == earlier.cell_line && later.chromosome == earlier.chromosome
        });
        let genes =
            GeneTable::parse(&read(gene_table)?).map_err(|error| error.in_file(gene_table))?;
        Ok(DataFolder { genes, datasets })
    }

    /// Returns the datasets, sorted by cell line, then chromosome.
    ///
    /// # Examples
    ///
    /// ```
    /// # use std::fs;
    /// # let folder = std::env::temp_dir().join(format!("hubble-doc-datasets-{}", std::process::id()));
    /// # fs::create_dir_all(&folder).unwrap();
    /// # fs::write(folder.join("gencode_separated.tsv"), "").unwrap();
    /// # for name in ["MCF_10A-chr1", "MCF-7-chr2", "Caco2-chr1"] {
    /// #     fs::write(folder.join(format!("annotated-{name}.txt")), "").unwrap();
    /// # }
    /// # let data = hubble_core::DataFolder::open(&folder)?;
    /// let cells: Vec<&str> = data.datasets().iter().map(|d| d.cell_line.as_str()).collect();
    /// assert_eq!(cells, ["Caco2", "MCF-7", "MCF_10A"]);
    /// # fs::remove_dir_all(&folder).unwrap();
    /// # Ok::<(), hubble_core::LoadError>(())
    /// ```
    pub fn datasets(&self) -> &[Dataset] {
        &self.datasets
    }

    /// Reads and parses one dataset.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be read or does not parse. The error names the file.
    ///
    /// # Examples
    ///
    /// ```
    /// # use std::fs;
    /// # let folder = std::env::temp_dir().join(format!("hubble-doc-load-{}", std::process::id()));
    /// # fs::create_dir_all(&folder).unwrap();
    /// # fs::write(folder.join("gencode_separated.tsv"), "").unwrap();
    /// # fs::write(folder.join("annotated-HepG2-chr7.txt"), "P1\tP2\n").unwrap();
    /// # let data = hubble_core::DataFolder::open(&folder)?;
    /// let error = data.load(&data.datasets()[0]).unwrap_err();
    /// assert!(error.to_string().ends_with("annotated-HepG2-chr7.txt:1: missing column gene_P1"));
    /// # fs::remove_dir_all(&folder).unwrap();
    /// # Ok::<(), hubble_core::LoadError>(())
    /// ```
    pub fn load(&self, dataset: &Dataset) -> Result<PromoterGraph, LoadError> {
        PromoterGraph::parse(&read(&dataset.path)?, &self.genes)
            .map_err(|error| error.in_file(&dataset.path))
    }
}

impl Dataset {
    fn named(path: &Path) -> Option<Dataset> {
        let name = path.file_name()?.to_str()?;
        let (cell_line, chromosome) = name
            .strip_prefix("annotated-")?
            .strip_suffix(".txt")?
            .rsplit_once("-chr")?;
        (!cell_line.is_empty() && !chromosome.is_empty()).then(|| Dataset {
            cell_line: cell_line.to_owned(),
            chromosome: Chromosome(chromosome.to_owned()),
            path: path.to_owned(),
        })
    }
}

impl Chromosome {
    fn sort_key(&self) -> (u8, u32, &str) {
        match self.0.parse::<u32>() {
            Ok(number) => (0, number, &self.0),
            Err(_) if self.0 == "X" => (1, 0, &self.0),
            Err(_) => (2, 0, &self.0),
        }
    }
}

impl fmt::Display for Chromosome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "chr{}", self.0)
    }
}

impl Ord for Chromosome {
    fn cmp(&self, other: &Self) -> Ordering {
        self.sort_key().cmp(&other.sort_key())
    }
}

impl PartialOrd for Chromosome {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn read(path: &Path) -> Result<String, LoadError> {
    fs::read_to_string(path).map_err(|error| LoadError::new(error.to_string()).in_file(path))
}

/// Collects files under `dir` in name order. Symlinked directories are not followed.
fn collect_files(dir: &Path, files: &mut Vec<PathBuf>) -> Result<(), LoadError> {
    let failure = |error: std::io::Error| LoadError::new(error.to_string()).in_file(dir);
    let mut entries = fs::read_dir(dir)
        .map_err(failure)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(failure)?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if entry.file_type().map_err(failure)?.is_dir() {
            collect_files(&path, files)?;
        } else if path.is_file() {
            files.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chromosomes(names: &[&str]) -> Vec<String> {
        let mut chromosomes: Vec<Chromosome> = names
            .iter()
            .map(|name| Chromosome((*name).to_owned()))
            .collect();
        chromosomes.sort();
        chromosomes.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn chromosomes_sort_naturally() {
        assert_eq!(
            chromosomes(&["X", "22", "Y", "1", "M", "10", "2"]),
            ["chr1", "chr2", "chr10", "chr22", "chrX", "chrM", "chrY"]
        );
    }

    #[test]
    fn dataset_names_split_at_the_last_chr() {
        let dataset = Dataset::named(Path::new("a/annotated-MCF-7-chr21.txt")).unwrap();
        assert_eq!(dataset.cell_line, "MCF-7");
        assert_eq!(dataset.chromosome.to_string(), "chr21");
        assert!(Dataset::named(Path::new("annotated-chr1.txt")).is_none());
        assert!(Dataset::named(Path::new("chr1.MCF-7-P-P.txt")).is_none());
    }
}
