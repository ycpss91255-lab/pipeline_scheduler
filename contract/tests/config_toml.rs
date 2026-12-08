//! scheduler config.toml parsing (issue #2, 第一刀 3; D11, D12, D14, D44).

use pipeline_scheduler_contract::{Endpoint, Mode, PipelineConfig};

const CONFIG: &str = r#"
[pipeline]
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
        name = "x"
        mode = "realtime"

        [[step]]
        name = "a"
        "#,
    );
    assert!(res.is_err(), "step.module is required: {res:?}");
}
