use std::collections::HashMap;

use crate::{Biotype, LoadError, tsv};

/// Gene names and biotypes from a GENCODE table, keyed by unversioned Ensembl id.
///
/// # Examples
///
/// ```
/// use hubble_core::GeneTable;
///
/// let genes = GeneTable::parse("chr21\tgene\t1\t9\tENSG00000154719.14\tprotein_coding\tMRPL39\n")?;
/// # Ok::<(), hubble_core::LoadError>(())
/// ```
#[derive(Clone, Debug, Default)]
pub struct GeneTable {
    annotations: HashMap<String, GeneAnnotation>,
}

#[derive(Clone, Debug)]
pub(crate) struct GeneAnnotation {
    pub(crate) name: String,
    pub(crate) biotype: Biotype,
}

impl GeneTable {
    /// Parses a headerless GENCODE table with the columns chrom, feature, start, end,
    /// gene_id, gene_type and gene_name. Only `gene` rows count. The first row wins
    /// when an id repeats.
    ///
    /// # Errors
    ///
    /// Fails when a line has fewer than 7 fields.
    ///
    /// # Examples
    ///
    /// ```
    /// use hubble_core::GeneTable;
    ///
    /// let text = "chr21\tgene\t1\t9\tENSG00000154719.14\tprotein_coding\tMRPL39\n\
    ///             chr21\texon\t1\t5\tENSG00000154719.14\tprotein_coding\tMRPL39\n";
    /// let genes = GeneTable::parse(text)?;
    /// # Ok::<(), hubble_core::LoadError>(())
    /// ```
    pub fn parse(text: &str) -> Result<Self, LoadError> {
        let mut annotations = HashMap::new();
        for (line, fields) in tsv::records(text) {
            let [_, feature, _, _, id, biotype, name, ..] = fields[..] else {
                return Err(LoadError::at_line(
                    line,
                    format!("expected 7 fields, found {}", fields.len()),
                ));
            };
            if feature != "gene" {
                continue;
            }
            let id = id.split_once('.').map_or(id, |(base, _)| base);
            annotations
                .entry(id.to_owned())
                .or_insert_with(|| GeneAnnotation {
                    name: name.to_owned(),
                    biotype: Biotype::from(biotype),
                });
        }
        Ok(GeneTable { annotations })
    }

    pub(crate) fn annotation(&self, id: &str) -> Option<&GeneAnnotation> {
        self.annotations.get(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_gene_rows_and_strips_versions() {
        let text = "chr1\ttranscript\t1\t9\tENSG1.1\tlncRNA\tA\n\
                    chr1\tgene\t1\t9\tENSG1.1\tlncRNA\tA\n\
                    chr1\tgene\t1\t9\tENSG1.2\tmiRNA\tB\n";
        let genes = GeneTable::parse(text).unwrap();
        let annotation = genes.annotation("ENSG1").unwrap();
        assert_eq!(annotation.name, "A");
        assert_eq!(annotation.biotype, Biotype::from("lncRNA"));
        assert!(genes.annotation("ENSG1.1").is_none());
    }
}
