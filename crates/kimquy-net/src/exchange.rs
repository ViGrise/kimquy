//! Request and response framing on fetch and audit streams.

use iroh::endpoint::{Connection, SendStream};

use crate::protocol::{ERROR, FOUND, MAX_ERROR, NOT_FOUND};
use crate::{NetError, stream_error};

/// Sends one request on a new stream and reads the status and payload.
pub(crate) async fn exchange(
  connection: &Connection,
  request: &[u8],
  max_response: usize,
) -> Result<Option<Vec<u8>>, NetError> {
  let (mut send, mut recv) = connection.open_bi().await.map_err(stream_error)?;
  send.write_all(request).await.map_err(stream_error)?;
  send.finish().map_err(stream_error)?;
  let response = recv
    .read_to_end(1 + max_response)
    .await
    .map_err(stream_error)?;
  match response.split_first() {
    Some((&FOUND, bytes)) => Ok(Some(bytes.to_vec())),
    Some((&NOT_FOUND, [])) => Ok(None),
    Some((&ERROR, message)) => Err(NetError::Remote(
      String::from_utf8_lossy(&message[..message.len().min(MAX_ERROR)]).into_owned(),
    )),
    _ => Err(NetError::Protocol("unknown response".into())),
  }
}

/// Writes a status byte and payload and waits until the peer has them.
pub(crate) async fn respond(
  mut send: SendStream,
  status: u8,
  payload: &[u8],
) -> Result<(), NetError> {
  send.write_all(&[status]).await.map_err(stream_error)?;
  send.write_all(payload).await.map_err(stream_error)?;
  send.finish().map_err(stream_error)?;
  // Waits until the peer has the whole response before the stream is dropped.
  let _ = send.stopped().await;
  Ok(())
}
