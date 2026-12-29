//! Where a run writes by default (Design/spec/run.md §5): next to the input, never inside it.

use std::path::{Path, PathBuf};

const OUTPUT_SUFFIX: &str = "_serval_output";

/// The output root for `input`: a sibling named `<input>_serval_output`, or, for an input already inside such a
/// folder (e.g. a tags.csv written by observe), that folder.
pub fn default_root(input: &Path) -> PathBuf {
    if let Some(root) = input.ancestors().skip(1).find(|dir| {
        dir.file_name()
            .is_some_and(|name| name.to_string_lossy().ends_with(OUTPUT_SUFFIX))
    }) {
        return root.to_path_buf();
    }
    let input = input.components().as_path();
    let name = if input
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
        || input.is_file()
    {
        input.file_stem()
    } else {
        input.file_name()
    };
    let name = name
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    input.with_file_name(format!("{name}{OUTPUT_SUFFIX}"))
}

/// The default command folder: `<root>/serval_<command>`.
pub fn command_dir(root: &Path, command: &str) -> PathBuf {
    root.join(format!("serval_{}", command.replace(' ', "_")))
}

/// The picker selects the final destination, including for commands that
/// normally group their results in a per-run folder.
pub fn destination(input: Option<&Path>, command: &str, custom: Option<&Path>) -> Option<PathBuf> {
    custom
        .map(Path::to_path_buf)
        .or_else(|| input.map(|path| command_dir(&default_root(path), command)))
}

/// Keep logs in the same working directory even as the output preview changes.
pub fn working_dir(input: Option<&Path>, custom: Option<&Path>) -> PathBuf {
    custom
        .map(Path::to_path_buf)
        .or_else(|| input.map(default_root))
        .and_then(|root| root.ancestors().find(|d| d.is_dir()).map(Path::to_path_buf))
        .unwrap_or_else(std::env::temp_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_output_replaces_the_entire_default_destination() {
        let table = Path::new("/data/spring_serval_output/serval_observe/tags.csv");
        let custom = Path::new("/exports/serval_capture");
        assert_eq!(
            destination(Some(table), "capture", None).as_deref(),
            Some(Path::new("/data/spring_serval_output/serval_capture"))
        );
        assert_eq!(
            destination(Some(table), "capture", Some(custom)).as_deref(),
            Some(custom)
        );
    }

    #[test]
    fn output_goes_next_to_the_input_and_stays_in_an_existing_root() {
        assert_eq!(
            default_root(Path::new("/data/2024_spring/")),
            Path::new("/data/2024_spring_serval_output")
        );
        assert_eq!(
            default_root(Path::new("/data/labels.csv")),
            Path::new("/data/labels_serval_output")
        );
        assert_eq!(
            default_root(Path::new(
                "/data/2024_spring_serval_output/serval_observe/tags.csv"
            )),
            Path::new("/data/2024_spring_serval_output")
        );
    }
}
