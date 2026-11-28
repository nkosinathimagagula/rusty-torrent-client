mod bencode;
mod torrent;
mod tracker;

use anyhow::Result;
use torrent::Torrent;

fn main() -> Result<()> {
  if let Some(path) = std::env::args().nth(1) {
    let torrent = Torrent::from_file(&path)?;

    println!("Parsed torrent: ");
    println!("Name: {}", torrent.name);
    println!("Tracker: {}", torrent.announce);
    println!("Size: {} bytes", torrent.length);
    println!("Piece length: {} bytes", torrent.piece_length);
    println!("Total pieces: {}", torrent.piece_hashes.len());
    println!("Info hash: {}", torrent.info_hash_hex());
  }

  Ok(())
}
