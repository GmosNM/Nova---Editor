use crate::settings::{
    RunConfiguration, RunConfigurationKind, TaskDefinition,
};
use regex::Regex;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use serde::{Deserialize, Serialize};


mod detect;
mod matcher;
mod process;
mod variables;
#[cfg(test)]
mod tests;

pub use detect::*;
pub use matcher::*;
pub use process::*;
pub use variables::*;

pub fn task_input_map(
    configuration: &RunConfiguration,
    values: &HashMap<String, String>,
) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for input in &configuration.inputs {
        let value = values
            .get(&input.id)
            .cloned()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| input.default.clone());
        map.insert(input.id.clone(), value);
    }
    map
}
