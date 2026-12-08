//! Every ```toml example in doc/contract.md must be valid, and at least one
//! complete example (a config.toml plus the module.toml files it uses) must pass
//! check_wiring (issue #2 驗收: doc/contract.md 涵蓋四項並有範例).
//!
//! Convention: deliberately wrong examples use another fence language, e.g.
//! ```toml-invalid — they are skipped here.

use pipeline_scheduler_contract::{check_wiring, ModuleSpec, PipelineConfig};

const DOC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../doc/contract.md");

struct Block {
    line: usize, // 1-based line of the opening fence
    text: String,
}

fn doc() -> String {
    std::fs::read_to_string(DOC).unwrap_or_else(|e| panic!("cannot read {DOC}: {e}"))
}

/// Fenced blocks whose info string is exactly `toml`.
fn toml_blocks(doc: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut current: Option<(bool, Block)> = None; // (is_toml, block)
    for (i, line) in doc.lines().enumerate() {
        let trimmed = line.trim_start();
        match current.take() {
            None => {
                if let Some(info) = trimmed.strip_prefix("```") {
                    let lang = info.split_whitespace().next().unwrap_or("");
                    current = Some((lang == "toml", Block { line: i + 1, text: String::new() }));
                }
            }
            Some((is_toml, mut b)) => {
                if trimmed.starts_with("```") {
                    if is_toml {
                        blocks.push(b);
                    }
                } else {
                    b.text.push_str(line);
                    b.text.push('\n');
                    current = Some((is_toml, b));
                }
            }
        }
    }
    assert!(current.is_none(), "{DOC}: unterminated code fence");
    blocks
}

fn has_table(text: &str, table: &str) -> bool {
    text.lines().any(|l| l.trim() == table)
}

fn module_blocks(doc: &str) -> Vec<Block> {
    toml_blocks(doc).into_iter().filter(|b| has_table(&b.text, "[module]")).collect()
}

fn config_blocks(doc: &str) -> Vec<Block> {
    toml_blocks(doc).into_iter().filter(|b| has_table(&b.text, "[pipeline]")).collect()
}

#[test]
fn doc_has_module_and_config_examples() {
    let doc = doc();
    assert!(!module_blocks(&doc).is_empty(), "{DOC}: no ```toml block with [module]");
    assert!(!config_blocks(&doc).is_empty(), "{DOC}: no ```toml block with [pipeline]");
}

#[test]
fn every_module_example_parses() {
    let doc = doc();
    let failures: Vec<String> = module_blocks(&doc)
        .iter()
        .filter_map(|b| {
            ModuleSpec::from_toml_str(&b.text)
                .err()
                .map(|e| format!("{DOC}:{}: module.toml example does not parse: {e}", b.line))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn every_config_example_parses() {
    let doc = doc();
    let failures: Vec<String> = config_blocks(&doc)
        .iter()
        .filter_map(|b| {
            PipelineConfig::from_toml_str(&b.text)
                .err()
                .map(|e| format!("{DOC}:{}: config.toml example does not parse: {e}", b.line))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn at_least_one_complete_example_passes_check_wiring() {
    let doc = doc();
    let modules: Vec<ModuleSpec> = module_blocks(&doc)
        .iter()
        .filter_map(|b| ModuleSpec::from_toml_str(&b.text).ok())
        .collect();
    let mut report = Vec::new();
    for b in config_blocks(&doc) {
        let Ok(cfg) = PipelineConfig::from_toml_str(&b.text) else { continue };
        match check_wiring(&cfg, &modules) {
            Ok(()) => return,
            Err(errs) => report.push(format!(
                "{DOC}:{} ({}):\n  {}",
                b.line,
                cfg.name,
                errs.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n  ")
            )),
        }
    }
    panic!(
        "no config.toml example in {DOC} passes check_wiring against the doc's module.toml examples:\n{}",
        report.join("\n")
    );
}
