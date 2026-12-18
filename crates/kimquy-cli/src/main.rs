//! The `kimquy` command.
//!
//! Argument parsing moves to `clap` once real subcommands exist. Planned
//! subcommands (see `docs/design.md`, section 9):
//! `folder add|status`, `store ls`, `search`, `mount`, `pin`,
//! `catalog subscribe|list`.

use std::process::ExitCode;

const USAGE: &str = "\
kimquy - decentralized preservation network

USAGE:
    kimquy <COMMAND>

COMMANDS:
    version    Print version
    help       Print this message

Planned: folder, store, search, mount, pin, catalog
";

fn main() -> ExitCode {
  let command = std::env::args().nth(1);
  match command.as_deref() {
    None | Some("help" | "-h" | "--help") => {
      print!("{USAGE}");
      ExitCode::SUCCESS
    }
    Some("version" | "-V" | "--version") => {
      println!("kimquy {}", kimquy_node::VERSION);
      ExitCode::SUCCESS
    }
    Some(other) => {
      eprintln!("kimquy: unknown command '{other}'\n");
      eprint!("{USAGE}");
      ExitCode::FAILURE
    }
  }
}
