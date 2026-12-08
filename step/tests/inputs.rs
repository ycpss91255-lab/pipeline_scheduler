//! Input pairing without ROS (issue #2; coordinator decision on #2: the
//! integration package pairs inputs by request_id).
//!
//! Data travels between modules on their own topics (D44) and ROS does not
//! order two topics, so a step's StepCommand may arrive before or after its
//! inputs. The package keeps, per input port, the inputs it received:
//! - paired port: keyed by the request_id the node's function extracts from
//!   the message (the package does not know data types, D2). At most
//!   `capacity` request_ids per port (parameter `scheduler.input_buffer`);
//!   past that the oldest is dropped. A second input for the same request
//!   on the same port replaces the first. An input is consumed when its
//!   ONCE runs.
//! - latest port (external input, e.g. a prompt; no request_id): only the
//!   newest message, not consumed, used by every ONCE.
//!
//! A ONCE runs as soon as every port has its input (`Ready`). It waits at
//! most `StepCommand.timeout_ms`; when that passes first, FAILED with a
//! detail naming the missing ports. `timeout_ms = 0` means "do not wait":
//! run now if everything is there, otherwise fail now. The deadline is
//! checked before events: an input arriving at the deadline is too late.
//!
//! Time is passed in (fake clock): `Duration` since the clock's epoch.

use std::collections::BTreeMap;
use std::time::Duration;

use pipeline_scheduler_step::inputs::{InputBuffer, InputKind, Missing, Pairing, Ready};

const T0: Duration = Duration::from_secs(1_796_745_600);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn s(v: &str) -> String {
    v.to_string()
}

/// One paired port `in`, capacity 4.
fn single() -> InputBuffer<String> {
    let mut b = InputBuffer::new(4).expect("capacity 4");
    b.add_port("in", InputKind::Paired).expect("port in");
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

fn data(b: &mut InputBuffer<String>, port: &str, request_id: &str, v: &str, now: Duration) -> Vec<Ready<String>> {
    b.on_data(port, request_id, s(v), now)
        .unwrap_or_else(|e| panic!("on_data({port}, {request_id}): {e}"))
}

// --- setup --------------------------------------------------------------------

#[test]
fn capacity_zero_is_an_error() {
    let err = InputBuffer::<String>::new(0).err().expect("capacity 0 must be rejected");
    assert!(err.to_string().contains("scheduler.input_buffer"), "error names the parameter: {err}");
}

#[test]
fn a_port_registered_twice_is_an_error_naming_it() {
    let mut b = single();
    let err = b.add_port("in", InputKind::Latest).err().expect("duplicate port");
    assert!(err.to_string().contains("'in'"), "error names the port: {err}");
}

#[test]
fn data_for_an_unknown_port_is_an_error_naming_it() {
    let mut b = single();
    let err = b.on_data("nope", "r1", s("x"), T0).err().expect("unknown port");
    assert!(err.to_string().contains("'nope'"), "error names the port: {err}");
}

// --- order of arrival -------------------------------------------------------------

#[test]
fn data_first_the_command_runs_at_once_with_that_input() {
    let mut b = single();
    assert_eq!(data(&mut b, "in", "r1", "A", T0), vec![], "no ONCE waiting yet");
    assert_eq!(b.on_once("r1", 1000, T0 + ms(5)), Pairing::Ready(ready("r1", &[("in", "A")])));
    assert!(b.waiting().is_empty());
}

#[test]
fn command_first_it_waits_and_runs_when_the_input_arrives() {
    let mut b = single();
    assert_eq!(b.on_once("r1", 1000, T0), Pairing::Waiting);
    assert_eq!(b.waiting(), vec!["r1"]);
    assert_eq!(b.expire(T0 + ms(500)), vec![], "not due yet");
    assert_eq!(data(&mut b, "in", "r1", "A", T0 + ms(500)), vec![ready("r1", &[("in", "A")])]);
    assert!(b.waiting().is_empty());
    assert_eq!(b.expire(T0 + ms(2000)), vec![], "a request that ran does not expire");
}

#[test]
fn with_several_paired_ports_it_runs_only_when_all_arrived() {
    let mut b = InputBuffer::new(4).unwrap();
    b.add_port("image", InputKind::Paired).unwrap();
    b.add_port("mask", InputKind::Paired).unwrap();
    assert_eq!(data(&mut b, "image", "r1", "I", T0), vec![]);
    assert_eq!(b.on_once("r1", 1000, T0 + ms(1)), Pairing::Waiting, "mask still missing");
    assert_eq!(
        data(&mut b, "mask", "r1", "M", T0 + ms(2)),
        vec![ready("r1", &[("image", "I"), ("mask", "M")])]
    );
}

#[test]
fn another_requests_data_is_never_taken() {
    let mut b = single();
    data(&mut b, "in", "r0", "OLD", T0);
    assert_eq!(b.on_once("r1", 1000, T0 + ms(1)), Pairing::Waiting, "r0's input is not r1's");
    assert_eq!(data(&mut b, "in", "r2", "OTHER", T0 + ms(2)), vec![], "r2 is not waiting");
    assert_eq!(b.waiting(), vec!["r1"]);
    assert_eq!(data(&mut b, "in", "r1", "MINE", T0 + ms(3)), vec![ready("r1", &[("in", "MINE")])]);
    assert_eq!(b.on_once("r2", 1000, T0 + ms(4)), Pairing::Ready(ready("r2", &[("in", "OTHER")])));
}

#[test]
fn several_onces_wait_side_by_side() {
    let mut b = single();
    assert_eq!(b.on_once("r1", 1000, T0), Pairing::Waiting);
    assert_eq!(b.on_once("r2", 1000, T0 + ms(1)), Pairing::Waiting);
    assert_eq!(b.waiting(), vec!["r1", "r2"], "in arrival order");
    assert_eq!(data(&mut b, "in", "r2", "B", T0 + ms(2)), vec![ready("r2", &[("in", "B")])]);
    assert_eq!(data(&mut b, "in", "r1", "A", T0 + ms(3)), vec![ready("r1", &[("in", "A")])]);
}

#[test]
fn an_input_is_consumed_when_its_once_runs() {
    let mut b = single();
    data(&mut b, "in", "r1", "A", T0);
    assert!(matches!(b.on_once("r1", 1000, T0 + ms(1)), Pairing::Ready(_)));
    assert_eq!(b.on_once("r1", 1000, T0 + ms(2)), Pairing::Waiting, "A was used by the first ONCE");
}

#[test]
fn a_second_input_for_the_same_request_replaces_the_first() {
    let mut b = single();
    data(&mut b, "in", "r1", "A", T0);
    data(&mut b, "in", "r1", "A2", T0 + ms(1));
    assert_eq!(b.on_once("r1", 1000, T0 + ms(2)), Pairing::Ready(ready("r1", &[("in", "A2")])));
}

// --- capacity -------------------------------------------------------------------

#[test]
fn past_the_capacity_the_oldest_input_is_dropped() {
    let mut b = InputBuffer::new(2).unwrap();
    b.add_port("in", InputKind::Paired).unwrap();
    data(&mut b, "in", "r1", "A", T0);
    data(&mut b, "in", "r2", "B", T0 + ms(1));
    data(&mut b, "in", "r3", "C", T0 + ms(2)); // drops r1
    assert_eq!(b.on_once("r1", 1000, T0 + ms(3)), Pairing::Waiting, "r1 was dropped");
    assert_eq!(b.on_once("r2", 1000, T0 + ms(4)), Pairing::Ready(ready("r2", &[("in", "B")])));
    assert_eq!(b.on_once("r3", 1000, T0 + ms(5)), Pairing::Ready(ready("r3", &[("in", "C")])));
}

#[test]
fn the_capacity_counts_per_port() {
    let mut b = InputBuffer::new(1).unwrap();
    b.add_port("image", InputKind::Paired).unwrap();
    b.add_port("mask", InputKind::Paired).unwrap();
    data(&mut b, "image", "r1", "I", T0);
    data(&mut b, "mask", "r1", "M", T0 + ms(1));
    assert_eq!(
        b.on_once("r1", 1000, T0 + ms(2)),
        Pairing::Ready(ready("r1", &[("image", "I"), ("mask", "M")]))
    );
}

// --- timeout --------------------------------------------------------------------

#[test]
fn timeout_fails_naming_the_missing_port() {
    let mut b = single();
    assert_eq!(b.on_once("r3", 1000, T0), Pairing::Waiting);
    assert_eq!(b.next_deadline(), Some(T0 + ms(1000)));
    assert_eq!(b.expire(T0 + ms(999)), vec![]);
    let missing = b.expire(T0 + ms(1000));
    assert_eq!(missing, vec![Missing { request_id: s("r3"), ports: vec![s("in")] }]);
    assert_eq!(missing[0].detail(), "input 'in' for request r3 did not arrive");
    assert!(b.waiting().is_empty());
    assert_eq!(b.next_deadline(), None);
    assert_eq!(b.expire(T0 + ms(5000)), vec![], "reported once");
}

#[test]
fn timeout_names_only_the_ports_still_missing() {
    let mut b = InputBuffer::new(4).unwrap();
    b.add_port("image", InputKind::Paired).unwrap();
    b.add_port("mask", InputKind::Paired).unwrap();
    b.add_port("depth", InputKind::Paired).unwrap();
    b.on_once("r3", 1000, T0);
    data(&mut b, "mask", "r3", "M", T0 + ms(10));
    let missing = b.expire(T0 + ms(1000));
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].ports, vec![s("image"), s("depth")], "in registration order");
    assert_eq!(missing[0].detail(), "inputs 'image', 'depth' for request r3 did not arrive");
}

#[test]
fn an_input_at_the_deadline_is_too_late() {
    let mut b = single();
    b.on_once("r1", 1000, T0);
    assert_eq!(data(&mut b, "in", "r1", "A", T0 + ms(1000)), vec![], "deadline checked first");
    let missing = b.expire(T0 + ms(1000));
    assert_eq!(missing, vec![Missing { request_id: s("r1"), ports: vec![s("in")] }]);
}

#[test]
fn next_deadline_is_the_earliest_waiting_one() {
    let mut b = single();
    assert_eq!(b.next_deadline(), None);
    b.on_once("r1", 3000, T0);
    b.on_once("r2", 1000, T0 + ms(100));
    assert_eq!(b.next_deadline(), Some(T0 + ms(1100)));
    let missing = b.expire(T0 + ms(1100));
    assert_eq!(missing.iter().map(|m| m.request_id.as_str()).collect::<Vec<_>>(), vec!["r2"]);
    assert_eq!(b.next_deadline(), Some(T0 + ms(3000)));
}

#[test]
fn timeout_zero_runs_now_when_everything_is_there() {
    let mut b = single();
    data(&mut b, "in", "r1", "A", T0);
    assert_eq!(b.on_once("r1", 0, T0 + ms(1)), Pairing::Ready(ready("r1", &[("in", "A")])));
}

#[test]
fn timeout_zero_fails_now_when_an_input_is_missing() {
    let mut b = single();
    assert_eq!(
        b.on_once("r1", 0, T0),
        Pairing::Missing(Missing { request_id: s("r1"), ports: vec![s("in")] })
    );
    assert!(b.waiting().is_empty(), "nothing left waiting");
    assert_eq!(b.next_deadline(), None);
}

// --- latest (external) ports ----------------------------------------------------

#[test]
fn a_latest_port_gives_the_newest_message_without_a_request_id() {
    let mut b = single();
    b.add_port("prompt", InputKind::Latest).unwrap();
    data(&mut b, "prompt", "", "P1", T0);
    data(&mut b, "prompt", "", "P2", T0 + ms(1));
    data(&mut b, "in", "r1", "A", T0 + ms(2));
    assert_eq!(
        b.on_once("r1", 1000, T0 + ms(3)),
        Pairing::Ready(ready("r1", &[("in", "A"), ("prompt", "P2")]))
    );
}

#[test]
fn a_latest_port_ignores_any_request_id_and_is_not_consumed() {
    let mut b = InputBuffer::new(4).unwrap();
    b.add_port("prompt", InputKind::Latest).unwrap();
    data(&mut b, "prompt", "whatever", "P", T0);
    assert_eq!(b.on_once("r1", 1000, T0 + ms(1)), Pairing::Ready(ready("r1", &[("prompt", "P")])));
    assert_eq!(b.on_once("r2", 1000, T0 + ms(2)), Pairing::Ready(ready("r2", &[("prompt", "P")])));
}

#[test]
fn a_once_waits_for_a_latest_port_that_never_had_a_message() {
    let mut b = single();
    b.add_port("prompt", InputKind::Latest).unwrap();
    data(&mut b, "in", "r1", "A", T0);
    assert_eq!(b.on_once("r1", 1000, T0 + ms(1)), Pairing::Waiting);
    assert_eq!(
        data(&mut b, "prompt", "", "P", T0 + ms(2)),
        vec![ready("r1", &[("in", "A"), ("prompt", "P")])]
    );
}

#[test]
fn a_latest_message_can_complete_several_waiting_onces() {
    // One prompt message completes every ONCE that only waited for it.
    let mut b = InputBuffer::new(4).unwrap();
    b.add_port("prompt", InputKind::Latest).unwrap();
    assert_eq!(b.on_once("r1", 1000, T0), Pairing::Waiting);
    assert_eq!(b.on_once("r2", 1000, T0 + ms(1)), Pairing::Waiting);
    assert_eq!(
        data(&mut b, "prompt", "", "P", T0 + ms(2)),
        vec![ready("r1", &[("prompt", "P")]), ready("r2", &[("prompt", "P")])],
        "in arrival order"
    );
    assert!(b.waiting().is_empty());
}

#[test]
fn no_ports_runs_at_once() {
    let mut b = InputBuffer::<String>::new(4).unwrap();
    assert_eq!(b.on_once("r1", 1000, T0), Pairing::Ready(ready("r1", &[])));
}
