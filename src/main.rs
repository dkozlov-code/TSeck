use std::process::ExitCode;

use tseck::cli::{Action, help, parse_args};

fn main() -> ExitCode {
    match parse_args(std::env::args().skip(1)) {
        Ok(Action::Run) => {
            tseck::app::run();
            ExitCode::SUCCESS
        }
        Ok(Action::Version) => {
            println!("tseck {}", tseck::VERSION);
            ExitCode::SUCCESS
        }
        Ok(Action::Help) => {
            print!("{}", help());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}\n\nRun `tseck --help` for usage.");
            ExitCode::from(2)
        }
    }
}
