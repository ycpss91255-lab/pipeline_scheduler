//! Wiring check: types on both ends of every wire must match, and errors must
//! say which step and which port (issue #2, 第一刀 3 + 驗收關卡).

use pipeline_scheduler_contract::{check_wiring, ModuleSpec, PipelineConfig, Ref, WiringError};

const FRAME: &str = "demo_msgs/msg/Frame";
const MASK: &str = "demo_msgs/msg/Mask";
const RESULT: &str = "demo_msgs/msg/Result";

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
        [[inputs]]
        port = "image"
        type = "demo_msgs/msg/Frame"
        [[outputs]]
        port = "mask"
        type = "demo_msgs/msg/Mask"
        "#,
        r#"
        [module]
        name = "cmp"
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
    ]
    .iter()
    .map(|s| ModuleSpec::from_toml_str(s).expect("fixture module.toml"))
    .collect()
}

const STEPS: &str = r#"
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

[[step]]
name = "seg_b"
module = "seg"

[[step]]
name = "cmp"
module = "cmp"
"#;

/// Fan-out: src.frame feeds seg_a and seg_b.
/// Wire indices (0-based, config order; used by `Ref::Wire`):
/// 0 src->seg_a, 1 src->seg_b, 2 seg_a->cmp.left, 3 seg_b->cmp.right; appended wires get 4.
/// Sync: cmp takes one input from seg_a and one from seg_b.
const WIRES_OK: &str = r#"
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
"#;

const OUTPUTS_OK: &str = r#"
[[output]]
name = "2d"
from = "cmp.result"
"#;

fn config(steps: &str, wires: &str, outputs: &str) -> PipelineConfig {
    let text = format!("{steps}\n{wires}\n{outputs}");
    PipelineConfig::from_toml_str(&text).expect("fixture config.toml")
}

fn errors(steps: &str, wires: &str, outputs: &str) -> Vec<WiringError> {
    check_wiring(&config(steps, wires, outputs), &modules())
        .expect_err("wiring check should fail")
}

// ---- 3. matching wiring passes -------------------------------------------

#[test]
fn matching_wiring_with_fan_out_and_sync_passes() {
    let res = check_wiring(&config(STEPS, WIRES_OK, OUTPUTS_OK), &modules());
    assert_eq!(res, Ok(()));
}

#[test]
fn output_taken_from_intermediate_step_passes() {
    let outputs = format!("{OUTPUTS_OK}\n[[output]]\nname = \"mask_a\"\nfrom = \"seg_a.mask\"\n");
    let res = check_wiring(&config(STEPS, WIRES_OK, &outputs), &modules());
    assert_eq!(res, Ok(()));
}

// ---- 4. type mismatch -----------------------------------------------------

#[test]
fn type_mismatch_names_both_ends_and_types() {
    // seg_a.mask (Mask) -> seg_b.image (Frame): wrong type.
    let wires = WIRES_OK.replace(
        "from = \"src.frame\"\nto   = \"seg_b.image\"",
        "from = \"seg_a.mask\"\nto   = \"seg_b.image\"",
    );
    assert_ne!(wires, WIRES_OK, "fixture replace must hit");

    let errs = errors(STEPS, &wires, OUTPUTS_OK);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        matches!(
            &errs[0],
            WiringError::TypeMismatch { from_step, from_port, from_type, to_step, to_port, to_type }
                if from_step == "seg_a" && from_port == "mask" && from_type == MASK
                && to_step == "seg_b" && to_port == "image" && to_type == FRAME
        ),
        "{errs:?}"
    );
}

#[test]
fn type_compare_is_exact_string_match() {
    // Same short name, different package -> mismatch.
    let mut mods = modules();
    mods[0].outputs[0].ty = "other_msgs/msg/Frame".into();
    let errs = check_wiring(&config(STEPS, WIRES_OK, OUTPUTS_OK), &mods).unwrap_err();
    // Both fan-out wires from src.frame now mismatch.
    assert_eq!(errs.len(), 2, "{errs:?}");
    for to in ["seg_a", "seg_b"] {
        assert!(
            errs.iter().any(|e| matches!(
                e,
                WiringError::TypeMismatch { from_step, from_type, to_step, to_type, .. }
                    if from_step == "src" && from_type == "other_msgs/msg/Frame"
                    && to_step == to && to_type == FRAME
            )),
            "missing mismatch into {to}: {errs:?}"
        );
    }
}

// ---- 5. port does not exist -----------------------------------------------

#[test]
fn unknown_output_port_on_wire_names_step_and_port() {
    let wires = WIRES_OK.replace("from = \"seg_a.mask\"", "from = \"seg_a.masks\"");
    let errs = errors(STEPS, &wires, OUTPUTS_OK);
    // cmp.left exists and is the target of a wire, so it counts as connected:
    // only the bad output port is reported (lead decision, round 4).
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        matches!(
            &errs[0],
            WiringError::UnknownOutputPort { step, port, at: Ref::Wire { index: 2 } }
                if step == "seg_a" && port == "masks"
        ),
        "{errs:?}"
    );
}

#[test]
fn unknown_input_port_on_wire_names_step_and_port() {
    let wires = WIRES_OK.replace("to   = \"cmp.right\"", "to   = \"cmp.rigth\"");
    let errs = errors(STEPS, &wires, OUTPUTS_OK);
    assert!(
        errs.iter().any(|e| matches!(
            e,
            WiringError::UnknownInputPort { step, port, at: Ref::Wire { index: 3 } }
                if step == "cmp" && port == "rigth"
        )),
        "{errs:?}"
    );
}

#[test]
fn wiring_into_an_output_port_is_unknown_input_port() {
    // seg_a.mask is an output, not an input.
    let wires = format!("{WIRES_OK}\n[[wire]]\nfrom = \"seg_b.mask\"\nto = \"seg_a.mask\"\n");
    let errs = errors(STEPS, &wires, OUTPUTS_OK);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        matches!(
            &errs[0],
            WiringError::UnknownInputPort { step, port, at: Ref::Wire { index: 4 } }
                if step == "seg_a" && port == "mask"
        ),
        "{errs:?}"
    );
}

// ---- 6. step / module does not exist ---------------------------------------

#[test]
fn wire_from_unknown_step_is_error() {
    let wires = WIRES_OK.replace("from = \"seg_b.mask\"", "from = \"seg_c.mask\"");
    let errs = errors(STEPS, &wires, OUTPUTS_OK);
    // cmp.right exists, so it still counts as connected: exactly one error.
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        matches!(
            &errs[0],
            WiringError::UnknownStep { step, at: Ref::Wire { index: 3 } } if step == "seg_c"
        ),
        "{errs:?}"
    );
}

#[test]
fn wire_to_unknown_step_is_error() {
    let wires = format!("{WIRES_OK}\n[[wire]]\nfrom = \"src.frame\"\nto = \"ghost.image\"\n");
    let errs = errors(STEPS, &wires, OUTPUTS_OK);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        matches!(
            &errs[0],
            WiringError::UnknownStep { step, at: Ref::Wire { index: 4 } } if step == "ghost"
        ),
        "{errs:?}"
    );
}

#[test]
fn output_from_unknown_step_is_error() {
    let outputs = OUTPUTS_OK.replace("cmp.result", "nope.result");
    let errs = errors(STEPS, WIRES_OK, &outputs);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        matches!(
            &errs[0],
            WiringError::UnknownStep { step, at: Ref::Output { name } } if step == "nope" && name == "2d"
        ),
        "{errs:?}"
    );
}

#[test]
fn step_whose_module_has_no_module_toml_is_error() {
    let steps = format!("{STEPS}\n[[step]]\nname = \"extra\"\nmodule = \"missing_mod\"\n");
    let errs = errors(&steps, WIRES_OK, OUTPUTS_OK);
    // Its ports are unknown, so no follow-up port errors are invented for it.
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        matches!(
            &errs[0],
            WiringError::UnknownModule { step, module } if step == "extra" && module == "missing_mod"
        ),
        "{errs:?}"
    );
}

// ---- 7. unconnected input --------------------------------------------------

#[test]
fn unconnected_input_names_step_and_port() {
    let wires = WIRES_OK.replace(
        "[[wire]]\nfrom = \"seg_b.mask\"\nto   = \"cmp.right\"\n",
        "",
    );
    assert_ne!(wires, WIRES_OK, "fixture replace must hit");
    let errs = errors(STEPS, &wires, OUTPUTS_OK);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        matches!(&errs[0], WiringError::UnconnectedInput { step, port } if step == "cmp" && port == "right"),
        "{errs:?}"
    );
}

// ---- 8. same input wired twice (lead inference, not explicit in issue #2) ---

#[test]
fn input_wired_twice_is_error() {
    let wires = format!("{WIRES_OK}\n[[wire]]\nfrom = \"seg_b.mask\"\nto = \"cmp.left\"\n");
    let errs = errors(STEPS, &wires, OUTPUTS_OK);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        matches!(&errs[0], WiringError::DuplicateInput { step, port } if step == "cmp" && port == "left"),
        "{errs:?}"
    );
}

// ---- 9. output refers to a missing port ------------------------------------

#[test]
fn output_from_unknown_port_names_step_and_port() {
    let outputs = OUTPUTS_OK.replace("cmp.result", "cmp.results");
    let errs = errors(STEPS, WIRES_OK, &outputs);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        matches!(
            &errs[0],
            WiringError::UnknownOutputPort { step, port, at: Ref::Output { name } }
                if step == "cmp" && port == "results" && name == "2d"
        ),
        "{errs:?}"
    );
}

#[test]
fn output_from_input_port_is_unknown_output_port() {
    let outputs = OUTPUTS_OK.replace("cmp.result", "cmp.left");
    let errs = errors(STEPS, WIRES_OK, &outputs);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        matches!(
            &errs[0],
            WiringError::UnknownOutputPort { step, port, at: Ref::Output { name } }
                if step == "cmp" && port == "left" && name == "2d"
        ),
        "{errs:?}"
    );
}

// ---- 10. all errors reported at once ---------------------------------------

#[test]
fn reports_all_errors_not_just_the_first() {
    // 1) type mismatch: src.frame (Frame) -> cmp.left (Mask)
    // 2) cmp.right unconnected
    // 3) unknown output port on output: seg_a.nothing
    let wires = r#"
[[wire]]
from = "src.frame"
to   = "seg_a.image"

[[wire]]
from = "src.frame"
to   = "seg_b.image"

[[wire]]
from = "src.frame"
to   = "cmp.left"
"#;
    let outputs = "[[output]]\nname = \"x\"\nfrom = \"seg_a.nothing\"\n";
    let errs = errors(STEPS, wires, outputs);
    assert_eq!(errs.len(), 3, "{errs:?}");
    assert!(errs.iter().any(|e| matches!(
        e,
        WiringError::TypeMismatch { from_step, to_step, to_port, .. }
            if from_step == "src" && to_step == "cmp" && to_port == "left"
    )));
    assert!(errs.iter().any(|e| matches!(
        e,
        WiringError::UnconnectedInput { step, port } if step == "cmp" && port == "right"
    )));
    assert!(errs.iter().any(|e| matches!(
        e,
        WiringError::UnknownOutputPort { step, port, at: Ref::Output { name } }
            if step == "seg_a" && port == "nothing" && name == "x"
    )));
}

// ---- 11. Display text points at the location --------------------------------

fn assert_mentions(err: &WiringError, needles: &[&str]) {
    let text = err.to_string();
    for n in needles {
        assert!(text.contains(n), "{text:?} should mention {n:?}");
    }
}

#[test]
fn display_of_type_mismatch_mentions_steps_ports_and_types() {
    let err = WiringError::TypeMismatch {
        from_step: "seg_a".into(),
        from_port: "mask".into(),
        from_type: MASK.into(),
        to_step: "seg_b".into(),
        to_port: "image".into(),
        to_type: FRAME.into(),
    };
    assert_mentions(&err, &["seg_a", "mask", MASK, "seg_b", "image", FRAME]);
}

#[test]
fn display_of_port_errors_mentions_step_and_port() {
    let cases = [
        WiringError::UnknownOutputPort {
            step: "s_out".into(),
            port: "p_out".into(),
            at: Ref::Output { name: "o".into() },
        },
        WiringError::UnknownInputPort {
            step: "s_in".into(),
            port: "p_in".into(),
            at: Ref::Wire { index: 0 },
        },
        WiringError::UnconnectedInput { step: "s_unc".into(), port: "p_unc".into() },
        WiringError::DuplicateInput { step: "s_dup".into(), port: "p_dup".into() },
    ];
    for err in &cases {
        let (step, port) = match err {
            WiringError::UnknownOutputPort { step, port, .. }
            | WiringError::UnknownInputPort { step, port, .. }
            | WiringError::UnconnectedInput { step, port }
            | WiringError::DuplicateInput { step, port } => (step.as_str(), port.as_str()),
            _ => unreachable!(),
        };
        assert_mentions(err, &[step, port]);
    }
}

#[test]
fn display_of_step_and_module_errors_mentions_names() {
    assert_mentions(
        &WiringError::UnknownStep { step: "ghost".into(), at: Ref::After { step: "cmp".into() } },
        &["ghost"],
    );
    assert_mentions(
        &WiringError::UnknownModule { step: "extra".into(), module: "missing_mod".into() },
        &["extra", "missing_mod"],
    );
}

#[test]
fn display_from_real_check_mentions_location() {
    let wires = WIRES_OK.replace("to   = \"cmp.right\"", "to   = \"cmp.rigth\"");
    let errs = errors(STEPS, &wires, OUTPUTS_OK);
    let all: String = errs.iter().map(|e| e.to_string() + "\n").collect();
    assert!(all.contains("cmp") && all.contains("rigth"), "{all}");
    // WiringError is a std error.
    let _: &dyn std::error::Error = &errs[0];
    let _ = RESULT;
}

// ---- 12. names must be unique; after must refer to real steps; no cycles ----

#[test]
fn duplicate_step_name_is_error() {
    let steps = format!("{STEPS}\n[[step]]\nname = \"seg_a\"\nmodule = \"seg\"\n");
    let errs = errors(&steps, WIRES_OK, OUTPUTS_OK);
    assert!(
        errs.iter()
            .any(|e| matches!(e, WiringError::DuplicateStep { step } if step == "seg_a")),
        "{errs:?}"
    );
}

#[test]
fn after_referencing_unknown_step_is_error() {
    let steps = STEPS.replace(
        "name = \"cmp\"\nmodule = \"cmp\"\n",
        "name = \"cmp\"\nmodule = \"cmp\"\nafter = [\"ghost\"]\n",
    );
    assert_ne!(steps, STEPS, "fixture replace must hit");
    let errs = errors(&steps, WIRES_OK, OUTPUTS_OK);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        matches!(
            &errs[0],
            WiringError::UnknownStep { step, at: Ref::After { step: by } } if step == "ghost" && by == "cmp"
        ),
        "{errs:?}"
    );
}

#[test]
fn duplicate_output_name_is_error() {
    let outputs = format!("{OUTPUTS_OK}\n[[output]]\nname = \"2d\"\nfrom = \"seg_a.mask\"\n");
    let errs = errors(STEPS, WIRES_OK, &outputs);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        matches!(&errs[0], WiringError::DuplicateOutput { name } if name == "2d"),
        "{errs:?}"
    );
}

#[test]
fn cycle_through_wires_and_after_is_error() {
    // Wires: src -> seg_a/seg_b -> cmp. Adding `src after cmp` closes a loop.
    let steps = STEPS.replace("mode = \"realtime\"\n", "mode = \"realtime\"\nafter = [\"cmp\"]\n");
    assert_ne!(steps, STEPS, "fixture replace must hit");
    let errs = errors(&steps, WIRES_OK, OUTPUTS_OK);
    assert_eq!(errs.len(), 1, "{errs:?}");
    match &errs[0] {
        WiringError::Cycle { steps } => {
            assert!(steps.iter().any(|s| s == "src"), "{steps:?}");
            assert!(steps.iter().any(|s| s == "cmp"), "{steps:?}");
        }
        other => panic!("expected Cycle, got {other:?}"),
    }
}

#[test]
fn cycle_through_after_only_is_error() {
    let steps = format!(
        "{STEPS}\n[[step]]\nname = \"x\"\nmodule = \"camera\"\nafter = [\"y\"]\n\
         \n[[step]]\nname = \"y\"\nmodule = \"camera\"\nafter = [\"x\"]\n"
    );
    let errs = errors(&steps, WIRES_OK, OUTPUTS_OK);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        matches!(&errs[0], WiringError::Cycle { steps }
            if steps.iter().any(|s| s == "x") && steps.iter().any(|s| s == "y")),
        "{errs:?}"
    );
}

#[test]
fn display_of_duplicate_and_cycle_errors_mentions_names() {
    assert_mentions(&WiringError::DuplicateStep { step: "dup_step".into() }, &["dup_step"]);
    assert_mentions(&WiringError::DuplicateOutput { name: "dup_out".into() }, &["dup_out"]);
    assert_mentions(
        &WiringError::Cycle { steps: vec!["cyc_a".into(), "cyc_b".into()] },
        &["cyc_a", "cyc_b"],
    );
}

// ---- 13. round 4: reference locations, duplicate ports, no cascades ---------

#[test]
fn display_of_unknown_reference_mentions_where_it_was_referenced() {
    let cases: [(WiringError, &[&str]); 4] = [
        (
            WiringError::UnknownStep { step: "ghost".into(), at: Ref::Wire { index: 7 } },
            &["ghost", "wire", "7"],
        ),
        (
            WiringError::UnknownStep { step: "ghost".into(), at: Ref::After { step: "by_step".into() } },
            &["ghost", "after", "by_step"],
        ),
        (
            WiringError::UnknownOutputPort {
                step: "s".into(),
                port: "p".into(),
                at: Ref::Output { name: "out_name".into() },
            },
            &["s", "p", "output", "out_name"],
        ),
        (
            WiringError::UnknownInputPort { step: "s".into(), port: "p".into(), at: Ref::Wire { index: 5 } },
            &["s", "p", "wire", "5"],
        ),
    ];
    for (err, needles) in &cases {
        let text = err.to_string().to_lowercase();
        for n in *needles {
            assert!(text.contains(&n.to_lowercase()), "{text:?} should mention {n:?}");
        }
    }
}

#[test]
fn duplicate_input_port_in_module_is_error() {
    let mut mods = modules();
    let dup = mods[1].inputs[0].clone(); // seg.image
    mods[1].inputs.push(dup);
    let errs = check_wiring(&config(STEPS, WIRES_OK, OUTPUTS_OK), &mods).unwrap_err();
    assert!(
        errs.iter().any(|e| matches!(
            e,
            WiringError::DuplicatePort { module, port } if module == "seg" && port == "image"
        )),
        "{errs:?}"
    );
}

#[test]
fn duplicate_output_port_in_module_is_error() {
    let mut mods = modules();
    let dup = mods[2].outputs[0].clone(); // cmp.result
    mods[2].outputs.push(dup);
    let errs = check_wiring(&config(STEPS, WIRES_OK, OUTPUTS_OK), &mods).unwrap_err();
    assert!(
        errs.iter().any(|e| matches!(
            e,
            WiringError::DuplicatePort { module, port } if module == "cmp" && port == "result"
        )),
        "{errs:?}"
    );
}

#[test]
fn display_of_duplicate_port_mentions_module_and_port() {
    assert_mentions(
        &WiringError::DuplicatePort { module: "dup_mod".into(), port: "dup_port".into() },
        &["dup_mod", "dup_port"],
    );
}

#[test]
fn wire_from_step_with_unknown_module_still_connects_downstream_input() {
    // `extra` has no module.toml; its wire into seg_a.image must still count as
    // connecting seg_a.image (no UnconnectedInput cascade, lead decision round 4).
    let steps = format!("{STEPS}\n[[step]]\nname = \"extra\"\nmodule = \"missing_mod\"\n");
    let wires = WIRES_OK.replace(
        "from = \"src.frame\"\nto   = \"seg_a.image\"",
        "from = \"extra.frame\"\nto   = \"seg_a.image\"",
    );
    assert_ne!(wires, WIRES_OK, "fixture replace must hit");
    let errs = errors(&steps, &wires, OUTPUTS_OK);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        matches!(
            &errs[0],
            WiringError::UnknownModule { step, module } if step == "extra" && module == "missing_mod"
        ),
        "{errs:?}"
    );
}
