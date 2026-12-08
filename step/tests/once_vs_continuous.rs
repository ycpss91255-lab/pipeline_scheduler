//! A ONCE still waiting for its inputs when CONTINUOUS or STOP arrives
//! (issue #2, lead decision), pure logic with a fake clock.
//!
//! - CONTINUOUS: every ONCE still waiting for inputs ends FAILED, detail
//!   "step switched to continuous" ([`SWITCHED_TO_CONTINUOUS`]), in arrival
//!   order, before CONTINUOUS reports STARTED. Their inputs no longer run
//!   them and they never expire later. A ONCE that already has its inputs
//!   (the node is running it) is not touched.
//! - STOP does not cancel a waiting ONCE (STOP during ONCE is ignored): it
//!   keeps waiting and runs when its inputs arrive.
//!
//! The ROS layer does, on CONTINUOUS: `InputBuffer::cancel_waiting()`, then
//! `Dispatcher::finish(id, Failed(SWITCHED_TO_CONTINUOUS))` for each, then
//! `Dispatcher::on_command`.

use std::time::Duration;

use pipeline_scheduler_step::command::{
    Action, Command, Dispatcher, Outcome, SWITCHED_TO_CONTINUOUS,
};
use pipeline_scheduler_step::inputs::{InputBuffer, InputKind, Pairing};
use pipeline_scheduler_step::status::{State, Status};

const T0: Duration = Duration::from_secs(1_796_745_600);
const ONCE: u8 = 1;
const CONTINUOUS: u8 = 2;
const STOP: u8 = 3;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn cmd(request_id: &str, mode: u8) -> Command {
    Command {
        request_id: request_id.to_string(),
        step: "seg_a".to_string(),
        mode,
        params: vec![],
        timeout_ms: 1000,
    }
}

fn buffer() -> InputBuffer<String> {
    let mut b = InputBuffer::new(4).unwrap();
    b.add_port("in", InputKind::Paired).unwrap();
    b
}

/// A ONCE for `id` at `now` through both parts, as the ROS layer does.
fn once(d: &mut Dispatcher, b: &mut InputBuffer<String>, id: &str, now: Duration) -> Pairing<String> {
    let h = d.on_command(cmd(id, ONCE), now);
    assert!(matches!(h.action, Action::RunOnce { .. }), "{:?}", h.action);
    b.on_once(id, 1000, now)
}

/// CONTINUOUS for `id` at `now`, as the ROS layer does: the statuses to publish.
fn continuous(d: &mut Dispatcher, b: &mut InputBuffer<String>, id: &str, now: Duration) -> Vec<Status> {
    let mut statuses: Vec<Status> = b
        .cancel_waiting()
        .into_iter()
        .filter_map(|w: String| d.finish(&w, Outcome::Failed(SWITCHED_TO_CONTINUOUS.to_string()), now))
        .collect();
    let h = d.on_command(cmd(id, CONTINUOUS), now);
    assert!(matches!(h.action, Action::StartContinuous { .. }), "{:?}", h.action);
    statuses.extend(h.statuses);
    statuses
}

fn brief(statuses: &[Status]) -> Vec<(&str, State, &str)> {
    statuses.iter().map(|s| (s.request_id.as_str(), s.state, s.detail.as_str())).collect()
}

#[test]
fn the_detail_text() {
    assert_eq!(SWITCHED_TO_CONTINUOUS, "step switched to continuous");
}

#[test]
fn cancel_waiting_returns_the_waiting_onces_in_arrival_order_and_forgets_them() {
    let mut b = buffer();
    assert_eq!(b.cancel_waiting(), Vec::<String>::new(), "nothing waiting");
    b.on_once("r1", 1000, T0);
    b.on_once("r2", 1000, T0 + ms(1));
    assert_eq!(b.cancel_waiting(), vec!["r1".to_string(), "r2".to_string()]);
    assert!(b.waiting().is_empty());
    assert_eq!(b.next_deadline(), None);
    assert_eq!(b.on_data("in", "r1", "A".to_string(), T0 + ms(2)).unwrap(), vec![], "r1 no longer runs");
    assert_eq!(b.expire(T0 + ms(5000)), vec![], "and never expires");
}

#[test]
fn continuous_fails_a_waiting_once_then_starts() {
    let (mut d, mut b) = (Dispatcher::new("seg_a"), buffer());
    assert_eq!(once(&mut d, &mut b, "r1", T0), Pairing::Waiting);
    let statuses = continuous(&mut d, &mut b, "r-c", T0 + ms(40));
    assert_eq!(
        brief(&statuses),
        vec![
            ("r1", State::Failed, "step switched to continuous"),
            ("r-c", State::Started, ""),
        ]
    );
    assert_eq!(statuses[0].duration_ms, 40);
    assert!(d.once_requests().is_empty());
    assert_eq!(d.continuous_request(), Some("r-c"));
}

#[test]
fn every_waiting_once_fails_in_arrival_order() {
    let (mut d, mut b) = (Dispatcher::new("seg_a"), buffer());
    once(&mut d, &mut b, "r1", T0);
    once(&mut d, &mut b, "r2", T0 + ms(1));
    let statuses = continuous(&mut d, &mut b, "r-c", T0 + ms(2));
    assert_eq!(
        brief(&statuses),
        vec![
            ("r1", State::Failed, "step switched to continuous"),
            ("r2", State::Failed, "step switched to continuous"),
            ("r-c", State::Started, ""),
        ]
    );
}

#[test]
fn a_once_that_already_has_its_inputs_is_not_cancelled() {
    let (mut d, mut b) = (Dispatcher::new("seg_a"), buffer());
    b.on_data("in", "r1", "A".to_string(), T0).unwrap();
    assert!(matches!(once(&mut d, &mut b, "r1", T0 + ms(1)), Pairing::Ready(_)), "the node runs r1");
    let statuses = continuous(&mut d, &mut b, "r-c", T0 + ms(2));
    assert_eq!(brief(&statuses), vec![("r-c", State::Started, "")]);
    assert_eq!(d.once_requests(), vec!["r1"], "r1 still ends with the node's own result");
}

#[test]
fn stop_does_not_cancel_a_waiting_once() {
    let (mut d, mut b) = (Dispatcher::new("seg_a"), buffer());
    assert_eq!(once(&mut d, &mut b, "r1", T0), Pairing::Waiting);
    let h = d.on_command(cmd("r1", STOP), T0 + ms(10));
    assert_eq!(h.action, Action::Ignore);
    assert!(h.statuses.is_empty());
    assert_eq!(b.waiting(), vec!["r1"], "still waiting");
    let ready = b.on_data("in", "r1", "A".to_string(), T0 + ms(20)).unwrap();
    assert_eq!(ready.len(), 1, "runs when its input arrives");
    let done = d.finish("r1", Outcome::Done, T0 + ms(30)).expect("r1 still running");
    assert_eq!((done.state, done.duration_ms), (State::Done, 30));
}
