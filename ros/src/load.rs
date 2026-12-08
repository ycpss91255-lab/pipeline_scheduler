//! Startup: read every config.toml and the module.toml of its `[modules]
//! paths` directories, then check all of them and build the core scheduler.
//! Every problem is collected, so the node can list them all and refuse to start.

use std::fs;
use std::path::{Path, PathBuf};

use pipeline_scheduler_app::{build_scheduler, collect_modules, module_dirs, StartupWarning};
use pipeline_scheduler_contract::{ModuleSpec, PipelineConfig};
use pipeline_scheduler_core::Scheduler;

/// What a successful startup gives.
pub struct Loaded {
    pub configs: Vec<PipelineConfig>,
    pub scheduler: Scheduler,
    pub warnings: Vec<StartupWarning>,
}

/// Load `config_files` with topic names under `ns`. `Err` holds every
/// error, one line each.
pub fn load(config_files: &[PathBuf], ns: &str) -> Result<Loaded, Vec<String>> {
    let mut errors = Vec::new();
    let mut configs = Vec::new();
    let mut found: Vec<(PathBuf, ModuleSpec)> = Vec::new();
    for file in config_files {
        let config = match read(file).and_then(|t| PipelineConfig::from_toml_str(&t).map_err(|e| e.to_string())) {
            Ok(c) => c,
            Err(e) => {
                errors.push(format!("config {}: {e}", file.display()));
                continue;
            }
        };
        for dir in module_dirs(file, &config) {
            let path = dir.join("module.toml");
            match read(&path).and_then(|t| ModuleSpec::from_toml_str(&t).map_err(|e| e.to_string())) {
                Ok(spec) => found.push((dir, spec)),
                Err(e) => errors.push(format!("module {}: {e}", path.display())),
            }
        }
        configs.push(config);
    }
    let modules = match collect_modules(&found) {
        Ok(m) => m,
        Err(errs) => {
            errors.extend(errs.iter().map(ToString::to_string));
            Vec::new()
        }
    };
    if !errors.is_empty() {
        return Err(errors);
    }
    match build_scheduler(&configs, &modules, ns) {
        Ok((scheduler, warnings)) => Ok(Loaded { configs, scheduler, warnings }),
        Err(report) => Err(report.errors.iter().map(ToString::to_string).collect()),
    }
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}
