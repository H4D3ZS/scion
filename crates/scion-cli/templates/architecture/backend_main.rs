//! `cargo run -p backend`: the server on this computer, for development. It listens to this computer
//! only, answers one request at a time, and has no TLS and no accounts.

#![forbid(unsafe_code)]

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use api_contract::GOAL_PATH;
use domain::Goal;

const ADDRESS: &str = "127.0.0.1:8787";
/// More than a request to this server needs.
const LONGEST_REQUEST: u64 = 16 * 1024;

fn main() -> io::Result<()> {
    let listener = TcpListener::bind(ADDRESS)?;
    println!("http://{ADDRESS}{GOAL_PATH}");
    for stream in listener.incoming() {
        if let Err(why) = stream.and_then(serve) {
            eprintln!("{why}");
        }
    }
    Ok(())
}

fn serve(mut stream: TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut lines = BufReader::new((&stream).take(LONGEST_REQUEST)).lines();
    let request = lines.next().transpose()?.unwrap_or_default();
    // The headers say nothing this server needs, but have to be read.
    for header in lines {
        if header?.is_empty() {
            break;
        }
    }
    let mut words = request.split(' ');
    let reply = backend::answer(
        Goal::DAILY,
        words.next().unwrap_or_default(),
        words.next().unwrap_or_default(),
    );
    write!(
        stream,
        "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        reply.status,
        reply.body.len(),
        reply.body
    )
}
