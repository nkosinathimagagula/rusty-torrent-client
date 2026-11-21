use crate::bencode::{value::Parser, BencodeValue, BencodeError};
use crate::torrent::Torrent;
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum TrackerError {
  #[error("HTTP request failed: {0}")]
  Http(#[from] reqwest::Error),
  #[error("Failed to decode tracker Bencode response: {0}")]
  Bencode(#[from] BencodeError),
  #[error("Tracker returned failure reason: {0}")]
  TrackerFailure(String),
  #[error("Invalid tracker response format: {0}")]
  InvalidResponse(&'static str),
}

#[derive(Debug, Clone)]
pub struct TrackerResponse {
  /// Seconds to wait before sending the next regular announce request
  pub interval: u64,
  /// List of active peer socket addresses (IP + port)
  pub peers: Vec<SocketAddr>,
}

pub struct TrackerClient {
  http: reqwest::Client,
  peer_id: [u8; 20],
  port: u16,
}

pub fn generate_peer_id() -> [u8; 20] {
  let mut id = [0u8; 20];

  // Azureus-style prefix: -RT0001-
  id[..8].copy_from_slice(b"-RT0001-");

  // Fill remaining 12 bytes using process ID and current nanosecond timestamp
  let nanos = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .unwrap_or_default()
    .as_nanos();
  let pid = std::process::id();

  id[8..16].copy_from_slice(&nanos.to_le_bytes()[..8]);
  id[16..20].copy_from_slice(&pid.to_le_bytes());
  id
}
