//! JSON Lines action log (D44): one core `LogRecord`, plus the pipeline name
//! and a timestamp, per line.
//!
//! Fields: `request_id`, `pipeline`, `step`, `state` (`"STARTED"`, `"DONE"`,
//! `"FAILED"`, `"TIMEOUT"`, `"SKIPPED"`, as in StepStatus), `duration_ms`,
//! `detail`, `stamp` (`{"sec", "nanosec"}`, as builtin_interfaces/Time).
//! `LogLine::to_json()` gives one line without a newline; `write_to` appends
//! it with `\n`; `LogLine::parse` reads one line back.

use pipeline_scheduler_app::{LogLine, Stamp};
use pipeline_scheduler_core::{LogRecord, StepState};
use serde_json::{json, Value};

fn record(step: &str, state: StepState, duration_ms: u64, detail: &str) -> LogRecord {
    LogRecord {
        request_id: "r7".into(),
        step: step.into(),
        state,
        duration_ms,
        detail: detail.into(),
    }
}

fn line(step: &str, state: StepState, duration_ms: u64, detail: &str) -> LogLine {
    LogLine::new(
        &record(step, state, duration_ms, detail),
        "vis",
        Stamp { sec: 1_796_745_600, nanosec: 250_000_000 },
    )
}

#[test]
fn line_carries_the_record_pipeline_and_stamp() {
    let l = line("seg_a", StepState::Done, 42, "");
    assert_eq!(l.request_id, "r7");
    assert_eq!(l.pipeline, "vis");
    assert_eq!(l.step, "seg_a");
    assert_eq!(l.state, StepState::Done);
    assert_eq!(l.duration_ms, 42);
    assert_eq!(l.detail, "");
    assert_eq!(l.stamp, Stamp { sec: 1_796_745_600, nanosec: 250_000_000 });
}

#[test]
fn json_has_the_agreed_field_names() {
    let text = line("seg_a", StepState::Failed, 42, "no prompt").to_json();
    let value: Value = serde_json::from_str(&text).expect("valid JSON");
    assert_eq!(
        value,
        json!({
            "request_id": "r7",
            "pipeline": "vis",
            "step": "seg_a",
            "state": "FAILED",
            "duration_ms": 42,
            "detail": "no prompt",
            "stamp": { "sec": 1_796_745_600, "nanosec": 250_000_000 },
        })
    );
}

#[test]
fn every_state_is_written_in_upper_case() {
    for (state, text) in [
        (StepState::Started, "STARTED"),
        (StepState::Done, "DONE"),
        (StepState::Failed, "FAILED"),
        (StepState::Timeout, "TIMEOUT"),
        (StepState::Skipped, "SKIPPED"),
    ] {
        let value: Value = serde_json::from_str(&line("s", state, 0, "").to_json()).unwrap();
        assert_eq!(value["state"], text);
    }
}

#[test]
fn one_record_is_one_line_even_if_detail_has_newlines() {
    let text = line("s", StepState::Failed, 1, "first\nsecond\r\nthird").to_json();
    assert!(!text.contains('\n') && !text.contains('\r'), "{text:?}");
}

#[test]
fn a_line_parses_back_to_the_same_record() {
    let l = line("s", StepState::Skipped, 0, "upstream a failed \"quoted\"\n");
    assert_eq!(LogLine::parse(&l.to_json()).expect("parse"), l);
}

#[test]
fn written_lines_end_with_newline_and_parse_line_by_line() {
    let lines = vec![
        line("a", StepState::Started, 0, ""),
        line("a", StepState::Done, 12, ""),
        line("b", StepState::Failed, 3, "bad\ninput"),
        line("c", StepState::Skipped, 0, "upstream b failed"),
    ];
    let mut out: Vec<u8> = Vec::new();
    for l in &lines {
        l.write_to(&mut out).expect("write");
    }
    let text = String::from_utf8(out).expect("utf-8");
    assert!(text.ends_with('\n'));
    let back: Vec<LogLine> = text.lines().map(|t| LogLine::parse(t).expect("parse")).collect();
    assert_eq!(back, lines);
}

#[test]
fn invalid_lines_are_errors() {
    assert!(LogLine::parse("not json").is_err());
    assert!(LogLine::parse(r#"{"request_id":"r1"}"#).is_err());
    let bad_state = line("s", StepState::Done, 0, "").to_json().replace("DONE", "FINISHED");
    assert!(LogLine::parse(&bad_state).is_err());
}
