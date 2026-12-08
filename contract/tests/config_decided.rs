//! config.toml parsing for the #2 decisions (2026-12-08): G5 timeouts,
//! G13 `[modules] paths`, G1 `[[input]]`, G2 `[[wire]] topic`, G16 message types.

use pipeline_scheduler_contract::{Endpoint, ParseError, PipelineConfig};

fn ep(step: &str, port: &str) -> Endpoint {
    Endpoint { step: step.into(), port: port.into() }
}

const BASE: &str = r#"
[pipeline]
name = "demo"
mode = "on_request"
timeout_ms = 3000

[modules]
paths = ["modules/camera", "modules/seg"]

[[step]]
name = "src"
module = "camera"
mode = "realtime"

[[step]]
name = "seg_a"
module = "seg"
timeout_ms = 500

[[input]]
name = "prompt_a"
topic = "/prompts/a"
type = "demo_msgs/msg/Prompt"
to = "seg_a.prompt"

[[wire]]
from = "src.frame"
to   = "seg_a.image"

[[wire]]
from = "src.frame"
to   = "seg_b.image"
topic = "/custom/frame"

[[output]]
name = "2d"
from = "seg_a.mask"
"#;

fn parse(text: &str) -> PipelineConfig {
    PipelineConfig::from_toml_str(text).unwrap_or_else(|e| panic!("valid config: {e}"))
}

fn assert_parse_error_mentions(text: &str, needle: &str) {
    match PipelineConfig::from_toml_str(text) {
        Ok(cfg) => panic!("must be rejected ({needle:?}), got {cfg:?}"),
        Err(e) => assert!(e.to_string().contains(needle), "error {e} should mention {needle:?}"),
    }
}

// ---- G5: timeouts --------------------------------------------------------------

#[test]
fn pipeline_timeout_ms_is_parsed() {
    assert_eq!(parse(BASE).timeout_ms, 3000);
}

#[test]
fn pipeline_timeout_ms_is_required() {
    let text = BASE.replace("timeout_ms = 3000\n", "");
    assert_ne!(text, BASE, "fixture replace must hit");
    assert_parse_error_mentions(&text, "timeout_ms");
}

#[test]
fn step_timeout_ms_is_optional() {
    let cfg = parse(BASE);
    assert_eq!(cfg.steps[0].timeout_ms, None, "src has no timeout_ms");
    assert_eq!(cfg.steps[1].timeout_ms, Some(500));
}

#[test]
fn zero_pipeline_timeout_ms_is_rejected() {
    // 0 is not a timeout (same rule as the core); Run.deadline_ms = 0 means "use this".
    let text = BASE.replace("timeout_ms = 3000\n", "timeout_ms = 0\n");
    assert_ne!(text, BASE, "fixture replace must hit");
    assert_parse_error_mentions(&text, "timeout_ms");
}

#[test]
fn zero_step_timeout_ms_is_rejected() {
    let text = BASE.replace("timeout_ms = 500\n", "timeout_ms = 0\n");
    assert_ne!(text, BASE, "fixture replace must hit");
    assert_parse_error_mentions(&text, "timeout_ms");
}

// ---- G13: [modules] paths --------------------------------------------------------

#[test]
fn modules_paths_are_parsed() {
    assert_eq!(
        parse(BASE).module_paths,
        vec!["modules/camera".to_string(), "modules/seg".to_string()]
    );
}

#[test]
fn modules_table_is_optional() {
    // The crate API takes parsed ModuleSpecs, so a config without [modules] still parses.
    let text = BASE.replace("[modules]\npaths = [\"modules/camera\", \"modules/seg\"]\n", "");
    assert_ne!(text, BASE, "fixture replace must hit");
    assert!(parse(&text).module_paths.is_empty());
}

#[test]
fn unknown_key_in_modules_table_is_rejected() {
    let text = BASE.replace("[modules]\n", "[modules]\nroot = \"x\"\n");
    assert_parse_error_mentions(&text, "root");
}

// ---- G1: [[input]] -----------------------------------------------------------------

#[test]
fn external_inputs_are_parsed() {
    let cfg = parse(BASE);
    assert_eq!(cfg.inputs.len(), 1);
    let input = &cfg.inputs[0];
    assert_eq!(input.name, "prompt_a");
    assert_eq!(input.topic, "/prompts/a");
    assert_eq!(input.ty, "demo_msgs/msg/Prompt");
    assert_eq!(input.to, ep("seg_a", "prompt"));
}

#[test]
fn input_with_bad_endpoint_is_rejected() {
    let text = BASE.replace("to = \"seg_a.prompt\"", "to = \"seg_a_prompt\"");
    assert_ne!(text, BASE, "fixture replace must hit");
    assert!(PipelineConfig::from_toml_str(&text).is_err());
}

#[test]
fn input_missing_field_is_rejected() {
    for field in ["name = \"prompt_a\"\n", "topic = \"/prompts/a\"\n", "type = \"demo_msgs/msg/Prompt\"\n"] {
        let text = BASE.replace(field, "");
        assert_ne!(text, BASE, "fixture replace must hit: {field}");
        assert!(PipelineConfig::from_toml_str(&text).is_err(), "[[input]] without {field:?} must fail");
    }
}

#[test]
fn input_empty_name_or_topic_is_rejected() {
    for (from, to) in [("name = \"prompt_a\"", "name = \"\""), ("topic = \"/prompts/a\"", "topic = \"\"")] {
        let text = BASE.replace(from, to);
        assert_ne!(text, BASE, "fixture replace must hit");
        assert!(PipelineConfig::from_toml_str(&text).is_err(), "{to} must fail");
    }
}

#[test]
fn unknown_key_in_input_is_rejected() {
    let text = BASE.replace("to = \"seg_a.prompt\"", "to = \"seg_a.prompt\"\nqos = \"reliable\"");
    assert_parse_error_mentions(&text, "qos");
}

#[test]
fn input_type_must_be_pkg_msg_type() {
    // G16 applies to every message type in config.toml too.
    for ty in ["demo_msgs/Prompt", "demo_msgs/srv/Prompt", "demo_msgs/msg/"] {
        let text = BASE.replace("type = \"demo_msgs/msg/Prompt\"", &format!("type = \"{ty}\""));
        match PipelineConfig::from_toml_str(&text) {
            Ok(cfg) => panic!("[[input]] type {ty:?} must fail, got {cfg:?}"),
            Err(e) => {
                assert!(matches!(&e, ParseError::MsgType(t) if t == ty), "{ty:?}: got {e:?}");
                assert!(e.to_string().contains(ty), "error {e} should contain {ty:?}");
            }
        }
    }
}

// ---- G2: [[wire]] topic --------------------------------------------------------------

#[test]
fn wire_topic_is_optional() {
    let cfg = parse(BASE);
    assert_eq!(cfg.wires[0].topic, None);
    assert_eq!(cfg.wires[1].topic.as_deref(), Some("/custom/frame"));
}

#[test]
fn empty_wire_topic_is_rejected() {
    let text = BASE.replace("topic = \"/custom/frame\"", "topic = \"\"");
    assert!(PipelineConfig::from_toml_str(&text).is_err(), "empty wire topic must fail");
}
