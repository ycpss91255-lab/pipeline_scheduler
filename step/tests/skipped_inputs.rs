use std::collections::BTreeMap;
use std::time::Duration;

use pipeline_scheduler_step::command::{Action, Command, Dispatcher};
use pipeline_scheduler_step::inputs::{InputBuffer, InputKind, Missing, Pairing, Ready};

const T0: Duration = Duration::from_secs(1_796_745_600);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn s(v: &str) -> String {
    v.to_string()
}

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|n| s(n)).collect()
}

fn paired(ports: &[&str]) -> InputBuffer<String> {
    let mut b = InputBuffer::new(4).expect("capacity 4");
    for p in ports {
        b.add_port(p, InputKind::Paired).expect("port");
    }
    b
}

fn ready(request_id: &str, inputs: &[(&str, &str)]) -> Ready<String> {
    Ready {
        request_id: s(request_id),
        inputs: inputs
            .iter()
            .map(|(p, v)| (s(p), s(v)))
            .collect::<BTreeMap<_, _>>(),
    }
}

fn data(
    b: &mut InputBuffer<String>,
    port: &str,
    request_id: &str,
    v: &str,
    now: Duration,
) -> Vec<Ready<String>> {
    b.on_data(port, request_id, s(v), now)
        .unwrap_or_else(|e| panic!("on_data({port}, {request_id}): {e}"))
}

#[test]
fn data_first_a_skipped_port_is_not_waited_for() {
    let mut b = paired(&["image", "mask"]);
    data(&mut b, "image", "r1", "I", T0);
    assert_eq!(
        b.on_once_skipping("r1", &names(&["mask"]), 1000, T0 + ms(1)),
        Pairing::Ready(ready("r1", &[("image", "I")]))
    );
    assert!(b.waiting().is_empty());
}

#[test]
fn command_first_it_runs_when_the_other_inputs_arrive() {
    let mut b = paired(&["image", "mask"]);
    assert_eq!(
        b.on_once_skipping("r1", &names(&["mask"]), 1000, T0),
        Pairing::Waiting
    );
    assert_eq!(b.waiting(), vec!["r1"]);
    assert_eq!(
        data(&mut b, "image", "r1", "I", T0 + ms(5)),
        vec![ready("r1", &[("image", "I")])]
    );
    assert!(b.waiting().is_empty());
    assert_eq!(
        b.expire(T0 + ms(2000)),
        vec![],
        "a request that ran does not expire"
    );
}

#[test]
fn a_skipped_port_gives_no_input_even_if_its_data_arrived() {
    let mut b = paired(&["image", "mask"]);
    data(&mut b, "image", "r1", "I", T0);
    data(&mut b, "mask", "r1", "M", T0 + ms(1));
    assert_eq!(
        b.on_once_skipping("r1", &names(&["mask"]), 1000, T0 + ms(2)),
        Pairing::Ready(ready("r1", &[("image", "I")]))
    );
}

#[test]
fn a_skipped_latest_port_is_not_waited_for_and_gives_no_input() {
    let mut b = paired(&["in"]);
    b.add_port("prompt", InputKind::Latest).unwrap();
    data(&mut b, "in", "r1", "A", T0);
    assert_eq!(
        b.on_once_skipping("r1", &names(&["prompt"]), 1000, T0 + ms(1)),
        Pairing::Ready(ready("r1", &[("in", "A")]))
    );
}

#[test]
fn names_that_are_not_ports_of_this_step_are_ignored() {
    let mut b = paired(&["image", "mask"]);
    data(&mut b, "image", "r1", "I", T0);
    assert_eq!(
        b.on_once_skipping("r1", &names(&["nope"]), 1000, T0 + ms(1)),
        Pairing::Waiting,
        "mask is still awaited"
    );
    assert_eq!(
        data(&mut b, "mask", "r1", "M", T0 + ms(2)),
        vec![ready("r1", &[("image", "I"), ("mask", "M")])]
    );
    data(&mut b, "image", "r2", "I2", T0 + ms(3));
    assert_eq!(
        b.on_once_skipping("r2", &names(&["mask", "nope"]), 1000, T0 + ms(4)),
        Pairing::Ready(ready("r2", &[("image", "I2")]))
    );
}

#[test]
fn all_ports_skipped_runs_at_once_with_no_inputs() {
    let mut b = paired(&["image", "mask"]);
    assert_eq!(
        b.on_once_skipping("r1", &names(&["image", "mask"]), 1000, T0),
        Pairing::Ready(ready("r1", &[]))
    );
    assert!(b.waiting().is_empty());
    assert_eq!(b.next_deadline(), None);
}

#[test]
fn all_ports_skipped_with_timeout_zero_runs_at_once() {
    let mut b = paired(&["image", "mask"]);
    assert_eq!(
        b.on_once_skipping("r1", &names(&["mask", "image"]), 0, T0),
        Pairing::Ready(ready("r1", &[]))
    );
}

#[test]
fn timeout_names_only_the_missing_ports_that_were_not_skipped() {
    let mut b = paired(&["image", "mask", "depth"]);
    assert_eq!(
        b.on_once_skipping("r3", &names(&["mask"]), 1000, T0),
        Pairing::Waiting
    );
    let missing = b.expire(T0 + ms(1000));
    assert_eq!(
        missing,
        vec![Missing {
            request_id: s("r3"),
            ports: vec![s("image"), s("depth")]
        }]
    );
    assert_eq!(
        missing[0].detail(),
        "inputs 'image', 'depth' for request r3 did not arrive"
    );
}

#[test]
fn timeout_zero_fails_naming_only_the_ports_not_skipped() {
    let mut b = paired(&["image", "mask"]);
    assert_eq!(
        b.on_once_skipping("r1", &names(&["mask"]), 0, T0),
        Pairing::Missing(Missing {
            request_id: s("r1"),
            ports: vec![s("image")]
        })
    );
}

#[test]
fn skipping_applies_only_to_that_request() {
    let mut b = paired(&["image", "mask"]);
    assert_eq!(
        b.on_once_skipping("r1", &names(&["mask"]), 1000, T0),
        Pairing::Waiting
    );
    assert_eq!(b.on_once("r2", 1000, T0 + ms(1)), Pairing::Waiting);
    assert_eq!(
        data(&mut b, "image", "r2", "I2", T0 + ms(2)),
        vec![],
        "r2 still waits for mask"
    );
    assert_eq!(
        data(&mut b, "image", "r1", "I1", T0 + ms(3)),
        vec![ready("r1", &[("image", "I1")])]
    );
    assert_eq!(
        data(&mut b, "mask", "r2", "M2", T0 + ms(4)),
        vec![ready("r2", &[("image", "I2"), ("mask", "M2")])]
    );
}

#[test]
fn a_once_with_skipped_inputs_is_dispatched_like_any_once() {
    let mut d = Dispatcher::new("seg_a");
    let h = d.on_command(
        Command {
            request_id: s("r1"),
            step: s("seg_a"),
            mode: 1,
            params: vec![],
            timeout_ms: 1000,
            skipped_inputs: names(&["mask"]),
        },
        T0,
    );
    assert_eq!(
        h.action,
        Action::RunOnce {
            request_id: s("r1"),
            params: vec![]
        }
    );
    assert_eq!(d.once_requests(), vec!["r1"]);
}
