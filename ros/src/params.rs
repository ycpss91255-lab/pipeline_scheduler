const VALUE_FLAGS: &[&str] = &[
    "-r",
    "--remap",
    "--params-file",
    "-e",
    "--enclave",
    "--log-level",
    "--log-config-file",
];

pub fn cli_param_rules<I, S>(args: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut rules = Vec::new();
    let mut in_ros_args = false;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let arg = arg.as_ref();
        if !in_ros_args {
            in_ros_args = arg == "--ros-args";
            continue;
        }
        match arg {
            "--" => in_ros_args = false,
            "-p" | "--param" => match args.next() {
                Some(rule) => rules.push(rule.as_ref().to_owned()),
                None => break,
            },
            flag if VALUE_FLAGS.contains(&flag) => {
                if args.next().is_none() {
                    break;
                }
            }
            _ => {}
        }
    }
    rules
}

pub fn cli_param_args<I, S>(args: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let rules = cli_param_rules(args);
    if rules.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(1 + 2 * rules.len());
    out.push("--ros-args".to_owned());
    for rule in rules {
        out.push("-p".to_owned());
        out.push(rule);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(args: &[&str]) -> Vec<String> {
        cli_param_rules(args.iter().copied())
    }

    #[test]
    fn no_ros_args_no_rules() {
        assert!(rules(&["node"]).is_empty());
        assert!(cli_param_args(["node"]).is_empty());
    }

    #[test]
    fn p_and_param_inside_ros_args() {
        assert_eq!(
            rules(&["node", "--ros-args", "-p", "a:=1", "--param", "b.c:=x"]),
            ["a:=1", "b.c:=x"]
        );
    }

    #[test]
    fn p_outside_ros_args_is_ignored() {
        assert_eq!(
            rules(&["node", "-p", "a:=1", "--ros-args", "-p", "b:=2"]),
            ["b:=2"]
        );
    }

    #[test]
    fn double_dash_ends_the_section() {
        assert_eq!(
            rules(&["node", "--ros-args", "-p", "a:=1", "--", "-p", "b:=2"]),
            ["a:=1"]
        );
    }

    #[test]
    fn several_ros_args_sections() {
        assert_eq!(
            rules(&[
                "node",
                "--ros-args",
                "-p",
                "a:=1",
                "--",
                "app",
                "-p",
                "x:=0",
                "--ros-args",
                "--param",
                "b:=2",
            ]),
            ["a:=1", "b:=2"]
        );
    }

    #[test]
    fn node_name_prefix_is_passed_on_unchanged() {
        assert_eq!(
            rules(&["node", "--ros-args", "-p", "ros_node:processing.prefix:=X"]),
            ["ros_node:processing.prefix:=X"]
        );
    }

    #[test]
    fn values_of_other_flags_are_not_flags() {
        assert_eq!(
            rules(&[
                "node",
                "--ros-args",
                "-r",
                "__ns:=/t",
                "--params-file",
                "-p",
                "-p",
                "a:=1",
            ]),
            ["a:=1"]
        );
    }

    #[test]
    fn params_file_is_not_a_rule() {
        assert!(rules(&["node", "--ros-args", "--params-file", "f.yaml"]).is_empty());
    }

    #[test]
    fn trailing_p_without_value_is_dropped() {
        assert_eq!(rules(&["node", "--ros-args", "-p", "a:=1", "-p"]), ["a:=1"]);
    }

    #[test]
    fn value_is_passed_unparsed() {
        assert_eq!(
            rules(&["node", "--ros-args", "-p", "s:=a b:=c", "-p", "l:=[1, 2]"]),
            ["s:=a b:=c", "l:=[1, 2]"]
        );
    }

    #[test]
    fn args_for_the_node() {
        assert_eq!(
            cli_param_args(["node", "--ros-args", "-p", "a:=1", "--param", "b:=2"]),
            ["--ros-args", "-p", "a:=1", "-p", "b:=2"]
        );
    }
}
