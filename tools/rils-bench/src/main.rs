mod args;
mod metrics;
mod process_memory;
mod runner;
mod scenarios;

fn main() -> std::process::ExitCode {
    runner::run()
}
