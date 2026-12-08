//! Fake module `fake_b` (step b): `b(<input>)`.
//! Its input is a's output, paired by request id. It declares no request
//! parameter, so it ignores `delay_out_ms`.

fn transform(data: &str, _params: &[(String, String)]) -> String {
    format!("b({data})")
}

fn main() -> std::process::ExitCode {
    sched_e2e_nodes::main("fake_b", sched_e2e_nodes::Input::Paired, false, transform)
}
