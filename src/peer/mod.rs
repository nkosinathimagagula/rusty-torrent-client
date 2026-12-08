use std::net::SocketAddr;
use std::time::Duration;

use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

const PROTOCOL_STRING: &[u8; 19] = b"BitTorrent protocol";
const HANDSHAKE_LEN: usize = 68;
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Error, Debug)]
pub enum PeerError {
  #[error("Connection or handshake timed out")]
  Timeout,
  #[error("Socket I/O error: {0}")]
  IO(#[from] std::io::Error),
  #[error("Invalid protocol header in handshake")]
  InvalidProtocol,
  #[error("Info hash mismatch: peer is serving a different torrent")]
  InfoHashMismatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handshake {
  pub reserved: [u8; 8],
  pub info_hash: [u8; 20],
  pub peer_id: [u8; 20],
}

impl Handshake {
  pub fn new(info_hash: [u8; 20], peer_id: [u8;20]) -> Self {
    Self {
      reserved: [0u8; 8],
      info_hash,
      peer_id,
    }
  }

  /// Serializes the handshake into a stack-allocated 68-byte array
  pub fn to_bytes(&self) -> [u8; HANDSHAKE_LEN] {
    let mut buf = [0u8; HANDSHAKE_LEN];

    buf[0] = 19;
    buf[1..20].copy_from_slice(PROTOCOL_STRING);
    buf[20..28].copy_from_slice(&self.reserved);
    buf[28..48].copy_from_slice(&self.info_hash);
    buf[48..68].copy_from_slice(&self.peer_id);

    buf
  }

  /// Parses and validates a 68-byte handshake buffer
  pub fn from_bytes(buf: &[u8; HANDSHAKE_LEN]) -> Result<Self, PeerError> {
    if buf[0] != 19 || &buf[1..20] != PROTOCOL_STRING {
      return Err(PeerError::InvalidProtocol);
    }

    let mut reserved = [0u8; 8];
    reserved.copy_from_slice(&buf[20..28]);

    let mut info_hash = [0u8; 20];
    info_hash.copy_from_slice(&buf[28..48]);

    let mut peer_id = [0u8; 20];
    peer_id.copy_from_slice(&buf[48..68]);

    Ok(
      Self { 
        reserved,
        info_hash,
        peer_id,
      }
    )
  }

  /// Helper to inspect the remote peer's client ID (e.g., "-qB4650-...")
  pub fn peer_id_display(&self) -> String {
    String::from_utf8_lossy(&self.peer_id).into_owned()
  }
}

/// Opens a TCP connection to `addr`, performs the 68-byte BitTorrent handshake,
/// validates the returned `info_hash`, and returns the live `TcpStream` + remote `Handshake`.
pub async fn connect_and_handshake(
  addr: SocketAddr,
  info_hash: [u8; 20],
  our_peer_id: [u8; 20],
) -> Result<(TcpStream, Handshake), PeerError> {
  // Establish TCP connection with timeout
  let mut stream = timeout(CONNECTION_TIMEOUT, TcpStream::connect(addr))
    .await
    .map_err(|_| PeerError::Timeout)??;

  // Send our 68-byte handshake
  let outgoing = Handshake::new(info_hash, our_peer_id).to_bytes();
  timeout(CONNECTION_TIMEOUT, stream.write_all(&outgoing))
    .await
    .map_err(|_| PeerError::Timeout)??;

  // Read peer's 68-byte handshake
  let mut incoming_buf = [0u8; HANDSHAKE_LEN];
  timeout(CONNECTION_TIMEOUT, stream.read_exact(&mut incoming_buf))
    .await
    .map_err(|_| PeerError::Timeout)??;

  // Parse and verify info_hash
  let remote_handshake = Handshake::from_bytes(&incoming_buf)?;

  if remote_handshake.info_hash != info_hash {
    return Err(PeerError::InfoHashMismatch);
  }

  Ok((stream, remote_handshake))
}


#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn test_handshake_roundtrip() {
    let info_hash = [0x11; 20];
    let peer_id = *b"-RT0001-123456789012";
    let hs = Handshake::new(info_hash, peer_id);

    let raw = hs.to_bytes();

    assert_eq!(raw.len(), 68);
    assert_eq!(raw[0], 19);
    assert_eq!(&raw[1..20], b"BitTorrent protocol");

    let parsed = Handshake::from_bytes(&raw).expect("Should parse valid handshake");

    assert_eq!(parsed, hs)
  }

  #[test]
  fn test_handshake_invalid_protocol() {
    let mut raw = [0u8; 68];
    raw[0] = 19;
    raw[1..20].copy_from_slice(b"NotBitTorrentProto!");

    assert!(
      matches!(
        Handshake::from_bytes(&raw),
        Err(PeerError::InvalidProtocol)
      )
    );
  }
}