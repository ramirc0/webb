use std::cmp::Ordering;
use std::fmt;

/// A 24-bit RGB color, written `0xRRGGBB`.
///
/// # Examples
///
/// ```
/// use hubble_core::Rgb;
///
/// assert_eq!(Rgb::FALLBACK, Rgb(0x457B9D));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgb(pub u32);

impl Rgb {
    /// Color of biotypes outside the palette, and of contacts whose ends differ in primary type.
    pub const FALLBACK: Rgb = Rgb(0x457B9D);
}

/// Palette biotypes in priority order. Earlier entries win when a promoter has several types.
const PALETTE: [(&str, Rgb); 14] = [
    ("protein_coding", Rgb(0xFFFFFF)),
    ("lncRNA", Rgb(0xFFD700)),
    ("miRNA", Rgb(0x2A9D8F)),
    ("processed_pseudogene", Rgb(0xE9C46A)),
    ("TEC", Rgb(0xFFA500)),
    ("snRNA", Rgb(0x800080)),
    ("snoRNA", Rgb(0x8B008B)),
    ("misc_RNA", Rgb(0x00BFFF)),
    ("transcribed_processed_pseudogene", Rgb(0x00FA9A)),
    ("transcribed_unprocessed_pseudogene", Rgb(0xF08080)),
    ("vault_RNA", Rgb(0x7B68EE)),
    ("unprocessed_pseudogene", Rgb(0x9ACD32)),
    ("ribozyme", Rgb(0xFFFF00)),
    ("unitary_pseudogene", Rgb(0x00FFFF)),
];

const UNKNOWN: &str = "unknown";

/// A GENCODE gene type such as `protein_coding`.
///
/// Biotypes sort by priority: palette order first, then other types by name, then `unknown`.
///
/// # Examples
///
/// ```
/// use hubble_core::Biotype;
///
/// let mut types = vec![Biotype::from("unknown"), Biotype::from("scaRNA"), Biotype::from("lncRNA")];
/// types.sort();
/// let names: Vec<String> = types.iter().map(ToString::to_string).collect();
/// assert_eq!(names, ["lncRNA", "scaRNA", "unknown"]);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Biotype(String);

impl Biotype {
    pub(crate) fn unknown() -> Self {
        Biotype(UNKNOWN.to_owned())
    }

    /// Returns the palette color, or [`Rgb::FALLBACK`] for types outside the palette.
    ///
    /// # Examples
    ///
    /// ```
    /// use hubble_core::{Biotype, Rgb};
    ///
    /// assert_eq!(Biotype::from("lncRNA").color(), Rgb(0xFFD700));
    /// assert_eq!(Biotype::from("scaRNA").color(), Rgb::FALLBACK);
    /// ```
    pub fn color(&self) -> Rgb {
        PALETTE
            .iter()
            .find(|(name, _)| *name == self.0)
            .map_or(Rgb::FALLBACK, |(_, color)| *color)
    }

    fn rank(&self) -> usize {
        match PALETTE.iter().position(|(name, _)| *name == self.0) {
            Some(rank) => rank,
            None if self.0 == UNKNOWN => PALETTE.len() + 1,
            None => PALETTE.len(),
        }
    }
}

impl From<&str> for Biotype {
    fn from(name: &str) -> Self {
        Biotype(name.to_owned())
    }
}

impl fmt::Display for Biotype {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Ord for Biotype {
    fn cmp(&self, other: &Self) -> Ordering {
        self.rank()
            .cmp(&other.rank())
            .then_with(|| self.0.cmp(&other.0))
    }
}

impl PartialOrd for Biotype {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_types_outrank_others_and_unknown_is_last() {
        let mut types: Vec<Biotype> = [
            "unknown",
            "sRNA",
            "unitary_pseudogene",
            "scaRNA",
            "protein_coding",
        ]
        .into_iter()
        .map(Biotype::from)
        .collect();
        types.sort();
        let names: Vec<String> = types.iter().map(ToString::to_string).collect();
        assert_eq!(
            names,
            [
                "protein_coding",
                "unitary_pseudogene",
                "sRNA",
                "scaRNA",
                "unknown"
            ]
        );
    }

    #[test]
    fn unknown_uses_the_fallback_color() {
        assert_eq!(Biotype::unknown().color(), Rgb::FALLBACK);
    }
}
