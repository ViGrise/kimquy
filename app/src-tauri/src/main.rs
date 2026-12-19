//! The Kimquy desktop app.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
  // The node reads each PDF file in a process of its own, this program with
  // these arguments.
  let mut arguments = std::env::args_os().skip(1);
  if arguments
    .next()
    .is_some_and(|first| first == kimquy_app::PDF_TEXT)
  {
    if let (Some(file), Some(out)) = (arguments.next(), arguments.next())
      && let Err(e) = kimquy_app::write_pdf_text(file.as_ref(), out.as_ref())
    {
      eprintln!("{e}");
      std::process::exit(1);
    }
    return;
  }
  if let Err(e) = kimquy_app::run() {
    eprintln!("kimquy: {e}");
    std::process::exit(1);
  }
}
