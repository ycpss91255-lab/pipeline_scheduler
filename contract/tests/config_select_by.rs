use pipeline_scheduler_contract::{check_request_params, ModuleSpec, PipelineConfig};

const BRANCHED: &str = r#"
[pipeline]
name = "demo"
mode = "on_request"
timeout_ms = 3000
select_by = "target"
default_branch = "box"

[[step]]
name = "src"
module = "camera"

[[step]]
name = "seg_box"
module = "seg"
branch = "box"

[[step]]
name = "seg_point"
module = "seg"
branch = "point"

[[step]]
name = "post"
module = "post"
after = ["seg_box", "seg_point"]
"#;

const PLAIN: &str = r#"
[pipeline]
name = "demo"
mode = "on_request"
timeout_ms = 3000

[[step]]
name = "src"
module = "camera"
"#;

fn parse(text: &str) -> PipelineConfig {
    PipelineConfig::from_toml_str(text).unwrap_or_else(|e| panic!("valid config: {e}"))
}

fn assert_parse_error_mentions(text: &str, needles: &[&str]) {
    match PipelineConfig::from_toml_str(text) {
        Ok(cfg) => panic!("must be rejected ({needles:?}), got {cfg:?}"),
        Err(e) => {
            let msg = e.to_string();
            for needle in needles {
                assert!(
                    msg.contains(needle),
                    "error {msg} should mention {needle:?}"
                );
            }
        }
    }
}

fn replaced(from: &str, to: &str) -> String {
    let text = BRANCHED.replace(from, to);
    assert_ne!(text, BRANCHED, "fixture replace must hit");
    text
}

#[test]
fn select_by_and_default_branch_are_parsed() {
    let cfg = parse(BRANCHED);
    assert_eq!(cfg.select_by.as_deref(), Some("target"));
    assert_eq!(cfg.default_branch.as_deref(), Some("box"));
}

#[test]
fn step_branch_is_parsed() {
    let cfg = parse(BRANCHED);
    let branch = |name: &str| {
        cfg.steps
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("step {name}"))
            .branch
            .clone()
    };
    assert_eq!(branch("seg_box").as_deref(), Some("box"));
    assert_eq!(branch("seg_point").as_deref(), Some("point"));
}

#[test]
fn step_without_branch_has_none() {
    let cfg = parse(BRANCHED);
    for name in ["src", "post"] {
        let step = cfg.steps.iter().find(|s| s.name == name).unwrap();
        assert_eq!(step.branch, None, "{name} has no branch");
    }
}

#[test]
fn config_without_select_by_has_none() {
    let cfg = parse(PLAIN);
    assert_eq!(cfg.select_by, None);
    assert_eq!(cfg.default_branch, None);
    assert_eq!(cfg.steps[0].branch, None);
}

#[test]
fn select_by_without_default_branch_is_rejected() {
    let text = replaced("default_branch = \"box\"\n", "");
    assert_parse_error_mentions(&text, &["default_branch"]);
}

#[test]
fn default_branch_without_matching_step_is_rejected() {
    let text = replaced("default_branch = \"box\"\n", "default_branch = \"mask\"\n");
    assert_parse_error_mentions(&text, &["default_branch", "mask"]);
}

#[test]
fn default_branch_must_match_a_step_branch_not_a_step_name() {
    let text = replaced(
        "default_branch = \"box\"\n",
        "default_branch = \"seg_box\"\n",
    );
    assert_parse_error_mentions(&text, &["default_branch", "seg_box"]);
}

#[test]
fn default_branch_matching_any_one_step_is_enough() {
    let text = replaced("default_branch = \"box\"\n", "default_branch = \"point\"\n");
    assert_eq!(parse(&text).default_branch.as_deref(), Some("point"));
}

#[test]
fn default_branch_without_select_by_is_rejected() {
    let text = replaced("select_by = \"target\"\n", "");
    assert_parse_error_mentions(&text, &["default_branch", "select_by"]);
}

#[test]
fn step_branch_without_select_by_is_rejected() {
    let text = PLAIN.replace(
        "module = \"camera\"\n",
        "module = \"camera\"\nbranch = \"box\"\n",
    );
    assert_ne!(text, PLAIN, "fixture replace must hit");
    assert_parse_error_mentions(&text, &["branch", "select_by", "src"]);
}

#[test]
fn empty_select_by_is_rejected() {
    let text = replaced("select_by = \"target\"\n", "select_by = \"\"\n");
    assert_parse_error_mentions(&text, &["select_by"]);
}

#[test]
fn empty_default_branch_is_rejected() {
    let text = replaced("default_branch = \"box\"\n", "default_branch = \"\"\n");
    assert_parse_error_mentions(&text, &["default_branch"]);
}

#[test]
fn empty_step_branch_is_rejected() {
    let text = replaced("branch = \"point\"\n", "branch = \"\"\n");
    assert_parse_error_mentions(&text, &["branch"]);
}

#[test]
fn branch_step_after_step_of_another_branch_is_rejected() {
    let text = replaced(
        "branch = \"point\"\n",
        "branch = \"point\"\nafter = [\"seg_box\"]\n",
    );
    assert_parse_error_mentions(&text, &["seg_point", "seg_box"]);
}

#[test]
fn branch_step_wired_from_step_of_another_branch_is_rejected() {
    let text =
        format!("{BRANCHED}\n[[wire]]\nfrom = \"seg_box.mask\"\nto = \"seg_point.prompt\"\n");
    assert_parse_error_mentions(&text, &["seg_point", "seg_box"]);
}

#[test]
fn branch_step_may_depend_on_step_of_the_same_branch() {
    let text = format!(
        "{BRANCHED}\n[[step]]\nname = \"refine_box\"\nmodule = \"seg\"\nbranch = \"box\"\nafter = [\"seg_box\"]\n\n[[wire]]\nfrom = \"seg_box.mask\"\nto = \"refine_box.prompt\"\n"
    );
    let cfg = parse(&text);
    assert_eq!(cfg.steps.last().unwrap().branch.as_deref(), Some("box"));
}

#[test]
fn realtime_step_with_branch_is_rejected() {
    let text = replaced(
        "module = \"camera\"\n",
        "module = \"camera\"\nmode = \"realtime\"\nbranch = \"box\"\n",
    );
    assert_parse_error_mentions(&text, &["src", "realtime", "branch"]);
}

#[test]
fn step_inheriting_realtime_mode_with_branch_is_rejected() {
    let text = replaced("mode = \"on_request\"\n", "mode = \"realtime\"\n");
    assert_parse_error_mentions(&text, &["realtime", "branch"]);
}

#[test]
fn select_by_key_counts_as_declared_request_param() {
    let cfg = parse(BRANCHED);
    let modules: Vec<ModuleSpec> = ["camera", "seg", "post"]
        .iter()
        .map(|m| {
            ModuleSpec::from_toml_str(&format!("[module]\nname = \"{m}\"\n")).expect("module.toml")
        })
        .collect();
    assert_eq!(
        check_request_params(&cfg, &modules, &["target".to_string()]),
        Ok(())
    );
    let errs = check_request_params(
        &cfg,
        &modules,
        &["target".to_string(), "colour".to_string()],
    )
    .expect_err("colour is still undeclared");
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].to_string().contains("colour"), "{}", errs[0]);
}
