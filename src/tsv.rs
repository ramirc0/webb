use crate::LoadError;

/// Yields `(line number, fields)` for each non-empty line. Numbers start at 1.
pub(crate) fn records(text: &str) -> impl Iterator<Item = (usize, Vec<&str>)> {
    text.lines().enumerate().filter_map(|(index, line)| {
        let line = line.strip_suffix('\r').unwrap_or(line);
        (!line.is_empty()).then(|| (index + 1, line.split('\t').collect()))
    })
}

/// Finds each named column in a header row.
pub(crate) fn column_indices<const N: usize>(
    header: &[&str],
    names: &[&str; N],
    line: usize,
) -> Result<[usize; N], LoadError> {
    let mut indices = [0; N];
    for (index, name) in indices.iter_mut().zip(names) {
        *index = header
            .iter()
            .position(|column| column == name)
            .ok_or_else(|| LoadError::at_line(line, format!("missing column {name}")))?;
    }
    Ok(indices)
}

/// Parses a measurement. Empty, non-numeric and non-finite values are missing.
pub(crate) fn measurement(field: &str) -> Option<f64> {
    field
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_skip_blank_lines_and_strip_carriage_returns() {
        let rows: Vec<_> = records("a\tb\r\n\r\nc\td\n").collect();
        assert_eq!(rows, [(1, vec!["a", "b"]), (3, vec!["c", "d"])]);
    }

    #[test]
    fn column_indices_name_the_missing_column() {
        let error = column_indices(&["P1", "P2"], &["P2", "TPM_P1"], 1).unwrap_err();
        assert_eq!(error.to_string(), "line 1: missing column TPM_P1");
    }

    #[test]
    fn measurements_treat_blank_and_nan_as_missing() {
        assert_eq!(measurement("0.81846"), Some(0.81846));
        assert_eq!(measurement(""), None);
        assert_eq!(measurement("nan"), None);
        assert_eq!(measurement("NA"), None);
    }
}
