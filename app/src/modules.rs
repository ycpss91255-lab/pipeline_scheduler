use std::path::{Path, PathBuf};

use pipeline_scheduler_contract::{ModuleSpec, PipelineConfig};

use crate::StartupError;

pub fn module_dirs(config_file: &Path, config: &PipelineConfig) -> Vec<PathBuf> {
    let base = config_file.parent().unwrap_or_else(|| Path::new(""));
    config.module_paths.iter().map(|p| base.join(p)).collect()
}

pub fn collect_modules(
    found: &[(PathBuf, ModuleSpec)],
) -> Result<Vec<ModuleSpec>, Vec<StartupError>> {
    let mut dirs: Vec<&PathBuf> = Vec::new();
    let mut by_name: Vec<(&ModuleSpec, Vec<PathBuf>)> = Vec::new();
    for (dir, spec) in found {
        if dirs.contains(&dir) {
            continue;
        }
        dirs.push(dir);
        match by_name.iter_mut().find(|(m, _)| m.name == spec.name) {
            Some((_, paths)) => paths.push(dir.clone()),
            None => by_name.push((spec, vec![dir.clone()])),
        }
    }
    let errors: Vec<StartupError> = by_name
        .iter()
        .filter(|(_, paths)| paths.len() > 1)
        .map(|(m, paths)| StartupError::DuplicateModule {
            module: m.name.clone(),
            paths: paths.clone(),
        })
        .collect();
    if errors.is_empty() {
        Ok(by_name.into_iter().map(|(m, _)| m.clone()).collect())
    } else {
        Err(errors)
    }
}
