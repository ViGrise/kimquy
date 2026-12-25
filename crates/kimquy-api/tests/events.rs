//! The stream that tells a browser of changes.

#![cfg(feature = "http")]

use std::error::Error;
use std::io::{BufRead, BufReader};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kimquy_api::{Api, Host, NodeState, Places, Restart, http};
use tokio::sync::{oneshot, watch};

type TestResult = Result<(), Box<dyn Error>>;

struct Busy(watch::Sender<u64>);

impl Host for Busy {
  fn state(&self) -> NodeState {
    NodeState::Starting
  }

  fn restart(&self) -> Restart {
    Restart::Done
  }

  fn changes(&self) -> Option<watch::Receiver<u64>> {
    Some(self.0.subscribe())
  }
}

fn listen(base: &str, token: &str) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
  let agent: ureq::Agent = ureq::Agent::config_builder()
    .http_status_as_error(false)
    .build()
    .into();
  agent
    .get(format!("{base}/api/events"))
    .header("Authorization", format!("Bearer {token}"))
    .call()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_hears_of_changes_at_once_and_never_holds_the_server() -> TestResult {
  let work = tempfile::tempdir()?;
  let places = Places {
    store: work.path().join("store"),
    config: work.path().join("kimquy.toml"),
  };
  let changes = watch::Sender::new(0);
  let api = Api::new(places, Arc::new(Busy(changes.clone())));
  let token = "ab".repeat(32);
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
  let base = format!("http://{}", listener.local_addr()?);
  let (stop, stopped) = oneshot::channel::<()>();
  let server = tokio::spawn(http::serve(
    listener,
    http::router(api, &token, None),
    async {
      let _ = stopped.await;
    },
  ));

  let (address, wrong) = (base.clone(), "cd".repeat(32));
  let refused = tokio::task::spawn_blocking(move || listen(&address, &wrong)).await??;
  assert_eq!(refused.status().as_u16(), 401);

  let answer = tokio::task::spawn_blocking(move || listen(&base, &token)).await??;
  assert_eq!(answer.status().as_u16(), 200);
  let heard = tokio::task::spawn_blocking(move || {
    let began = Instant::now();
    let lines = BufReader::new(answer.into_body().into_reader()).lines();
    lines
      .map_while(Result::ok)
      .filter(|line| line.starts_with("data:"))
      .map(|_| began.elapsed())
      .collect::<Vec<_>>()
  });
  // Many changes in a row are one event, and a later one is another.
  for _ in 0..50 {
    changes.send_modify(|count| *count += 1);
  }
  tokio::time::sleep(Duration::from_millis(1000)).await;
  changes.send_modify(|count| *count += 1);
  tokio::time::sleep(Duration::from_millis(700)).await;

  let _ = stop.send(());
  tokio::time::timeout(Duration::from_secs(3), server).await???;
  let heard = heard.await?;
  assert_eq!(heard.len(), 2, "{heard:?}");
  assert!(heard[0] < Duration::from_millis(900), "{heard:?}");
  Ok(())
}
