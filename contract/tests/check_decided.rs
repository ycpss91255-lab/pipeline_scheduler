//! Checks for the #2 decisions (2026-12-08): G1 `[[input]]` wiring, G2 topic
//! names, G3 wiring table, G14 unused-step warning, G15 mode rule, and
//! request parameters (`Run.params` vs module `[request_params]`).

use pipeline_scheduler_contract::{
    check_pipeline, check_request_params, check_topics, check_wiring, wire_topics, wiring_table,
    Endpoint, ModuleSpec, PipelineConfig, Ref, RequestParamError, WiringEntry, WiringError, WiringWarning,
};

const NS: &str = "vision";

fn modules() -> Vec<ModuleSpec> {
    [
        r#"
        [module]
        name = "camera"
        [[outputs]]
        port = "frame"
        type = "demo_msgs/msg/Frame"
        "#,
        r#"
        [module]
        name = "seg"
        [request_params]
        keys = ["seg_threshold"]
        [[inputs]]
        port = "image"
        type = "demo_msgs/msg/Frame"
        [[inputs]]
        port = "prompt"
        type = "demo_msgs/msg/Prompt"
        [[outputs]]
        port = "mask"
        type = "demo_msgs/msg/Mask"
        "#,
        r#"
        [module]
        name = "cmp"
        [request_params]
        keys = ["storage_level"]
        [[inputs]]
        port = "left"
        type = "demo_msgs/msg/Mask"
        [[inputs]]
        port = "right"
        type = "demo_msgs/msg/Mask"
        [[outputs]]
        port = "result"
        type = "demo_msgs/msg/Result"
        "#,
        r#"
        [module]
        name = "unused_mod"
        [request_params]
        keys = ["only_unused"]
        [[inputs]]
        port = "result"
        type = "demo_msgs/msg/Result"
        "#,
    ]
    .iter()
    .map(|s| ModuleSpec::from_toml_str(s).expect("fixture module.toml"))
    .collect()
}

/// Two step instances of `seg` (sets A/B), each with its own prompt input.
/// Wires (0-based): 0 src->seg_a.image, 1 src->seg_b.image, 2 seg_a->cmp.left, 3 seg_b->cmp.right.
const CONFIG: &str = r#"
[pipeline]
name = "demo"
mode = "on_request"
timeout_ms = 3000

[[step]]
name = "src"
module = "camera"
mode = "realtime"

[[step]]
name = "seg_a"
module = "seg"

[[step]]
name = "seg_b"
module = "seg"

[[step]]
name = "cmp"
module = "cmp"

[[input]]
name = "prompt_a"
topic = "/prompts/a"
type = "demo_msgs/msg/Prompt"
to = "seg_a.prompt"

[[input]]
name = "prompt_b"
topic = "/prompts/b"
type = "demo_msgs/msg/Prompt"
to = "seg_b.prompt"

[[wire]]
from = "src.frame"
to   = "seg_a.image"

[[wire]]
from = "src.frame"
to   = "seg_b.image"

[[wire]]
from = "seg_a.mask"
to   = "cmp.left"

[[wire]]
from = "seg_b.mask"
to   = "cmp.right"

[[output]]
name = "2d"
from = "cmp.result"
"#;

fn cfg(text: &str) -> PipelineConfig {
    PipelineConfig::from_toml_str(text).unwrap_or_else(|e| panic!("fixture config.toml: {e}"))
}

fn replaced(from: &str, to: &str) -> String {
    let text = CONFIG.replace(from, to);
    assert_ne!(text, CONFIG, "fixture replace must hit: {from:?}");
    text
}

fn errors(text: &str) -> Vec<WiringError> {
    check_wiring(&cfg(text), &modules()).expect_err("wiring check should fail")
}

// ---- G1: [[input]] -----------------------------------------------------------------

#[test]
fn inputs_count_as_wired() {
    assert_eq!(check_wiring(&cfg(CONFIG), &modules()), Ok(()));
}

#[test]
fn without_input_the_port_is_unconnected() {
    let text = replaced(
        "[[input]]\nname = \"prompt_b\"\ntopic = \"/prompts/b\"\ntype = \"demo_msgs/msg/Prompt\"\nto = \"seg_b.prompt\"\n",
        "",
    );
    let errs = errors(&text);
    assert_eq!(
        errs,
        vec![WiringError::UnconnectedInput { step: "seg_b".into(), port: "prompt".into() }]
    );
}

#[test]
fn input_type_mismatch_names_input_and_target() {
    let text = replaced(
        "type = \"demo_msgs/msg/Prompt\"\nto = \"seg_b.prompt\"",
        "type = \"demo_msgs/msg/Frame\"\nto = \"seg_b.prompt\"",
    );
    let errs = errors(&text);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        matches!(
            &errs[0],
            WiringError::InputTypeMismatch { input, input_type, to_step, to_port, to_type }
                if input == "prompt_b"
                    && input_type == "demo_msgs/msg/Frame"
                    && to_step == "seg_b"
                    && to_port == "prompt"
                    && to_type == "demo_msgs/msg/Prompt"
        ),
        "{errs:?}"
    );
    let msg = errs[0].to_string();
    for needle in ["prompt_b", "seg_b", "prompt", "demo_msgs/msg/Frame", "demo_msgs/msg/Prompt"] {
        assert!(msg.contains(needle), "{msg:?} should mention {needle:?}");
    }
}

#[test]
fn input_to_unknown_step_is_error_at_input() {
    let errs = errors(&replaced("to = \"seg_b.prompt\"", "to = \"ghost.prompt\""));
    assert!(
        errs.iter().any(|e| matches!(
            e,
            WiringError::UnknownStep { step, at: Ref::Input { name } } if step == "ghost" && name == "prompt_b"
        )),
        "{errs:?}"
    );
    assert!(
        errs.iter().any(|e| e.to_string().contains("prompt_b")),
        "location must name the input: {errs:?}"
    );
}

#[test]
fn input_to_unknown_port_is_error_at_input() {
    let errs = errors(&replaced("to = \"seg_b.prompt\"", "to = \"seg_b.hint\""));
    assert!(
        errs.iter().any(|e| matches!(
            e,
            WiringError::UnknownInputPort { step, port, at: Ref::Input { name } }
                if step == "seg_b" && port == "hint" && name == "prompt_b"
        )),
        "{errs:?}"
    );
}

#[test]
fn input_into_output_port_is_unknown_input_port() {
    let errs = errors(&replaced("to = \"seg_b.prompt\"", "to = \"seg_b.mask\""));
    assert!(
        errs.iter().any(|e| matches!(
            e,
            WiringError::UnknownInputPort { step, port, at: Ref::Input { .. } } if step == "seg_b" && port == "mask"
        )),
        "{errs:?}"
    );
}

#[test]
fn port_fed_by_both_wire_and_input_is_duplicate() {
    let text = replaced("to = \"seg_b.prompt\"", "to = \"seg_b.image\"");
    // prompt_b now also feeds seg_b.image (already fed by wire 1); its type is set to
    // Frame so the type matches and only the duplicate (plus seg_b.prompt unconnected) is left.
    let text = text.replace(
        "type = \"demo_msgs/msg/Prompt\"\nto = \"seg_b.image\"",
        "type = \"demo_msgs/msg/Frame\"\nto = \"seg_b.image\"",
    );
    let errs = errors(&text);
    assert!(
        errs.contains(&WiringError::DuplicateInput { step: "seg_b".into(), port: "image".into() }),
        "{errs:?}"
    );
}

#[test]
fn display_of_input_ref_names_the_input() {
    assert!(Ref::Input { name: "prompt_x".into() }.to_string().contains("prompt_x"));
}

// ---- G2: topic names ---------------------------------------------------------------

#[test]
fn default_wire_topic_is_ns_pipeline_producer_step_and_port() {
    let topics = wire_topics(&cfg(CONFIG), NS);
    assert_eq!(
        topics,
        vec![
            "/vision/demo/src/frame".to_string(),
            "/vision/demo/src/frame".to_string(),
            "/vision/demo/seg_a/mask".to_string(),
            "/vision/demo/seg_b/mask".to_string(),
        ],
        "one topic per [[wire]], in config order; fan-out shares the producer's topic"
    );
}

#[test]
fn wire_topic_override_is_used() {
    let text = replaced(
        "from = \"seg_a.mask\"\nto   = \"cmp.left\"",
        "from = \"seg_a.mask\"\nto   = \"cmp.left\"\ntopic = \"/custom/mask_a\"",
    );
    let topics = wire_topics(&cfg(&text), NS);
    assert_eq!(topics[2], "/custom/mask_a");
    assert_eq!(topics[3], "/vision/demo/seg_b/mask");
}

// One output port has exactly one topic (ps-lead, round 2): every wire from the
// same output must agree on its topic (all the same override, or none).

const W0: &str = "from = \"src.frame\"\nto   = \"seg_a.image\"";
const W1: &str = "from = \"src.frame\"\nto   = \"seg_b.image\"";

/// CONFIG with wire 0 / wire 1 (both from src.frame) given these topics.
fn fan_out_topics(t0: Option<&str>, t1: Option<&str>) -> String {
    let mut text = CONFIG.to_string();
    for (w, t) in [(W0, t0), (W1, t1)] {
        if let Some(t) = t {
            assert!(text.contains(w), "fixture must contain {w:?}");
            text = text.replace(w, &format!("{w}\ntopic = \"{t}\""));
        }
    }
    text
}

fn topic_conflict(errs: &[WiringError]) -> (String, String, Vec<Option<String>>) {
    let hits: Vec<_> = errs
        .iter()
        .filter_map(|e| match e {
            WiringError::ConflictingTopics { step, port, topics } => {
                let mut topics = topics.clone();
                topics.sort();
                Some((step.clone(), port.clone(), topics))
            }
            _ => None,
        })
        .collect();
    assert_eq!(hits.len(), 1, "expected one ConflictingTopics: {errs:?}");
    hits.into_iter().next().unwrap()
}

#[test]
fn fan_out_with_one_overridden_wire_is_conflict() {
    // `None` stands for "no override" (the default topic; ns is not known to check_wiring).
    let errs = errors(&fan_out_topics(None, Some("/custom/frame_b")));
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(
        topic_conflict(&errs),
        ("src".into(), "frame".into(), vec![None, Some("/custom/frame_b".into())])
    );
    let msg = errs[0].to_string();
    for needle in ["src", "frame", "/custom/frame_b"] {
        assert!(msg.contains(needle), "{msg:?} should mention {needle:?}");
    }
}

#[test]
fn fan_out_with_different_overrides_is_conflict() {
    let errs = errors(&fan_out_topics(Some("/custom/a"), Some("/custom/b")));
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(
        topic_conflict(&errs),
        (
            "src".into(),
            "frame".into(),
            vec![Some("/custom/a".into()), Some("/custom/b".into())]
        )
    );
    let msg = errs[0].to_string();
    for needle in ["src", "frame", "/custom/a", "/custom/b"] {
        assert!(msg.contains(needle), "{msg:?} should mention {needle:?}");
    }
}

#[test]
fn fan_out_with_same_override_passes() {
    let config = cfg(&fan_out_topics(Some("/custom/frame"), Some("/custom/frame")));
    assert_eq!(check_wiring(&config, &modules()), Ok(()));
    let topics = wire_topics(&config, NS);
    assert_eq!(topics[0], "/custom/frame");
    assert_eq!(topics[1], "/custom/frame");
    let table = wiring_table(&config, NS);
    let hits: Vec<_> = table.iter().filter(|e| e.step == "src" && e.port == "frame").collect();
    assert_eq!(hits, vec![&entry("src", "frame", "/custom/frame")], "{table:?}");
    assert!(table.contains(&entry("seg_a", "image", "/custom/frame")), "{table:?}");
    assert!(table.contains(&entry("seg_b", "image", "/custom/frame")), "{table:?}");
}

#[test]
fn fan_out_without_override_passes_with_one_table_entry() {
    let config = cfg(CONFIG);
    assert_eq!(check_wiring(&config, &modules()), Ok(()));
    let table = wiring_table(&config, NS);
    let hits: Vec<_> = table.iter().filter(|e| e.step == "src" && e.port == "frame").collect();
    assert_eq!(hits, vec![&entry("src", "frame", "/vision/demo/src/frame")], "{table:?}");
}

#[test]
fn display_of_conflicting_topics_marks_default() {
    let msg = WiringError::ConflictingTopics {
        step: "s".into(),
        port: "p".into(),
        topics: vec![None, Some("/x".into())],
    }
    .to_string();
    assert!(msg.contains("s") && msg.contains("p") && msg.contains("/x"), "{msg:?}");
    assert!(msg.contains("default"), "no-override wire should show as default: {msg:?}");
}

// ---- topic uniqueness (ps-lead, round 3) -------------------------------------------
// Two different output ports must not end up on one topic, and no output port may
// publish on an [[input]] topic. Default topics depend on ns, so this check takes ns:
// check_topics(config, ns).

/// Wires (0-based): 2 = seg_a.mask -> cmp.left, 3 = seg_b.mask -> cmp.right.
const W2: &str = "from = \"seg_a.mask\"\nto   = \"cmp.left\"";
const W3: &str = "from = \"seg_b.mask\"\nto   = \"cmp.right\"";

fn with_topic(text: &str, wire: &str, topic: &str) -> String {
    assert!(text.contains(wire), "fixture must contain {wire:?}");
    text.replace(wire, &format!("{wire}\ntopic = \"{topic}\""))
}

fn endpoint(step: &str, port: &str) -> Endpoint {
    Endpoint { step: step.into(), port: port.into() }
}

fn topic_errors(text: &str) -> Vec<WiringError> {
    check_topics(&cfg(text), NS).expect_err("topic check should fail")
}

/// The single TopicCollision in `errs`, as (topic, the two ports sorted).
fn collision(errs: &[WiringError]) -> (String, Vec<Endpoint>) {
    assert_eq!(errs.len(), 1, "{errs:?}");
    match &errs[0] {
        WiringError::TopicCollision { topic, first, second } => {
            let mut ports = vec![first.clone(), second.clone()];
            ports.sort_by(|a, b| (&a.step, &a.port).cmp(&(&b.step, &b.port)));
            (topic.clone(), ports)
        }
        other => panic!("expected TopicCollision, got {other:?}"),
    }
}

#[test]
fn clean_config_has_unique_topics() {
    assert_eq!(check_topics(&cfg(CONFIG), NS), Ok(()));
}

#[test]
fn two_outputs_overridden_to_same_topic_is_error() {
    let text = with_topic(&with_topic(CONFIG, W2, "/shared"), W3, "/shared");
    let errs = topic_errors(&text);
    assert_eq!(
        collision(&errs),
        ("/shared".into(), vec![endpoint("seg_a", "mask"), endpoint("seg_b", "mask")])
    );
    let msg = errs[0].to_string();
    for needle in ["seg_a.mask", "seg_b.mask", "/shared"] {
        assert!(msg.contains(needle), "{msg:?} should mention {needle:?}");
    }
}

#[test]
fn override_hitting_another_ports_default_is_error() {
    let text = with_topic(CONFIG, W2, "/vision/demo/seg_b/mask");
    let errs = topic_errors(&text);
    assert_eq!(
        collision(&errs),
        (
            "/vision/demo/seg_b/mask".into(),
            vec![endpoint("seg_a", "mask"), endpoint("seg_b", "mask")]
        )
    );
}

#[test]
fn default_collision_depends_on_ns() {
    // Same override, but with ns "other" the default of seg_b.mask is /other/demo/seg_b/mask.
    let text = with_topic(CONFIG, W2, "/vision/demo/seg_b/mask");
    assert_eq!(check_topics(&cfg(&text), "other"), Ok(()));
}

#[test]
fn override_hitting_output_only_port_default_is_error() {
    // cmp.result is used only by [[output]]; its topic is still its default.
    let text = with_topic(CONFIG, W2, "/vision/demo/cmp/result");
    let errs = topic_errors(&text);
    assert_eq!(
        collision(&errs),
        (
            "/vision/demo/cmp/result".into(),
            vec![endpoint("cmp", "result"), endpoint("seg_a", "mask")]
        )
    );
}

#[test]
fn output_topic_equal_to_input_topic_is_error() {
    let text = with_topic(CONFIG, W2, "/prompts/a");
    let errs = topic_errors(&text);
    assert_eq!(
        errs,
        vec![WiringError::OutputTopicIsInput {
            step: "seg_a".into(),
            port: "mask".into(),
            topic: "/prompts/a".into(),
            input: "prompt_a".into(),
        }]
    );
    let msg = errs[0].to_string();
    for needle in ["seg_a.mask", "/prompts/a", "prompt_a"] {
        assert!(msg.contains(needle), "{msg:?} should mention {needle:?}");
    }
}

#[test]
fn same_port_on_one_override_is_not_a_collision() {
    // One port, one topic, used by its wire and by an [[output]]: no collision with itself.
    let text = with_topic(CONFIG, W2, "/custom/mask_a");
    let text = format!("{text}\n[[output]]\nname = \"mask_a\"\nfrom = \"seg_a.mask\"\n");
    assert_eq!(check_topics(&cfg(&text), NS), Ok(()));
}

// ---- G3: wiring table ----------------------------------------------------------------

fn entry(step: &str, port: &str, topic: &str) -> WiringEntry {
    WiringEntry { step: step.into(), port: port.into(), topic: topic.into() }
}

fn sorted(mut v: Vec<WiringEntry>) -> Vec<WiringEntry> {
    v.sort_by(|a, b| (&a.step, &a.port, &a.topic).cmp(&(&b.step, &b.port, &b.topic)));
    v
}

#[test]
fn wiring_table_has_one_entry_per_connected_port() {
    let table = wiring_table(&cfg(CONFIG), NS);
    let expected = vec![
        // outputs feeding wires (once each, even with fan-out)
        entry("src", "frame", "/vision/demo/src/frame"),
        entry("seg_a", "mask", "/vision/demo/seg_a/mask"),
        entry("seg_b", "mask", "/vision/demo/seg_b/mask"),
        // inputs fed by wires
        entry("seg_a", "image", "/vision/demo/src/frame"),
        entry("seg_b", "image", "/vision/demo/src/frame"),
        entry("cmp", "left", "/vision/demo/seg_a/mask"),
        entry("cmp", "right", "/vision/demo/seg_b/mask"),
        // inputs fed by [[input]] (external topic)
        entry("seg_a", "prompt", "/prompts/a"),
        entry("seg_b", "prompt", "/prompts/b"),
        // output port used only by [[output]] (no wire): default topic
        entry("cmp", "result", "/vision/demo/cmp/result"),
    ];
    assert_eq!(sorted(table), sorted(expected));
}

#[test]
fn wiring_table_uses_override_topic() {
    let text = replaced(
        "from = \"seg_a.mask\"\nto   = \"cmp.left\"",
        "from = \"seg_a.mask\"\nto   = \"cmp.left\"\ntopic = \"/custom/mask_a\"",
    );
    let table = wiring_table(&cfg(&text), NS);
    assert!(table.contains(&entry("cmp", "left", "/custom/mask_a")), "{table:?}");
    assert!(table.contains(&entry("seg_a", "mask", "/custom/mask_a")), "{table:?}");
}

#[test]
fn port_used_by_wire_and_output_is_one_entry() {
    let text = format!("{CONFIG}\n[[output]]\nname = \"mask_b\"\nfrom = \"seg_b.mask\"\n");
    let table = wiring_table(&cfg(&text), NS);
    let hits: Vec<_> = table.iter().filter(|e| e.step == "seg_b" && e.port == "mask").collect();
    assert_eq!(hits, vec![&entry("seg_b", "mask", "/vision/demo/seg_b/mask")], "{table:?}");
}

#[test]
fn output_port_with_overridden_wire_uses_override_once() {
    let text = replaced(
        "from = \"seg_a.mask\"\nto   = \"cmp.left\"",
        "from = \"seg_a.mask\"\nto   = \"cmp.left\"\ntopic = \"/custom/mask_a\"",
    );
    let text = format!("{text}\n[[output]]\nname = \"mask_a\"\nfrom = \"seg_a.mask\"\n");
    let table = wiring_table(&cfg(&text), NS);
    let hits: Vec<_> = table.iter().filter(|e| e.step == "seg_a" && e.port == "mask").collect();
    assert_eq!(hits, vec![&entry("seg_a", "mask", "/custom/mask_a")], "{table:?}");
}

#[test]
fn ns_without_leading_slash_gives_single_leading_slash() {
    let table = wiring_table(&cfg(CONFIG), NS);
    for e in &table {
        if !e.topic.starts_with("/prompts/") {
            assert!(e.topic.starts_with("/vision/demo/"), "{e:?}");
            assert!(!e.topic.contains("//"), "{e:?}");
        }
    }
}

// ---- G14: unused step is a warning -----------------------------------------------

#[test]
fn clean_config_has_no_errors_or_warnings() {
    let report = check_pipeline(&cfg(CONFIG), &modules());
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

#[test]
fn step_not_upstream_of_any_output_is_warning_not_error() {
    // `sink` consumes cmp.result but nothing takes from it, so no output depends on it.
    let text = format!(
        "{CONFIG}\n[[step]]\nname = \"sink\"\nmodule = \"unused_mod\"\n\
         \n[[wire]]\nfrom = \"cmp.result\"\nto = \"sink.result\"\n"
    );
    let config = cfg(&text);
    assert_eq!(check_wiring(&config, &modules()), Ok(()), "unused step is not an error");
    let report = check_pipeline(&config, &modules());
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.warnings, vec![WiringWarning::UnusedStep { step: "sink".into() }]);
    assert!(report.warnings[0].to_string().contains("sink"));
}

#[test]
fn step_reached_only_through_after_is_used() {
    // `warm` feeds no wire, but cmp (upstream of output 2d) runs after it: a dependency.
    let text = replaced("name = \"cmp\"\nmodule = \"cmp\"\n", "name = \"cmp\"\nmodule = \"cmp\"\nafter = [\"warm\"]\n");
    let text = format!("{text}\n[[step]]\nname = \"warm\"\nmodule = \"camera\"\nmode = \"realtime\"\n");
    let report = check_pipeline(&cfg(&text), &modules());
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(report.warnings.is_empty(), "after counts as a dependency: {:?}", report.warnings);
}

#[test]
fn check_pipeline_reports_errors_too() {
    let text = replaced("to = \"seg_b.prompt\"", "to = \"ghost.prompt\"");
    let report = check_pipeline(&cfg(&text), &modules());
    assert!(!report.errors.is_empty());
}

#[test]
fn cycle_is_still_an_error() {
    let text = replaced("mode = \"realtime\"\n", "mode = \"realtime\"\nafter = [\"cmp\"]\n");
    let report = check_pipeline(&cfg(&text), &modules());
    assert!(
        report.errors.iter().any(|e| matches!(e, WiringError::Cycle { .. })),
        "{:?}",
        report.errors
    );
}

// ---- G15: on_request -> realtime is an error ---------------------------------------

#[test]
fn realtime_feeding_on_request_is_allowed() {
    // CONFIG: src (realtime) -> seg_a/seg_b (on_request).
    assert_eq!(check_wiring(&cfg(CONFIG), &modules()), Ok(()));
}

#[test]
fn on_request_feeding_realtime_is_error() {
    // Make cmp realtime: seg_a/seg_b (on_request) now feed a realtime step.
    let text = replaced("name = \"cmp\"\nmodule = \"cmp\"\n", "name = \"cmp\"\nmodule = \"cmp\"\nmode = \"realtime\"\n");
    let errs = errors(&text);
    let mut pairs: Vec<(String, String)> = errs
        .iter()
        .map(|e| match e {
            WiringError::OnRequestFeedsRealtime { from_step, to_step } => (from_step.clone(), to_step.clone()),
            other => panic!("expected only OnRequestFeedsRealtime, got {other:?}"),
        })
        .collect();
    pairs.sort();
    assert_eq!(
        pairs,
        vec![("seg_a".into(), "cmp".into()), ("seg_b".into(), "cmp".into())]
    );
    let msg = errs[0].to_string();
    assert!(msg.contains("cmp"), "{msg:?}");
}

// ---- request parameters ------------------------------------------------------------

fn keys(k: &[&str]) -> Vec<String> {
    k.iter().map(|s| s.to_string()).collect()
}

#[test]
fn declared_request_params_are_accepted() {
    let res = check_request_params(&cfg(CONFIG), &modules(), &keys(&["storage_level", "seg_threshold"]));
    assert_eq!(res, Ok(()));
    assert_eq!(check_request_params(&cfg(CONFIG), &modules(), &[]), Ok(()));
}

#[test]
fn undeclared_request_param_is_rejected_by_key() {
    let errs = check_request_params(&cfg(CONFIG), &modules(), &keys(&["storage_level", "bogus_key"]))
        .expect_err("undeclared key must be rejected");
    assert_eq!(errs, vec![RequestParamError::Undeclared { key: "bogus_key".into() }]);
    assert!(errs[0].to_string().contains("bogus_key"));
}

#[test]
fn key_declared_only_by_module_not_in_pipeline_is_rejected() {
    // `unused_mod` declares `only_unused`, but no step of this pipeline uses that module.
    let errs = check_request_params(&cfg(CONFIG), &modules(), &keys(&["only_unused"]))
        .expect_err("key of a module outside the pipeline must be rejected");
    assert_eq!(errs, vec![RequestParamError::Undeclared { key: "only_unused".into() }]);
}

#[test]
fn every_undeclared_key_is_reported() {
    let errs = check_request_params(&cfg(CONFIG), &modules(), &keys(&["a", "seg_threshold", "b"]))
        .expect_err("undeclared keys must be rejected");
    assert_eq!(
        errs,
        vec![
            RequestParamError::Undeclared { key: "a".into() },
            RequestParamError::Undeclared { key: "b".into() },
        ]
    );
}
