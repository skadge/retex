//! A small HTTP server on 127.0.0.1 for the tests of downloads: each
//! request is answered by a function of its path and of the number of
//! earlier requests for that path. No test reaches another host.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// An answer.
pub enum Reply {
    /// 200, with this body.
    Body(Vec<u8>),
    /// A status without a body (404, 503).
    Status(u16),
    /// 307 to this path of the server.
    Redirect(String),
    /// No answer for this long, then the connection is closed.
    Silence(Duration),
}

/// A running server.
pub struct Server {
    /// `http://127.0.0.1:<port>`.
    pub base: String,
    log: Arc<Mutex<Vec<String>>>,
}

impl Server {
    /// Starts a server that answers with `reply(path, n)`, `n` being the
    /// number of earlier requests for `path`.
    pub fn start(reply: impl Fn(&str, usize) -> Reply + Send + Sync + 'static) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let log = Arc::new(Mutex::new(Vec::new()));
        let reply = Arc::new(reply);
        let counts = Arc::new(Mutex::new(HashMap::<String, usize>::new()));
        let (log2, base2) = (log.clone(), base.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let (reply, counts, log, base) =
                    (reply.clone(), counts.clone(), log2.clone(), base2.clone());
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() {
                        return;
                    }
                    let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    loop {
                        let mut h = String::new();
                        if reader.read_line(&mut h).map_or(true, |n| n == 0) || h == "\r\n" {
                            break;
                        }
                    }
                    let n = {
                        let mut c = counts.lock().unwrap();
                        let n = c.entry(path.clone()).or_insert(0);
                        *n += 1;
                        *n - 1
                    };
                    log.lock().unwrap().push(path.clone());
                    let (status, headers, body) = match reply(&path, n) {
                        Reply::Body(b) => (200, String::new(), b),
                        Reply::Status(s) => (s, String::new(), Vec::new()),
                        Reply::Redirect(p) => (307, format!("location: {base}{p}\r\n"), Vec::new()),
                        Reply::Silence(d) => {
                            std::thread::sleep(d);
                            return;
                        }
                    };
                    let head = format!(
                        "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\
                         {headers}\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&body);
                });
            }
        });
        Server { base, log }
    }

    /// The paths requested so far, in order.
    pub fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

/// The file `rel` of the test repository (`testdata/repo`).
pub fn repo_file(rel: &str) -> Option<Vec<u8>> {
    std::fs::read(format!(
        "{}/testdata/repo/{rel}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .ok()
}
