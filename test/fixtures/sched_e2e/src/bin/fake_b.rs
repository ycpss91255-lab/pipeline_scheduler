//! Fake module `fake_b` (step b): `b(<input>)`.

fn transform(data: &str, _params: &[(String, String)]) -> String {
    format!("b({data})")
}

fn main() -> std::process::ExitCode {
    sched_e2e_nodes::main("fake_b", transform)
}
