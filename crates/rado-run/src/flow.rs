//! Flows: bots, and work on their rows (spec section 11).

use std::path::Path;

/// Gives [`rado_bot::Flow::parse`] the bots of a flow whose file is in `folder`. None can be
/// elsewhere, also not by a link (FLW-4).
pub fn bots_in(folder: &Path) -> impl FnMut(&str) -> Result<String, String> {
    // The folder of `flow.json` has an empty path.
    let folder = match folder.as_os_str().is_empty() {
        true => Path::new("."),
        false => folder,
    };
    let folder = folder.to_owned();
    move |path| {
        let within = folder.canonicalize().map_err(|e| e.to_string())?;
        let file = within.join(path).canonicalize();
        let file = file.map_err(|e| e.to_string())?;
        if !file.starts_with(&within) {
            return Err("it is a link to a file outside the flow's folder".into());
        }
        std::fs::read_to_string(file).map_err(|e| e.to_string())
    }
}
