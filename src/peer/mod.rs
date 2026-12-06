use std::{net::SocketAddr, time::Duration};

use thiserror::Error;
use tokio::{net::TcpStream, time::timeout};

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
}