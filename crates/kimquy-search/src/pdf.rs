//! The text of PDF files. They come from anywhere, and reading one takes a
//! large parser, so a separate process reads each file: one that breaks the
//! parser, or keeps it busy, costs that file's text alone.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::MAX_CONTENTS;

/// How long reading one file may take.
const TIMEOUT: Duration = Duration::from_secs(60);

/// Largest PDF file that is read.
const MAX_PDF: u64 = 512 << 20;

/// How often a running reader is looked at.
const POLL: Duration = Duration::from_millis(20);

/// The program that reads PDF files for the index. It is called with
/// `args`, the file and a path, calls [`write_pdf_text`] with both, and
/// exits with success.
#[derive(Debug, Clone)]
pub struct PdfReader {
  /// The program.
  pub program: PathBuf,
  /// Arguments before the two paths.
  pub args: Vec<String>,
  /// Folder for the texts while they are read.
  pub scratch: PathBuf,
}

impl PdfReader {
  /// The text of the PDF file at `path`.
  pub(crate) fn text_of(&self, path: &Path) -> io::Result<String> {
    if fs::metadata(path)?.len() > MAX_PDF {
      return Err(io::Error::other("the PDF file is too large to index"));
    }
    fs::create_dir_all(&self.scratch)?;
    let out = self
      .scratch
      .join(format!("pdf-text-{}", std::process::id()));
    let read = self.run(path, &out).and_then(|()| fs::read(&out));
    let _ = fs::remove_file(&out);
    Ok(String::from_utf8_lossy(&read?).into_owned())
  }

  fn run(&self, path: &Path, out: &Path) -> io::Result<()> {
    let mut reader = Command::new(&self.program)
      .args(&self.args)
      .arg(path)
      .arg(out)
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .spawn()?;
    let deadline = Instant::now() + TIMEOUT;
    loop {
      if let Some(status) = reader.try_wait()? {
        return status
          .success()
          .then_some(())
          .ok_or_else(|| io::Error::other("the PDF file has no readable text"));
      }
      if Instant::now() >= deadline {
        reader.kill()?;
        reader.wait()?;
        return Err(io::ErrorKind::TimedOut.into());
      }
      std::thread::sleep(POLL);
    }
  }
}

/// Writes the text layer of the PDF file at `path` to `out`, up to
/// [`MAX_CONTENTS`]. The process that calls it should do nothing else, since
/// a malformed file may end it.
pub fn write_pdf_text(path: &Path, out: &Path) -> io::Result<()> {
  let mut text = pdf_extract::extract_text(path)
    .map_err(|e| io::Error::other(e.to_string()))?
    .into_bytes();
  text.truncate(MAX_CONTENTS as usize);
  fs::write(out, text)
}
