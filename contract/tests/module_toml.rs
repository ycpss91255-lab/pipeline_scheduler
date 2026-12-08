//! module.toml parsing (issue #2, 第一刀 3).

use pipeline_scheduler_contract::{ModuleSpec, ParseError, Port};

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

// ---- #2 decisions (2026-12-08): [request_params], G8, G16 ---------------------

#[test]
fn request_params_keys_are_parsed() {
    // A module lists the Run.params keys it reads under [request_params].
    let spec = ModuleSpec::from_toml_str(
        r#"
        [module]
        name = "storage"

        [request_params]
        keys = ["storage_level", "tag"]

        [[inputs]]
        port = "result"
        type = "demo_msgs/msg/Result"
        "#,
    )
    .expect("valid module.toml");
    assert_eq!(spec.request_params, vec!["storage_level".to_string(), "tag".to_string()]);
}

#[test]
fn request_params_table_is_optional() {
    let spec = ModuleSpec::from_toml_str("[module]\nname = \"m\"\n").expect("valid module.toml");
    assert!(spec.request_params.is_empty());
}

#[test]
fn empty_request_param_key_is_rejected() {
    let res = ModuleSpec::from_toml_str("[module]\nname = \"m\"\n[request_params]\nkeys = [\"\"]\n");
    assert!(res.is_err(), "empty request param key must fail: {res:?}");
}

#[test]
fn unknown_key_in_request_params_is_rejected() {
    assert_parse_error_mentions(
        "[module]\nname = \"m\"\n[request_params]\nkeys = [\"a\"]\ndefault = \"x\"\n",
        "default",
    );
}

#[test]
fn input_and_output_with_same_port_name_is_parse_error() {
    // G8: port names are unique across a module's inputs and outputs.
    let text = "[module]\nname = \"m\"\n\
                [[inputs]]\nport = \"image\"\ntype = \"demo_msgs/msg/Frame\"\n\
                [[outputs]]\nport = \"image\"\ntype = \"demo_msgs/msg/Frame\"\n";
    match ModuleSpec::from_toml_str(text) {
        Ok(spec) => panic!("shared port name must fail, got {spec:?}"),
        Err(e) => {
            assert!(
                matches!(&e, ParseError::SharedPortName(port) if port == "image"),
                "expected SharedPortName(\"image\"), got {e:?}"
            );
            assert!(e.to_string().contains("image"), "error {e} should name the port");
        }
    }
}

#[test]
fn port_type_must_be_pkg_msg_type() {
    // G16: only `<pkg>/msg/<Type>`, checked at parse time; the error names the string.
    let bad = [
        "pkg/Type",
        "pkg/srv/X",
        "pkg/action/X",
        "/msg/Type",
        "pkg/msg/",
        "pkg//Type",
        "pkg/msg/Type/extra",
        "Type",
    ];
    for side in ["inputs", "outputs"] {
        for ty in bad {
            let text = format!("[module]\nname = \"m\"\n[[{side}]]\nport = \"a\"\ntype = \"{ty}\"\n");
            match ModuleSpec::from_toml_str(&text) {
                Ok(spec) => panic!("{side} type {ty:?} must fail, got {spec:?}"),
                Err(e) => {
                    assert!(
                        matches!(&e, ParseError::MsgType(t) if t == ty),
                        "{side} type {ty:?}: expected MsgType, got {e:?}"
                    );
                    assert!(e.to_string().contains(ty), "error {e} should contain {ty:?}");
                }
            }
        }
    }
}

#[test]
fn pkg_msg_type_is_accepted() {
    for ty in ["demo_msgs/msg/Frame", "sensor_msgs/msg/Image", "a/msg/B"] {
        let text = format!("[module]\nname = \"m\"\n[[outputs]]\nport = \"a\"\ntype = \"{ty}\"\n");
        let spec = ModuleSpec::from_toml_str(&text).unwrap_or_else(|e| panic!("{ty:?}: {e}"));
        assert_eq!(spec.outputs[0].ty, ty);
    }
}
