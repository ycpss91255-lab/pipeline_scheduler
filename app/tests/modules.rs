//! Finding module.toml files (G13) and merging them over several configs.
//!
//! - `module_dirs(config_file, config)`: each `[modules] paths` entry is a
//!   directory holding `module.toml`, relative to the directory of the
//!   config file (an absolute path stays as it is); config order.
//! - `collect_modules(found)`: `found` is every (module directory, parsed
//!   module.toml) the node read, over all configs, in order. The same
//!   directory listed by several configs is loaded once. Two different
//!   directories declaring the same `[module].name` is a startup error
//!   `StartupError::DuplicateModule { module, paths }` (paths in first-seen
//!   order); every such module is reported.

use std::path::{Path, PathBuf};

use pipeline_scheduler_app::{collect_modules, module_dirs, StartupError};
use pipeline_scheduler_contract::{ModuleSpec, PipelineConfig};

fn config(paths: &[&str]) -> PipelineConfig {
    let list = paths.iter().map(|p| format!("{p:?}")).collect::<Vec<_>>().join(", ");
    PipelineConfig::from_toml_str(&format!(
        r#"
        [pipeline]
        name = "p"
        mode = "on_request"
        timeout_ms = 100

        [modules]
        paths = [{list}]
        "#
    ))
    .expect("config.toml")
}

fn module(name: &str) -> ModuleSpec {
    ModuleSpec::from_toml_str(&format!("[module]\nname = \"{name}\"\n")).expect("module.toml")
}

fn found(entries: &[(&str, &str)]) -> Vec<(PathBuf, ModuleSpec)> {
    entries.iter().map(|(dir, name)| (PathBuf::from(dir), module(name))).collect()
}

fn names(modules: &[ModuleSpec]) -> Vec<&str> {
    modules.iter().map(|m| m.name.as_str()).collect()
}

#[test]
fn module_dirs_are_relative_to_the_config_file() {
    let dirs = module_dirs(Path::new("/work/cfg/vision.toml"), &config(&["modules/cam", "../shared/seg"]));
    assert_eq!(dirs, vec![PathBuf::from("/work/cfg/modules/cam"), PathBuf::from("/work/cfg/../shared/seg")]);
}

#[test]
fn absolute_module_dir_is_kept() {
    let dirs = module_dirs(Path::new("/work/cfg/vision.toml"), &config(&["/opt/modules/cam"]));
    assert_eq!(dirs, vec![PathBuf::from("/opt/modules/cam")]);
}

#[test]
fn config_without_modules_has_no_dirs() {
    assert!(module_dirs(Path::new("/work/cfg/vision.toml"), &config(&[])).is_empty());
}

#[test]
fn distinct_modules_are_all_kept_in_order() {
    let modules = collect_modules(&found(&[("/m/cam", "cam"), ("/m/seg", "seg")])).expect("no duplicate");
    assert_eq!(names(&modules), vec!["cam", "seg"]);
}

#[test]
fn same_directory_from_several_configs_is_loaded_once() {
    let modules =
        collect_modules(&found(&[("/m/cam", "cam"), ("/m/seg", "seg"), ("/m/cam", "cam")])).expect("no duplicate");
    assert_eq!(names(&modules), vec!["cam", "seg"]);
}

#[test]
fn same_module_name_in_two_directories_is_an_error() {
    let errors = collect_modules(&found(&[("/a/cam", "cam"), ("/m/seg", "seg"), ("/b/cam", "cam")]))
        .expect_err("duplicate module name");
    assert_eq!(
        errors,
        vec![StartupError::DuplicateModule {
            module: "cam".into(),
            paths: vec![PathBuf::from("/a/cam"), PathBuf::from("/b/cam")],
        }]
    );
}

#[test]
fn every_duplicate_module_is_reported_once_with_all_its_paths() {
    let errors = collect_modules(&found(&[
        ("/a/cam", "cam"),
        ("/a/seg", "seg"),
        ("/b/cam", "cam"),
        ("/a/cam", "cam"),
        ("/c/cam", "cam"),
        ("/b/seg", "seg"),
    ]))
    .expect_err("duplicate module names");
    assert_eq!(
        errors,
        vec![
            StartupError::DuplicateModule {
                module: "cam".into(),
                paths: vec![PathBuf::from("/a/cam"), PathBuf::from("/b/cam"), PathBuf::from("/c/cam")],
            },
            StartupError::DuplicateModule {
                module: "seg".into(),
                paths: vec![PathBuf::from("/a/seg"), PathBuf::from("/b/seg")],
            },
        ]
    );
}

#[test]
fn duplicate_module_error_lists_both_paths() {
    let errors = collect_modules(&found(&[("/a/cam", "cam"), ("/b/cam", "cam")])).expect_err("duplicate");
    let text = errors[0].to_string();
    assert!(text.contains("cam") && text.contains("/a/cam") && text.contains("/b/cam"), "{text}");
}
