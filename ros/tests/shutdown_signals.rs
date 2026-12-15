use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use pipeline_scheduler::rclrs::*;
use pipeline_scheduler::shutdown::halt_on_signals;

#[test]
fn sigint_stops_the_second_spin() {
    check_second_spin(libc::SIGINT, "228");
}

#[test]
fn sigterm_stops_the_second_spin() {
    check_second_spin(libc::SIGTERM, "229");
}

fn check_second_spin(signal: libc::c_int, domain: &str) {
    let thread = std::thread::current();
    let test = thread.name().unwrap();
    if std::env::var_os("TEST_SHUTDOWN_CHILD").is_none() {
        let output = Command::new("timeout")
            .args(["--kill-after=2", "15"])
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env("TEST_SHUTDOWN_CHILD", "1")
            .env("ROS_LOCALHOST_ONLY", "1")
            .env("ROS_DOMAIN_ID", domain)
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && log.contains("second signal raised"),
            "{}\n{log}",
            output.status
        );
        return;
    }

    let context = Context::default_from_env().unwrap();
    let mut executor = context.create_basic_executor();
    let _node = executor.create_node(test).unwrap();
    halt_on_signals(executor.commands().clone()).unwrap();

    let limit = Duration::from_secs(5);
    let options = || SpinOptions::default().timeout(limit);
    assert_eq!(unsafe { libc::raise(signal) }, 0);
    let start = Instant::now();
    executor.spin(options()).first_error().expect("first spin");
    assert!(start.elapsed() < limit, "first spin timed out");
    eprintln!("first spin returned");

    let (tx, rx) = mpsc::channel();
    drop(executor.commands().run(async move {
        tx.send(unsafe { libc::raise(signal) }).unwrap();
    }));
    let start = Instant::now();
    let result = executor.spin(options());
    let elapsed = start.elapsed();
    assert_eq!(rx.try_recv().expect("second spin ran the signal task"), 0);
    eprintln!("second signal raised");
    result.first_error().expect("second spin");
    assert!(elapsed < limit, "second spin timed out");
}
