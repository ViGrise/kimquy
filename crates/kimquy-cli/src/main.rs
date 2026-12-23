//! The `kimquy` command.

mod cli;

use std::process::ExitCode;

use clap::Parser;

fn main() -> ExitCode {
  match cli::run(cli::Cli::parse()) {
    Ok(()) => ExitCode::SUCCESS,
    Err(message) => {
      // A program with logs tells why it ends there, so its log files say it.
      if tracing::dispatcher::has_been_set() {
        tracing::error!("{message}");
      } else {
        eprintln!("kimquy: {message}");
      }
      ExitCode::FAILURE
    }
  }
}
