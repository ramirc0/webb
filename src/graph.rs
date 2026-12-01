use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::{Biotype, GeneTable, LoadError, Rgb, tsv};

const MIN_RADIUS: f64 = 5.0;
const MAX_RADIUS: f64 = 50.0;

/// The column names that describe each end of a contact.
const END_COLUMNS: [[&str; 6]; 2] = [
    [
        "P1",
        "gene_P1",
        "gene_name_P1",
        "RPKM_sense_P1",
        "RPKM_antisense_P1",
        "TPM_P1",
    ],
    [
        "P2",
        "gene_P2",
        "gene_name_P2",
        "RPKM_sense_P2",
        "RPKM_antisense_P2",
        "TPM_P2",
    ],
];

/// Promoter–promoter contacts on one chromosome of one cell line.
///
/// Promoters sort by accession. Contacts sort by their promoter indices.
///
/// # Examples
///
/// ```
/// use webb::{GeneTable, PromoterGraph};
///
/// let genes = GeneTable::parse("chr21\tgene\t1\t9\tENSG01.1\tprotein_coding\tALPHA\n")?;
/// let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
///             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
///             EH38E2\tEH38E1\tENSG01\tENSG01\t0.1\t2.5\tALPHA\t0.1\t2.5\tALPHA\t8.3\t8.3\n";
/// let graph = PromoterGraph::parse(text, &genes)?;
/// assert_eq!(graph.promoters[0].accession, "EH38E1");
/// assert_eq!(graph.contacts.len(), 1);
/// # Ok::<(), webb::LoadError>(())
/// ```
#[derive(Clone, Debug)]
pub struct PromoterGraph {
    /// The promoters, sorted by accession.
    pub promoters: Vec<Promoter>,
    /// The contacts, sorted by promoter index.
    pub contacts: Vec<Contact>,
}

/// A PLS cCRE and the genes it maps to.
///
/// # Examples
///
/// ```
/// # use webb::{GeneTable, PromoterGraph};
/// # let genes = GeneTable::parse("chr21\tgene\t1\t9\tENSG01.1\tprotein_coding\tALPHA\n")?;
/// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
/// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
/// #             EH38E1\tEH38E2\tENSG01\tENSG01\t0.1\t2.5\tALPHA\t0.1\t2.5\tALPHA\t8.3\t8.3\n";
/// # let graph = PromoterGraph::parse(text, &genes)?;
/// let promoter = &graph.promoters[0];
/// assert_eq!(promoter.degree, 1);
/// assert_eq!(promoter.genes[0].name, "ALPHA");
/// # Ok::<(), webb::LoadError>(())
/// ```
#[derive(Clone, Debug)]
pub struct Promoter {
    /// The cCRE accession, such as `EH38E3452841`.
    pub accession: String,
    /// The genes this promoter maps to, sorted by id.
    pub genes: Vec<Gene>,
    /// The distinct biotypes of the genes, in priority order. The first is the primary type.
    pub types: Vec<Biotype>,
    /// The number of distinct neighbors.
    pub degree: usize,
    /// The drawn radius in world units, from 5 to 50, scaled by Bru-seq sense RPKM.
    pub radius: f64,
}

/// A contact between two promoters, given as indices into [`PromoterGraph::promoters`].
///
/// # Examples
///
/// ```
/// use webb::Contact;
///
/// let contact = Contact { a: 0, b: 3 };
/// assert!(contact.a < contact.b);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contact {
    /// The lower promoter index.
    pub a: usize,
    /// The higher promoter index.
    pub b: usize,
}

/// A gene that a promoter maps to, with its expression in the cell line.
///
/// # Examples
///
/// ```
/// # use webb::{GeneTable, PromoterGraph};
/// # let genes = GeneTable::parse("chr21\tgene\t1\t9\tENSG01.1\tprotein_coding\tALPHA\n")?;
/// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
/// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
/// #             EH38E1\tEH38E2\tENSG01\tENSG02\t0.1\t2.5\tALPHA\t\t\t\t8.3\t\n";
/// # let graph = PromoterGraph::parse(text, &genes)?;
/// let gene = &graph.promoters[1].genes[0];
/// assert_eq!(gene.name, "ENSG02");
/// assert_eq!(gene.biotype.to_string(), "unknown");
/// assert_eq!(gene.tpm, None);
/// # Ok::<(), webb::LoadError>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Gene {
    /// The unversioned Ensembl id.
    pub id: String,
    /// The GENCODE name, else the Bru-seq name, else the id.
    pub name: String,
    /// The GENCODE biotype, else `unknown`.
    pub biotype: Biotype,
    /// Bru-seq RPKM on the sense strand.
    pub rpkm_sense: Option<f64>,
    /// Bru-seq RPKM on the antisense strand.
    pub rpkm_antisense: Option<f64>,
    /// RNA-seq TPM.
    pub tpm: Option<f64>,
}

impl PromoterGraph {
    /// Parses an annotated interaction file, finding its columns by name.
    ///
    /// Repeated rows merge. Self-contacts are dropped, and a reversed pair merges with its twin.
    ///
    /// # Errors
    ///
    /// Fails when the text is empty, when a required column is missing, or when a row is too
    /// short or lacks a promoter accession.
    ///
    /// # Examples
    ///
    /// ```
    /// use webb::{GeneTable, PromoterGraph};
    ///
    /// let genes = GeneTable::parse("chr21\tgene\t1\t9\tENSG01.1\tprotein_coding\tALPHA\n")?;
    /// let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
    ///             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
    ///             EH38E1\tEH38E2\tENSG01\tENSG01\t0.1\t2.5\tALPHA\t0.1\t2.5\tALPHA\t8.3\t8.3\n\
    ///             EH38E2\tEH38E1\tENSG01\tENSG01\t0.1\t2.5\tALPHA\t0.1\t2.5\tALPHA\t8.3\t8.3\n";
    /// let graph = PromoterGraph::parse(text, &genes)?;
    /// assert_eq!(graph.promoters.len(), 2);
    /// assert_eq!(graph.contacts.len(), 1);
    /// # Ok::<(), webb::LoadError>(())
    /// ```
    pub fn parse(text: &str, genes: &GeneTable) -> Result<Self, LoadError> {
        let mut records = tsv::records(text);
        let (header_line, header) = records
            .next()
            .ok_or_else(|| LoadError::new("the file is empty"))?;
        let [first, second] = END_COLUMNS;
        let ends = [
            EndColumns::locate(&header, &first, header_line)?,
            EndColumns::locate(&header, &second, header_line)?,
        ];
        let width = ends.iter().map(EndColumns::last).max().unwrap_or(0) + 1;

        let mut drafts: BTreeMap<&str, BTreeMap<&str, GeneDraft>> = BTreeMap::new();
        let mut pairs: BTreeSet<(&str, &str)> = BTreeSet::new();
        for (line, fields) in records {
            if fields.len() < width {
                return Err(LoadError::at_line(
                    line,
                    format!("expected {width} fields, found {}", fields.len()),
                ));
            }
            let accessions = ends.each_ref().map(|end| fields[end.accession]);
            for (end, accession) in ends.iter().zip(accessions) {
                if accession.is_empty() {
                    return Err(LoadError::at_line(line, "missing promoter accession"));
                }
                let promoter_genes = drafts.entry(accession).or_default();
                let gene = fields[end.gene];
                if !gene.is_empty() {
                    promoter_genes.entry(gene).or_default().record(&fields, end);
                }
            }
            let [p1, p2] = accessions;
            if p1 != p2 {
                pairs.insert((p1.min(p2), p1.max(p2)));
            }
        }

        let index: HashMap<&str, usize> = drafts
            .keys()
            .enumerate()
            .map(|(position, accession)| (*accession, position))
            .collect();
        let contacts: Vec<Contact> = pairs
            .iter()
            .map(|(a, b)| Contact {
                a: index[a],
                b: index[b],
            })
            .collect();
        let mut degrees = vec![0; drafts.len()];
        for contact in &contacts {
            degrees[contact.a] += 1;
            degrees[contact.b] += 1;
        }
        let mut promoters: Vec<Promoter> = drafts
            .into_iter()
            .zip(degrees)
            .map(|((accession, drafts), degree)| Promoter::new(accession, drafts, degree, genes))
            .collect();
        scale_radii(&mut promoters);
        Ok(PromoterGraph {
            promoters,
            contacts,
        })
    }

    /// Returns the primary types present in the graph, in priority order.
    ///
    /// # Examples
    ///
    /// ```
    /// # use webb::{GeneTable, PromoterGraph};
    /// # let genes = GeneTable::parse("chr21\tgene\t1\t9\tENSG01.1\tprotein_coding\tALPHA\n\
    /// #                               chr21\tgene\t1\t9\tENSG02.1\tlncRNA\tBETA\n")?;
    /// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
    /// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
    /// #             EH38E1\tEH38E2\tENSG02\tENSG01\t0\t1\tBETA\t0\t1\tALPHA\t1\t1\n";
    /// # let graph = PromoterGraph::parse(text, &genes)?;
    /// let names: Vec<String> = graph.legend().iter().map(ToString::to_string).collect();
    /// assert_eq!(names, ["protein_coding", "lncRNA"]);
    /// # Ok::<(), webb::LoadError>(())
    /// ```
    pub fn legend(&self) -> Vec<Biotype> {
        let types: BTreeSet<&Biotype> = self
            .promoters
            .iter()
            .filter_map(|promoter| promoter.types.first())
            .collect();
        types.into_iter().cloned().collect()
    }

    /// Returns the promoters in contact with `promoter`, in index order.
    ///
    /// # Examples
    ///
    /// ```
    /// # use webb::{GeneTable, PromoterGraph};
    /// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
    /// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
    /// #             EH38E1\tEH38E2\t\t\t\t\t\t\t\t\t\t\n\
    /// #             EH38E3\tEH38E1\t\t\t\t\t\t\t\t\t\t\n";
    /// # let graph = PromoterGraph::parse(text, &GeneTable::default())?;
    /// assert_eq!(graph.neighbors(0), [1, 2]);
    /// assert_eq!(graph.neighbors(1), [0]);
    /// # Ok::<(), webb::LoadError>(())
    /// ```
    pub fn neighbors(&self, promoter: usize) -> Vec<usize> {
        let mut neighbors: Vec<usize> = self
            .contacts
            .iter()
            .filter_map(
                |contact| match (contact.a == promoter, contact.b == promoter) {
                    (true, _) => Some(contact.b),
                    (_, true) => Some(contact.a),
                    _ => None,
                },
            )
            .collect();
        neighbors.sort_unstable();
        neighbors
    }

    /// Returns the color of a contact: the shared primary type's color, or
    /// [`Rgb::FALLBACK`] when the ends differ.
    ///
    /// # Panics
    ///
    /// Panics if the contact indexes promoters outside this graph.
    ///
    /// # Examples
    ///
    /// ```
    /// # use webb::{GeneTable, PromoterGraph};
    /// # let genes = GeneTable::parse("chr21\tgene\t1\t9\tENSG01.1\tprotein_coding\tALPHA\n\
    /// #                               chr21\tgene\t1\t9\tENSG02.1\tlncRNA\tBETA\n")?;
    /// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
    /// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
    /// #             EH38E1\tEH38E2\tENSG02\tENSG01\t0\t1\tBETA\t0\t1\tALPHA\t1\t1\n\
    /// #             EH38E2\tEH38E3\tENSG01\tENSG01\t0\t1\tALPHA\t0\t1\tALPHA\t1\t1\n";
    /// # let graph = PromoterGraph::parse(text, &genes)?;
    /// use webb::Rgb;
    ///
    /// let [mixed, white] = [graph.contacts[0], graph.contacts[1]];
    /// assert_eq!(graph.contact_color(&mixed), Rgb::FALLBACK);
    /// assert_eq!(graph.contact_color(&white), Rgb(0xFFFFFF));
    /// # Ok::<(), webb::LoadError>(())
    /// ```
    pub fn contact_color(&self, contact: &Contact) -> Rgb {
        let a = self.promoters[contact.a].types.first();
        let b = self.promoters[contact.b].types.first();
        match (a, b) {
            (Some(a), Some(b)) if a == b => a.color(),
            _ => Rgb::FALLBACK,
        }
    }
}

impl Promoter {
    fn new(
        accession: &str,
        drafts: BTreeMap<&str, GeneDraft>,
        degree: usize,
        table: &GeneTable,
    ) -> Self {
        let genes: Vec<Gene> = drafts
            .into_iter()
            .map(|(id, draft)| draft.into_gene(id, table))
            .collect();
        let types: BTreeSet<Biotype> = genes.iter().map(|gene| gene.biotype.clone()).collect();
        let types = if types.is_empty() {
            vec![Biotype::unknown()]
        } else {
            types.into_iter().collect()
        };
        Promoter {
            accession: accession.to_owned(),
            genes,
            types,
            degree,
            radius: MIN_RADIUS,
        }
    }

    /// Returns the color of the primary type.
    ///
    /// # Examples
    ///
    /// ```
    /// # use webb::{GeneTable, PromoterGraph};
    /// # let genes = GeneTable::parse("chr21\tgene\t1\t9\tENSG01.1\tprotein_coding\tALPHA\n\
    /// #                               chr21\tgene\t1\t9\tENSG02.1\tlncRNA\tBETA\n")?;
    /// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
    /// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
    /// #             EH38E1\tEH38E2\tENSG02\tENSG01\t0\t1\tBETA\t0\t1\tALPHA\t1\t1\n";
    /// # let graph = PromoterGraph::parse(text, &genes)?;
    /// use webb::Rgb;
    ///
    /// assert_eq!(graph.promoters[0].color(), Rgb(0xFFD700));
    /// # Ok::<(), webb::LoadError>(())
    /// ```
    pub fn color(&self) -> Rgb {
        self.types.first().map_or(Rgb::FALLBACK, Biotype::color)
    }

    /// Bru-seq activity: `ln(1 + Σ sense RPKM)` over genes, skipping missing values.
    fn transcription(&self) -> f64 {
        self.genes
            .iter()
            .filter_map(|gene| gene.rpkm_sense)
            .sum::<f64>()
            .ln_1p()
    }
}

/// Scales radii linearly from `MIN_RADIUS` to `MAX_RADIUS` over the graph's transcription range.
fn scale_radii(promoters: &mut [Promoter]) {
    let activity: Vec<f64> = promoters.iter().map(Promoter::transcription).collect();
    let min = activity.iter().copied().fold(f64::INFINITY, f64::min);
    let max = activity.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let range = if max > min { max - min } else { 1.0 };
    for (promoter, value) in promoters.iter_mut().zip(activity) {
        promoter.radius = MIN_RADIUS + (value - min) / range * (MAX_RADIUS - MIN_RADIUS);
    }
}

/// Where one end of a contact keeps its fields.
struct EndColumns {
    accession: usize,
    gene: usize,
    name: usize,
    rpkm_sense: usize,
    rpkm_antisense: usize,
    tpm: usize,
}

impl EndColumns {
    fn locate(header: &[&str], names: &[&str; 6], line: usize) -> Result<Self, LoadError> {
        let [accession, gene, name, rpkm_sense, rpkm_antisense, tpm] =
            tsv::column_indices(header, names, line)?;
        Ok(EndColumns {
            accession,
            gene,
            name,
            rpkm_sense,
            rpkm_antisense,
            tpm,
        })
    }

    fn last(&self) -> usize {
        [
            self.accession,
            self.gene,
            self.name,
            self.rpkm_sense,
            self.rpkm_antisense,
            self.tpm,
        ]
        .into_iter()
        .max()
        .unwrap_or(0)
    }
}

/// What the rows say about one gene of one promoter. The first non-missing value wins.
#[derive(Default)]
struct GeneDraft<'a> {
    bru_seq_name: Option<&'a str>,
    rpkm_sense: Option<f64>,
    rpkm_antisense: Option<f64>,
    tpm: Option<f64>,
}

impl<'a> GeneDraft<'a> {
    fn record(&mut self, fields: &[&'a str], end: &EndColumns) {
        let name = fields[end.name];
        if self.bru_seq_name.is_none() && !name.is_empty() {
            self.bru_seq_name = Some(name);
        }
        self.rpkm_sense = self
            .rpkm_sense
            .or_else(|| tsv::measurement(fields[end.rpkm_sense]));
        self.rpkm_antisense = self
            .rpkm_antisense
            .or_else(|| tsv::measurement(fields[end.rpkm_antisense]));
        self.tpm = self.tpm.or_else(|| tsv::measurement(fields[end.tpm]));
    }

    fn into_gene(self, id: &str, table: &GeneTable) -> Gene {
        let annotation = table.annotation(id);
        let name = annotation
            .map(|annotation| annotation.name.clone())
            .or_else(|| self.bru_seq_name.map(str::to_owned))
            .unwrap_or_else(|| id.to_owned());
        Gene {
            id: id.to_owned(),
            name,
            biotype: annotation
                .map_or_else(Biotype::unknown, |annotation| annotation.biotype.clone()),
            rpkm_sense: self.rpkm_sense,
            rpkm_antisense: self.rpkm_antisense,
            tpm: self.tpm,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
                          RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2";

    fn genes() -> GeneTable {
        GeneTable::parse(
            "chr1\tgene\t1\t9\tENSG01.1\tprotein_coding\tALPHA\n\
             chr1\tgene\t1\t9\tENSG02.1\tlncRNA\tBETA\n\
             chr1\tgene\t1\t9\tENSG03.1\tmiRNA\tGAMMA\n",
        )
        .unwrap()
    }

    fn graph(rows: &[&str]) -> PromoterGraph {
        let text = format!("{HEADER}\n{}\n", rows.join("\n"));
        PromoterGraph::parse(&text, &genes()).unwrap()
    }

    #[test]
    fn repeated_rows_collect_every_gene_once() {
        let graph = graph(&[
            "E1\tE2\tENSG01\tENSG02\t0.1\t2\tALPHA\t0\t1\tBETA\t5\t6",
            "E1\tE2\tENSG01\tENSG03\t0.1\t2\tALPHA\t0\t3\tGAMMA\t5\t7",
            "E1\tE2\tENSG01\tENSG03\t0.1\t2\tALPHA\t0\t3\tGAMMA\t5\t7",
        ]);
        assert_eq!(graph.contacts, [Contact { a: 0, b: 1 }]);
        let ids: Vec<&str> = graph.promoters[1]
            .genes
            .iter()
            .map(|gene| gene.id.as_str())
            .collect();
        assert_eq!(ids, ["ENSG02", "ENSG03"]);
        assert_eq!(graph.promoters[1].degree, 1);
    }

    #[test]
    fn primary_type_follows_priority_not_row_order() {
        let graph = graph(&[
            "E1\tE2\tENSG03\tENSG02\t0\t1\tGAMMA\t0\t1\tBETA\t1\t1",
            "E1\tE2\tENSG01\tENSG02\t0\t1\tALPHA\t0\t1\tBETA\t1\t1",
        ]);
        let names: Vec<String> = graph.promoters[0]
            .types
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(names, ["protein_coding", "miRNA"]);
        assert_eq!(graph.promoters[0].color(), Rgb(0xFFFFFF));
        assert_eq!(graph.contact_color(&graph.contacts[0]), Rgb::FALLBACK);
    }

    #[test]
    fn reversed_pairs_merge_and_self_contacts_drop() {
        let graph = graph(&[
            "E2\tE1\tENSG01\tENSG01\t0\t1\tALPHA\t0\t1\tALPHA\t1\t1",
            "E1\tE2\tENSG01\tENSG01\t0\t1\tALPHA\t0\t1\tALPHA\t1\t1",
            "E3\tE3\tENSG01\tENSG01\t0\t1\tALPHA\t0\t1\tALPHA\t1\t1",
        ]);
        assert_eq!(graph.promoters.len(), 3);
        assert_eq!(graph.contacts, [Contact { a: 0, b: 1 }]);
        assert_eq!(graph.promoters[2].degree, 0);
    }

    #[test]
    fn names_prefer_gencode_then_bru_seq_then_id() {
        let graph = graph(&[
            "E1\tE2\tENSG01\tENSG09\t0\t1\tBRU_NAME\t0\t1\tNINE\t1\t1",
            "E1\tE3\tENSG01\tENSG08\t0\t1\tBRU_NAME\t\t\t\t1\t",
        ]);
        assert_eq!(graph.promoters[0].genes[0].name, "ALPHA");
        assert_eq!(graph.promoters[1].genes[0].name, "NINE");
        assert_eq!(graph.promoters[2].genes[0].name, "ENSG08");
        assert_eq!(graph.promoters[2].types, [Biotype::unknown()]);
    }

    #[test]
    fn missing_measurements_stay_missing_until_a_row_supplies_them() {
        let graph = graph(&[
            "E1\tE2\tENSG01\tENSG02\t\tnan\tALPHA\t0\t1\tBETA\t\t1",
            "E1\tE3\tENSG01\tENSG03\t0.5\t4\tALPHA\t0\t1\tGAMMA\t9\t1",
        ]);
        let gene = &graph.promoters[0].genes[0];
        assert_eq!(
            (gene.rpkm_sense, gene.rpkm_antisense, gene.tpm),
            (Some(4.0), Some(0.5), Some(9.0))
        );
    }

    #[test]
    fn radius_sums_sense_rpkm_per_gene() {
        let graph = graph(&[
            "E1\tE2\tENSG01\tENSG02\t0\t3\tALPHA\t0\t3\tBETA\t1\t1",
            "E1\tE2\tENSG01\tENSG03\t0\t3\tALPHA\t0\t3\tGAMMA\t1\t1",
            "E3\tE4\tENSG01\tENSG01\t0\t3\tALPHA\t0\t3\tALPHA\t1\t1",
        ]);
        let radii: Vec<f64> = graph
            .promoters
            .iter()
            .map(|promoter| promoter.radius)
            .collect();
        // E2 has two genes with equal RPKM. The original summed distinct values and drew it at 5.
        assert_eq!(radii, [MIN_RADIUS, MAX_RADIUS, MIN_RADIUS, MIN_RADIUS]);
    }

    #[test]
    fn equal_activity_gives_minimum_radius() {
        let graph = graph(&["E1\tE2\tENSG01\tENSG01\t0\t1\tALPHA\t0\t1\tALPHA\t1\t1"]);
        assert!(
            graph
                .promoters
                .iter()
                .all(|promoter| promoter.radius == MIN_RADIUS)
        );
    }

    #[test]
    fn short_rows_report_their_line() {
        let text = format!("{HEADER}\nE1\tE2\tENSG01\n");
        let error = PromoterGraph::parse(&text, &genes()).unwrap_err();
        assert_eq!(error.to_string(), "line 2: expected 12 fields, found 3");
    }

    #[test]
    fn columns_are_found_by_name() {
        let text = "TPM_P2\tTPM_P1\tgene_name_P2\tRPKM_sense_P2\tRPKM_antisense_P2\tgene_name_P1\t\
                    RPKM_sense_P1\tRPKM_antisense_P1\tgene_P2\tgene_P1\tP2\tP1\textra\n\
                    6\t5\tBETA\t1\t0\tALPHA\t2\t0.1\tENSG02\tENSG01\tE2\tE1\tx\n";
        let graph = PromoterGraph::parse(text, &genes()).unwrap();
        assert_eq!(graph.promoters[0].genes[0].tpm, Some(5.0));
        assert_eq!(graph.promoters[1].genes[0].tpm, Some(6.0));
    }
}
