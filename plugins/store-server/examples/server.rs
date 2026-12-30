//! `cargo run -p scion-store-server --example server`: the three routes on this computer, for development. It listens to
//! this computer only, answers one request at a time, forgets everything when it ends (a phone hands in again what it has), and has no TLS and no accounts:
//! the header `X-Account` says who is asking, which a real server reads from a session it checked.
//!
//! For purchases from Xcode, put its certificate into `XCODE_CERTIFICATE` (base64, the one of `x5c` in the header).

#![forbid(unsafe_code)]

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use scion_store_contract::catalog::Catalog;
use scion_store_server::Doubt;
use scion_store_server::apple::Verifier;
use scion_store_server::book::Book;
use scion_store_server::route::{ACCOUNT_PATH, Desk, Reply};

const ADDRESS: &str = "127.0.0.1:8787";
/// More than a notification with everything in it.
const LONGEST_REQUEST: u64 = 512 * 1024;

fn main() -> io::Result<()> {
    let catalog = Catalog::read(include_str!("../../../examples/store-paywall/scion.toml")).map_err(io::Error::other)?;
    let mut apple = Verifier::new("dev.scion.paywall", 0);
    if let Ok(text) = std::env::var("XCODE_CERTIFICATE") {
        apple = apple.trusting_xcode(&base64::engine::general_purpose::STANDARD.decode(text.trim()).map_err(io::Error::other)?);
    }
    // Put a request to `play::subscription` or `play::one_time` here, with the HTTP client that your server has.
    let google = Box::new(|_: &str, _: bool| Err(Doubt::Inconclusive("this example does not ask Google".to_owned())));
    let mut desk = Desk { catalog, apple, package: "dev.scion.paywall".to_owned(), google, book: Book::default() };

    let listener = TcpListener::bind(ADDRESS)?;
    println!("http://{ADDRESS}{ACCOUNT_PATH}");
    for stream in listener.incoming() {
        if let Err(why) = stream.and_then(|stream| serve(stream, &mut desk)) {
            eprintln!("{why}");
        }
    }
    Ok(())
}

fn serve(mut stream: TcpStream, desk: &mut Desk) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new((&stream).take(LONGEST_REQUEST));
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let request = line.clone();
    let (mut length, mut account) = (0, None);
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else { continue };
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.trim().parse().unwrap_or(0),
            "x-account" => account = Some(value.trim().to_owned()),
            _ => {}
        }
    }
    let mut body = String::new();
    reader.take(length).read_to_string(&mut body)?;

    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| u64::try_from(time.as_millis()).unwrap_or(0));
    let mut words = request.split(' ');
    let Reply { status, body } = desk.answer(account.as_deref(), words.next().unwrap_or_default(), words.next().unwrap_or_default(), &body, now);
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}
