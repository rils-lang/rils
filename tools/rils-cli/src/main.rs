mod args;
mod commands;
mod repl;

use std::process::ExitCode;

const CLI_STACK_SIZE: usize = 16 * 1024 * 1024;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match std::thread::Builder::new()
        .name("rils-cli".into())
        .stack_size(CLI_STACK_SIZE)
        .spawn(move || commands::run(args))
    {
        Ok(handle) => match handle.join() {
            Ok(code) => code,
            Err(payload) => std::panic::resume_unwind(payload),
        },
        Err(_) => commands::run(std::env::args().skip(1).collect()),
    }
}
