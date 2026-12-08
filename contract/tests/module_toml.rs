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
