//! Wiring layer 4 without ROS (issue #2, 第二刀; doc/contract.md 4, G9):
//! the node applies only the entries for its own step, over the topics of
//! layers 1–3; every announcement is the full table and replaces the last
//! one, so a port it no longer mentions goes back to layers 1–3; with
//! `scheduler.wiring.enabled = false` announcements are ignored. `apply`
//! returns the ports whose topic changed (the publishers / subscribers to
//! rebuild).

use std::collections::BTreeMap;

use pipeline_scheduler_step::wiring::{Change, Direction, Entry, PortTopics, WiringState};

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn e(step: &str, port: &str, topic: &str) -> Entry {
    Entry {
        step: step.to_string(),
        port: port.to_string(),
        topic: topic.to_string(),
    }
}

fn ch(direction: Direction, port: &str, topic: &str) -> Change {
    Change {
        direction,
        port: port.to_string(),
        topic: topic.to_string(),
    }
}

/// seg_a instance of the contract 4 example: layers 1–3 result.
fn base() -> PortTopics {
    PortTopics {
        inputs: map(&[("frame", "/cam1/image"), ("prompt", "~/input/prompt")]),
        outputs: map(&[("segmentation", "~/output/segmentation")]),
    }
}

/// Full table of the contract 4 example.
fn example_table() -> Vec<Entry> {
    vec![
        e("src", "frame", "/vision/vision_v1/src/frame"),
        e("seg_a", "frame", "/vision/vision_v1/src/frame"),
        e("seg_b", "frame", "/vision/vision_v1/src/frame"),
        e("seg_a", "segmentation", "/vision/vision_v1/seg_a/segmentation"),
        e("cmp", "target", "/vision/vision_v1/seg_a/segmentation"),
        e("seg_b", "segmentation", "/vision/vision_v1/seg_b/segmentation"),
        e("cmp", "reference", "/vision/vision_v1/seg_b/segmentation"),
        e("depth", "segmentation", "/vision/vision_v1/seg_a/segmentation"),
        e("seg_a", "prompt", "/vision/prompt/a"),
        e("seg_b", "prompt", "/vision/prompt/b"),
        e("cmp", "result", "/vision/vision_v1/cmp/result"),
        e("depth", "geometry", "/vision/vision_v1/depth/geometry"),
    ]
}

fn sorted(mut v: Vec<Change>) -> Vec<Change> {
    v.sort_by(|a, b| (a.direction, &a.port).cmp(&(b.direction, &b.port)));
    v
}

#[test]
fn before_any_announcement_topics_are_layers_1_to_3() {
    let w = WiringState::new("seg_a", true, base());
    assert_eq!(w.topics(), &base());
}

#[test]
fn contract_example_applies_only_own_entries() {
    let mut w = WiringState::new("seg_a", true, base());
    let changes = w.apply(&example_table());
    assert_eq!(
        w.topics(),
        &PortTopics {
            inputs: map(&[
                ("frame", "/vision/vision_v1/src/frame"),
                ("prompt", "/vision/prompt/a"),
            ]),
            outputs: map(&[("segmentation", "/vision/vision_v1/seg_a/segmentation")]),
        }
    );
    assert_eq!(
        sorted(changes),
        sorted(vec![
            ch(Direction::Input, "frame", "/vision/vision_v1/src/frame"),
            ch(Direction::Input, "prompt", "/vision/prompt/a"),
            ch(Direction::Output, "segmentation", "/vision/vision_v1/seg_a/segmentation"),
        ])
    );
}

#[test]
fn entries_of_other_steps_change_nothing() {
    let mut w = WiringState::new("seg_a", true, base());
    let changes = w.apply(&[
        e("seg_b", "frame", "/x/frame"),
        e("seg_a_2", "prompt", "/x/prompt"),
    ]);
    assert!(changes.is_empty(), "{changes:?}");
    assert_eq!(w.topics(), &base());
}

#[test]
fn ports_the_node_does_not_have_are_not_added() {
    let mut w = WiringState::new("seg_a", true, base());
    let changes = w.apply(&[e("seg_a", "depth", "/x/depth")]);
    assert!(changes.is_empty(), "{changes:?}");
    assert_eq!(w.topics(), &base());
}

#[test]
fn port_left_out_of_a_new_table_goes_back_to_layers_1_to_3() {
    let mut w = WiringState::new("seg_a", true, base());
    w.apply(&example_table());
    // New full table: only frame is wired now.
    let changes = w.apply(&[e("seg_a", "frame", "/vision/vision_v1/src/frame")]);
    assert_eq!(
        w.topics(),
        &PortTopics {
            inputs: map(&[
                ("frame", "/vision/vision_v1/src/frame"),
                ("prompt", "~/input/prompt"),
            ]),
            outputs: map(&[("segmentation", "~/output/segmentation")]),
        }
    );
    assert_eq!(
        sorted(changes),
        sorted(vec![
            ch(Direction::Input, "prompt", "~/input/prompt"),
            ch(Direction::Output, "segmentation", "~/output/segmentation"),
        ])
    );
}

#[test]
fn empty_table_restores_every_port() {
    let mut w = WiringState::new("seg_a", true, base());
    w.apply(&example_table());
    let changes = w.apply(&[]);
    assert_eq!(w.topics(), &base());
    assert_eq!(changes.len(), 3, "{changes:?}");
}

#[test]
fn same_table_again_changes_nothing() {
    let mut w = WiringState::new("seg_a", true, base());
    w.apply(&example_table());
    assert!(w.apply(&example_table()).is_empty());
}

#[test]
fn entry_equal_to_current_topic_is_not_a_change() {
    let mut w = WiringState::new("seg_a", true, base());
    let changes = w.apply(&[e("seg_a", "frame", "/cam1/image")]);
    assert!(changes.is_empty(), "{changes:?}");
}

#[test]
fn changed_topic_for_already_wired_port_is_a_change() {
    let mut w = WiringState::new("seg_a", true, base());
    w.apply(&[e("seg_a", "frame", "/a")]);
    let changes = w.apply(&[e("seg_a", "frame", "/b")]);
    assert_eq!(changes, vec![ch(Direction::Input, "frame", "/b")]);
    assert_eq!(w.topics().inputs["frame"], "/b");
}

#[test]
fn disabled_layer_4_ignores_announcements() {
    let mut w = WiringState::new("seg_a", false, base());
    let changes = w.apply(&example_table());
    assert!(changes.is_empty(), "{changes:?}");
    assert_eq!(w.topics(), &base());
}

#[test]
fn duplicate_step_port_entry_later_one_wins() {
    let mut w = WiringState::new("seg_a", true, base());
    let changes = w.apply(&[
        e("seg_a", "frame", "/first"),
        e("seg_b", "frame", "/other"),
        e("seg_a", "frame", "/second"),
    ]);
    assert_eq!(w.topics().inputs["frame"], "/second");
    assert_eq!(changes, vec![ch(Direction::Input, "frame", "/second")]);
}
