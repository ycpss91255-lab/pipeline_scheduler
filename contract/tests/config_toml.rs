//! scheduler config.toml parsing (issue #2, 第一刀 3; D11, D12, D14, D44).

use pipeline_scheduler_contract::{Endpoint, Mode, PipelineConfig};

const CONFIG: &str = r#"
[pipeline]
timeout_ms = 1000
name = "demo"
mode = "on_request"

[[step]]
name = "src"
module = "camera"
mode = "realtime"

[[step]]
name = "seg_a"
module = "seg"
after = ["src"]

[[wire]]
from = "src.frame"
to   = "seg_a.image"

[[output]]
name = "2d"
from = "seg_a.mask"
"#;

fn ep(step: &str, port: &str) -> Endpoint {
    Endpoint {
        step: step.into(),
        port: port.into(),
    }
}

#[test]
fn parses_pipeline_header() {
    let cfg = PipelineConfig::from_toml_str(CONFIG).expect("valid config");
    assert_eq!(cfg.name, "demo");
    assert_eq!(cfg.mode, Mode::OnRequest);
}

#[test]
fn parses_steps_and_defaults_mode_to_pipeline_mode() {
    let cfg = PipelineConfig::from_toml_str(CONFIG).expect("valid config");
    assert_eq!(cfg.steps.len(), 2);

    let src = &cfg.steps[0];
    assert_eq!(src.name, "src");
    assert_eq!(src.module, "camera");
    assert_eq!(src.mode, Mode::Realtime);
    assert!(src.after.is_empty());

    let seg = &cfg.steps[1];
    assert_eq!(seg.name, "seg_a");
    assert_eq!(seg.module, "seg");
    assert_eq!(seg.mode, Mode::OnRequest, "omitted step mode falls back to pipeline.mode");
    assert_eq!(seg.after, vec!["src".to_string()]);
}

#[test]
fn step_mode_default_follows_realtime_pipeline_too() {
    let cfg = PipelineConfig::from_toml_str(
        r#"
        [pipeline]
        timeout_ms = 1000
        name = "rt"
        mode = "realtime"

        [[step]]
        name = "a"
        module = "m"
        "#,
    )
    .expect("valid config");
    assert_eq!(cfg.mode, Mode::Realtime);
    assert_eq!(cfg.steps[0].mode, Mode::Realtime);
    assert!(cfg.wires.is_empty());
    assert!(cfg.outputs.is_empty());
}

#[test]
fn parses_wires_into_endpoints() {
    let cfg = PipelineConfig::from_toml_str(CONFIG).expect("valid config");
    assert_eq!(cfg.wires.len(), 1);
    assert_eq!(cfg.wires[0].from, ep("src", "frame"));
    assert_eq!(cfg.wires[0].to, ep("seg_a", "image"));
}

#[test]
fn parses_outputs() {
    let cfg = PipelineConfig::from_toml_str(CONFIG).expect("valid config");
    assert_eq!(cfg.outputs.len(), 1);
    assert_eq!(cfg.outputs[0].name, "2d");
    assert_eq!(cfg.outputs[0].from, ep("seg_a", "mask"));
}

#[test]
fn unknown_pipeline_mode_is_parse_error() {
    let res = PipelineConfig::from_toml_str(
        r#"
        [pipeline]
        timeout_ms = 1000
        name = "x"
        mode = "sometimes"
        "#,
    );
    assert!(res.is_err(), "pipeline.mode must be realtime|on_request: {res:?}");
}

#[test]
fn unknown_step_mode_is_parse_error() {
    let res = PipelineConfig::from_toml_str(
        r#"
        [pipeline]
        timeout_ms = 1000
        name = "x"
        mode = "realtime"

        [[step]]
        name = "a"
        module = "m"
        mode = "OnRequest"
        "#,
    );
    assert!(res.is_err(), "step.mode must be realtime|on_request: {res:?}");
}

#[test]
fn endpoint_without_dot_is_parse_error() {
    // Endpoints are "<step>.<port>".
    let res = PipelineConfig::from_toml_str(
        r#"
        [pipeline]
        timeout_ms = 1000
        name = "x"
        mode = "realtime"

        [[step]]
        name = "a"
        module = "m"

        [[wire]]
        from = "a_frame"
        to   = "a.image"
        "#,
    );
    assert!(res.is_err(), "endpoint must be <step>.<port>: {res:?}");
}

#[test]
fn step_without_module_is_parse_error() {
    let res = PipelineConfig::from_toml_str(
        r#"
        [pipeline]
        timeout_ms = 1000
        name = "x"
        mode = "realtime"

        [[step]]
        name = "a"
        "#,
    );
    assert!(res.is_err(), "step.module is required: {res:?}");
}

// ---- round 4: unknown keys and empty names are rejected ----------------------

const HEADER: &str = "[pipeline]\ntimeout_ms = 1000\nname = \"x\"\nmode = \"realtime\"\n\n[[step]]\nname = \"a\"\nmodule = \"m\"\n";

fn assert_parse_error_mentions(text: &str, key: &str) {
    match PipelineConfig::from_toml_str(text) {
        Ok(cfg) => panic!("unknown key {key:?} must be rejected, got {cfg:?}"),
        Err(e) => assert!(e.to_string().contains(key), "error {e} should mention {key:?}"),
    }
}

#[test]
fn unknown_key_in_step_is_rejected() {
    // Typo: `mod` instead of `module` (module given too, so only the extra key is wrong).
    assert_parse_error_mentions(&format!("{HEADER}mod = \"m2\"\n"), "mod");
}

#[test]
fn misspelled_after_is_rejected() {
    assert_parse_error_mentions(&format!("{HEADER}afer = [\"a\"]\n"), "afer");
}

#[test]
fn unknown_key_in_pipeline_table_is_rejected() {
    assert_parse_error_mentions(
        "[pipeline]\ntimeout_ms = 1000\nname = \"x\"\nmode = \"realtime\"\ndeadline = 5\n",
        "deadline",
    );
}

#[test]
fn plural_outputs_table_is_rejected() {
    assert_parse_error_mentions(
        &format!("{HEADER}\n[[outputs]]\nname = \"o\"\nfrom = \"a.p\"\n"),
        "outputs",
    );
}

#[test]
fn plural_wires_table_is_rejected() {
    assert_parse_error_mentions(
        &format!("{HEADER}\n[[wires]]\nfrom = \"a.p\"\nto = \"a.q\"\n"),
        "wires",
    );
}

#[test]
fn unknown_key_in_wire_is_rejected() {
    assert_parse_error_mentions(
        &format!("{HEADER}\n[[wire]]\nfrom = \"a.p\"\nto = \"a.q\"\ntopc = \"/t\"\n"),
        "topc",
    );
}

#[test]
fn unknown_key_in_output_is_rejected() {
    assert_parse_error_mentions(
        &format!("{HEADER}\n[[output]]\nname = \"o\"\nfrom = \"a.p\"\ntype = \"demo_msgs/msg/A\"\n"),
        "type",
    );
}

#[test]
fn empty_step_name_is_rejected() {
    let res = PipelineConfig::from_toml_str(
        "[pipeline]\ntimeout_ms = 1000\nname = \"x\"\nmode = \"realtime\"\n[[step]]\nname = \"\"\nmodule = \"m\"\n",
    );
    assert!(res.is_err(), "empty step name must fail: {res:?}");
}

#[test]
fn empty_step_module_is_rejected() {
    let res = PipelineConfig::from_toml_str(
        "[pipeline]\ntimeout_ms = 1000\nname = \"x\"\nmode = \"realtime\"\n[[step]]\nname = \"a\"\nmodule = \"\"\n",
    );
    assert!(res.is_err(), "empty step module must fail: {res:?}");
}

#[test]
fn empty_output_name_is_rejected() {
    let res = PipelineConfig::from_toml_str(&format!(
        "{HEADER}\n[[output]]\nname = \"\"\nfrom = \"a.p\"\n"
    ));
    assert!(res.is_err(), "empty output name must fail: {res:?}");
}

#[test]
fn endpoint_with_empty_step_or_port_is_rejected() {
    for (from, to) in [(".p", "a.q"), ("a.", "a.q"), ("a.p", ".q"), ("a.p", "a.")] {
        let res = PipelineConfig::from_toml_str(&format!(
            "{HEADER}\n[[wire]]\nfrom = \"{from}\"\nto = \"{to}\"\n"
        ));
        assert!(res.is_err(), "endpoint {from:?} -> {to:?} must fail: {res:?}");
    }
    let res = PipelineConfig::from_toml_str(&format!(
        "{HEADER}\n[[output]]\nname = \"o\"\nfrom = \"a.\"\n"
    ));
    assert!(res.is_err(), "output endpoint with empty port must fail: {res:?}");
}

#[test]
fn empty_pipeline_name_is_rejected() {
    // `Run.pipeline` selects by this name, so it must not be empty.
    match PipelineConfig::from_toml_str("[pipeline]\ntimeout_ms = 1000\nname = \"\"\nmode = \"realtime\"\n") {
        Ok(cfg) => panic!("empty [pipeline].name must fail, got {cfg:?}"),
        Err(e) => assert!(e.to_string().contains("[pipeline].name"), "error {e} should name the key"),
    }
}
