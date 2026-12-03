use crate::bencode::{value::Parser, BencodeValue, BencodeError};
use crate::torrent::{self, Torrent};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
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

impl TrackerClient {
  pub fn new(peer_id: [u8; 20], port: u16) -> Self {
    let http = reqwest::Client::builder()
      .timeout(Duration::from_secs(10))
      .user_agent("rusty-torrent-client/0.1.0")
      .build()
      .expect("Failed to build HTTP client");

    Self {
      http,
      peer_id,
      port,
    }
  }

  fn build_announce_url(&self, base_url: &str, torrent: &Torrent) -> String {
    let encoded_info_hash = urlencoding::encode_binary(&torrent.info_hash);
    let encoded_peer_id = urlencoding::encode_binary(&self.peer_id);

    // Handle announce URLs that already contain query parameters (e.g., ".../announce?passkey=...")
    let separator = if torrent.announce.contains('?') { '&'} else { '?' };

    format!(
      "{}{}info_hash={}&peer_id={}&port={}&uploaded=0&downloaded=0&left={}&compact=1&event=started",
      base_url,
      separator,
      encoded_info_hash,
      encoded_peer_id,
      self.port,
      torrent.length
    )
  }

  fn parse_response(bytes: &[u8]) -> Result<TrackerResponse, TrackerError> {
    let mut parser = Parser::new(bytes);
    let root = parser.parse()?;

    let dict = match root {
      BencodeValue::Dictionary(d) => d,
      _ => return Err(TrackerError::InvalidResponse("Root must be a dictionary")),
    };

    // 1. Check if the tracker rejected our announce
    if let Some(BencodeValue::ByteString(reason)) = dict.get(&b"failure reason"[..]) {
      let msg = String::from_utf8_lossy(reason).into_owned();
      return Err(TrackerError::TrackerFailure(msg));
    }

    // 2. Extract re-announce interval
    let interval = match dict.get(&b"interval"[..]) {
      Some(BencodeValue::Integer(i)) if *i > 0 => *i as u64,
      _ => return Err(TrackerError::InvalidResponse("Missing or invalid 'interval'")),
    };

    // 3. Extract peers (supports both BEP 0023 compact binary and BEP 0003 dictionary list)
    let peers = match dict.get(&b"peers"[..]) {
      Some(BencodeValue::ByteString(compact_bytes)) => parse_compact_peers(compact_bytes)?,
      Some(BencodeValue::List(peer_list)) => parse_dict_peers(peer_list)?,
      _ => return Err(TrackerError::InvalidResponse("Missing or invalid 'peers' field")),
    };

    Ok(
      TrackerResponse {
        interval,
        peers
      }
    )
  }

  async fn try_announce(&self, url: &str) -> Result<TrackerResponse, TrackerError> {
    let response_bytes = self
      .http
      .get(url)
      .send()
      .await?
      .error_for_status()?
      .bytes()
      .await?;

    Self::parse_response(&response_bytes)
  }

  pub async fn announce(&self, torrent: &Torrent) -> Result<TrackerResponse, TrackerError> {
    if torrent.announce_list.is_empty() {
      return Err(TrackerError::InvalidResponse("No HTTP/HTTPS trackers found in torrent"));
    }

    let mut last_err = None;

    for tracker_url in &torrent.announce_list {
      let url = self.build_announce_url(tracker_url, torrent);
      println!("Trying tracker: {}", tracker_url);

      match self.try_announce(&url).await {
        Ok(resp) => return Ok(resp),
        Err(e) => {
          eprintln!("-> Tracker failed ({}): {}", tracker_url, e);
          last_err = Some(e)
        }
      }
    }

    Err(last_err.unwrap_or(TrackerError::InvalidResponse("All HTTP trackers failed")))
  }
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

/// Parses BEP 0023 compact peers: 6 bytes per peer (4-byte big-endian IPv4 + 2-byte big-endian port)
fn parse_compact_peers(bytes: &[u8]) -> Result<Vec<SocketAddr>, TrackerError> {
  let chunks = bytes.chunks_exact(6);
  if !chunks.remainder().is_empty() {
    return Err(TrackerError::InvalidResponse(
      "Compact 'peers' byte length is not a multiple of 6",
    ));
  }

  let peers = chunks
    .map(|chunk| {
      let ip = Ipv4Addr::new(chunk[0], chunk[1], chunk[2], chunk[3]);
      let port = u16::from_be_bytes([chunk[4], chunk[5]]);
      SocketAddr::new(IpAddr::V4(ip), port)
    })
    .collect();

  Ok(peers)
}

/// Fallback parser for non-compact dictionary-list peer responses
fn parse_dict_peers(list: &[BencodeValue<'_>]) -> Result<Vec<SocketAddr>, TrackerError> {
    let mut peers = Vec::with_capacity(list.len());

    for item in list {
        let dict: &BTreeMap<&[u8], BencodeValue<'_>> = match item {
            BencodeValue::Dictionary(d) => d,
            _ => return Err(TrackerError::InvalidResponse("Peer list entry is not a dictionary")),
        };

        let ip_bytes = match dict.get(&b"ip"[..]) {
            Some(BencodeValue::ByteString(b)) => b,
            _ => return Err(TrackerError::InvalidResponse("Peer dictionary missing 'ip'")),
        };

        let port = match dict.get(&b"port"[..]) {
            Some(BencodeValue::Integer(p)) => u16::try_from(*p)
                .map_err(|_| TrackerError::InvalidResponse("Invalid peer port number"))?,
            _ => return Err(TrackerError::InvalidResponse("Peer dictionary missing 'port'")),
        };

        let ip_str = std::str::from_utf8(ip_bytes)
            .map_err(|_| TrackerError::InvalidResponse("Peer IP is not valid UTF-8"))?;

        if let Ok(ip) = ip_str.parse::<IpAddr>() {
            peers.push(SocketAddr::new(ip, port));
        }
    }

    Ok(peers)
}


#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn test_parse_compact_peers_response() {
    // Two peers:
    // Peer 1: 192.168.1.10:6881  -> [192, 168, 1, 10, 0x1A, 0xE1]
    // Peer 2: 10.0.0.1:51413     -> [10, 0, 0, 1, 0xC8, 0xD5]
    let mut raw = Vec::new();
    raw.extend_from_slice(b"d8:intervali1800e5:peers12:");
    raw.extend_from_slice(&[192, 168, 1, 10, 0x1A, 0xE1]);
    raw.extend_from_slice(&[10, 0, 0, 1, 0xC8, 0xD5]);
    raw.extend_from_slice(b"e");

    let resp = TrackerClient::parse_response(&raw).expect("Should parse valid response");
    assert_eq!(resp.interval, 1800);
    assert_eq!(resp.peers.len(), 2);
    assert_eq!(resp.peers[0], "192.168.1.10:6881".parse().unwrap());
    assert_eq!(resp.peers[1], "10.0.0.1:51413".parse().unwrap());
  }

  #[test]
  fn test_tracker_failure_reason() {
    let raw = b"d14:failure reason17:Torrent not founde";
    let err = TrackerClient::parse_response(raw).unwrap_err();
    assert!(matches!(err, TrackerError::TrackerFailure(msg) if msg == "Torrent not found"));
  }

  #[test]
  fn test_invalid_compact_peers_length() {
    // 7 bytes is not divisible by 6
    let raw = b"d8:intervali900e5:peers7:1234567e";
    let err = TrackerClient::parse_response(raw).unwrap_err();
    assert!(matches!(err, TrackerError::InvalidResponse(_)));
  }
}