//! module.toml parsing (issue #2, 第一刀 3).

use pipeline_scheduler_contract::{ModuleSpec, Port};

#[test]
fn parses_name_inputs_and_outputs() {
    let spec = ModuleSpec::from_toml_str(
        r#"
        [module]
        name = "vision_depth"

        [[inputs]]
        port = "segmentation"
        type = "demo_msgs/msg/SegmentationResult"

        [[inputs]]
        port = "frame"
        type = "demo_msgs/msg/Frame"

        [[outputs]]
        port = "geometry"
        type = "demo_msgs/msg/ObjectGeometry"
        "#,
    )
    .expect("valid module.toml");

    assert_eq!(spec.name, "vision_depth");
    assert_eq!(
        spec.inputs,
        vec![
            Port {
                port: "segmentation".into(),
                ty: "demo_msgs/msg/SegmentationResult".into(),
            },
            Port {
                port: "frame".into(),
                ty: "demo_msgs/msg/Frame".into(),
            },
        ]
    );
    assert_eq!(
        spec.outputs,
        vec![Port {
            port: "geometry".into(),
            ty: "demo_msgs/msg/ObjectGeometry".into(),
        }]
    );
}

#[test]
fn module_without_inputs_or_outputs_has_empty_lists() {
    // A source module has no inputs; a sink has no outputs.
    let spec = ModuleSpec::from_toml_str(
        r#"
        [module]
        name = "camera"

        [[outputs]]
        port = "frame"
        type = "demo_msgs/msg/Frame"
        "#,
    )
    .expect("valid module.toml");

    assert_eq!(spec.name, "camera");
    assert!(spec.inputs.is_empty());
    assert_eq!(spec.outputs.len(), 1);
}

#[test]
fn missing_module_name_is_parse_error() {
    let res = ModuleSpec::from_toml_str(
        r#"
        [module]

        [[outputs]]
        port = "frame"
        type = "demo_msgs/msg/Frame"
        "#,
    );
    assert!(res.is_err(), "missing [module].name must fail: {res:?}");
}

#[test]
fn missing_module_table_is_parse_error() {
    let res = ModuleSpec::from_toml_str(
        r#"
        [[outputs]]
        port = "frame"
        type = "demo_msgs/msg/Frame"
        "#,
    );
    assert!(res.is_err(), "missing [module] must fail: {res:?}");
}

#[test]
fn input_port_without_type_is_parse_error() {
    let res = ModuleSpec::from_toml_str(
        r#"
        [module]
        name = "m"

        [[inputs]]
        port = "image"
        "#,
    );
    assert!(res.is_err(), "input port without type must fail: {res:?}");
}

#[test]
fn output_port_without_type_is_parse_error() {
    let res = ModuleSpec::from_toml_str(
        r#"
        [module]
        name = "m"

        [[outputs]]
        port = "mask"
        "#,
    );
    assert!(res.is_err(), "output port without type must fail: {res:?}");
}

#[test]
fn invalid_toml_is_parse_error() {
    assert!(ModuleSpec::from_toml_str("[module\nname = ").is_err());
}

#[test]
fn parse_error_is_displayable() {
    let err = ModuleSpec::from_toml_str("[module]\n").unwrap_err();
    assert!(!err.to_string().is_empty());
}

// ---- round 4: unknown keys and empty names are rejected ----------------------

fn assert_parse_error_mentions(text: &str, key: &str) {
    match ModuleSpec::from_toml_str(text) {
        Ok(spec) => panic!("unknown key {key:?} must be rejected, got {spec:?}"),
        Err(e) => assert!(e.to_string().contains(key), "error {e} should mention {key:?}"),
    }
}

#[test]
fn unknown_key_in_module_table_is_rejected() {
    assert_parse_error_mentions("[module]\nname = \"m\"\nversion = \"1\"\n", "version");
}

#[test]
fn unknown_top_level_table_is_rejected() {
    // Typo: [[input]] instead of [[inputs]].
    assert_parse_error_mentions(
        "[module]\nname = \"m\"\n[[input]]\nport = \"a\"\ntype = \"demo_msgs/msg/A\"\n",
        "input",
    );
}

#[test]
fn unknown_key_in_port_is_rejected() {
    assert_parse_error_mentions(
        "[module]\nname = \"m\"\n[[outputs]]\nport = \"a\"\ntype = \"demo_msgs/msg/A\"\nqos = \"best_effort\"\n",
        "qos",
    );
}

#[test]
fn empty_module_name_is_rejected() {
    let res = ModuleSpec::from_toml_str("[module]\nname = \"\"\n");
    assert!(res.is_err(), "empty [module].name must fail: {res:?}");
}

#[test]
fn empty_port_name_is_rejected() {
    for side in ["inputs", "outputs"] {
        let text = format!(
            "[module]\nname = \"m\"\n[[{side}]]\nport = \"\"\ntype = \"demo_msgs/msg/A\"\n"
        );
        let res = ModuleSpec::from_toml_str(&text);
        assert!(res.is_err(), "empty {side} port name must fail: {res:?}");
    }
}

#[test]
fn empty_port_type_is_rejected() {
    // An empty type would only ever "match" another empty type; reject it at parse time.
    for side in ["inputs", "outputs"] {
        let text = format!("[module]\nname = \"m\"\n[[{side}]]\nport = \"a\"\ntype = \"\"\n");
        match ModuleSpec::from_toml_str(&text) {
            Ok(spec) => panic!("empty {side} type must fail, got {spec:?}"),
            Err(e) => assert!(
                e.to_string().contains(&format!("[[{side}]].type")),
                "error {e} should name the key"
            ),
        }
    }
}
