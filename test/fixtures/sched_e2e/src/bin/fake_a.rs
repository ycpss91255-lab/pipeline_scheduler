//! Fake module `fake_a` (step a): `a(<input>;level=<Run.params level>)`.
//! Its input is external (the prompt): the newest message, no request id.
//! It declares and reads `delay_out_ms` and `done_detail` (module.toml
//! `[request_params]`).

fn transform(data: &str, params: &[(String, String)]) -> String {
    let level = params.iter().find(|(k, _)| k == "level").map_or("-", |(_, v)| v.as_str());
    format!("a({data};level={level})")
}

fn main() -> std::process::ExitCode {
    sched_e2e_nodes::main("fake_a", sched_e2e_nodes::Input::Latest, true, transform)
}
