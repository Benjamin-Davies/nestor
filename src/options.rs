use std::path::Path;

use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializationOptions {
    #[serde(default)]
    ignore_components: Vec<String>,
}

pub struct GlobalsOptions {
    ignore_components: Vec<String>,
}

impl GlobalsOptions {
    pub fn new(options: &InitializationOptions) -> Self {
        let mut ignore_components = options.ignore_components.clone();
        ignore_components.extend(
            ["dist", "build", "out", "output", "target"]
                .into_iter()
                .map(str::to_owned),
        );
        ignore_components.sort();
        ignore_components.dedup();

        Self { ignore_components }
    }

    pub fn ignore_path(&self, path: &Path) -> bool {
        if let Some(file_name) = path.file_name().and_then(|s| s.to_str()) {
            file_name.starts_with(".") || self.ignore_components.iter().any(|c| file_name == c)
        } else {
            false
        }
    }
}
