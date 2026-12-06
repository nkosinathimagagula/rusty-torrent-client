mod bencode;
mod torrent;
mod tracker;
mod peer;

use anyhow::Result;
use torrent::Torrent;
use tracker::{TrackerClient, generate_peer_id};

#[tokio::main]
async fn main() -> Result<()> {
  let path = std::env::args()
    .nth(1)
    .expect("Usage: cargo run -- <path/to/file.torrent>");

  let torrent = Torrent::from_file(&path)?;

  println!("Loaded '{}' ({} bytes)", torrent.name, torrent.length);
  println!("Info Hash: {}", torrent.info_hash_hex());
  println!("Querying tracker: {}", torrent.announce);

  let peer_id = generate_peer_id();
  let traker = TrackerClient::new(peer_id, 6881);
  let response = traker.announce(&torrent).await?; 

  println!(
    "Tracker responded! Interval: {}s | Peers found: {}",
    response.interval,
    response.peers.len()
  );

  for peer in response.peers.iter().take(10) {
    println!("  - {}", peer);
  }

  Ok(())
}
