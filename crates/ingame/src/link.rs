//! The menu's connection to the server on this computer: one JSON object per line, both ways.
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
pub struct Shared {
    /// The last answer: where the player is, which switches are on, what can be done here.
    pub state: Option<Value>,
    pub connected: bool,
}

pub struct Link {
    send: Sender<String>,
    pub shared: Arc<Mutex<Shared>>,
}

impl Link {
    pub fn new(address: String) -> Self {
        let (send, waiting) = channel::<String>();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let to = shared.clone();
        std::thread::spawn(move || {
            let mut stream: Option<TcpStream> = None;
            while let Ok(line) = waiting.recv() {
                for _ in 0..2 {
                    if stream.is_none() {
                        stream = connect(&address, &to);
                    }
                    let Some(s) = &mut stream else { break };
                    if s.write_all(line.as_bytes()).is_ok() {
                        break;
                    }
                    stream = None;          // the server was restarted: try once more on a new connection
                }
                if let Ok(mut shared) = to.lock() {
                    shared.connected = stream.is_some();
                }
            }
        });
        Self { send, shared }
    }

    pub fn send(&self, command: Value) {
        let _ = self.send.send(format!("{command}\n"));
    }
}

fn connect(address: &str, to: &Arc<Mutex<Shared>>) -> Option<TcpStream> {
    let stream = TcpStream::connect_timeout(&address.parse().ok()?, Duration::from_secs(1)).ok()?;
    let (from, to) = (stream.try_clone().ok()?, to.clone());
    std::thread::spawn(move || {
        for line in BufReader::new(from).lines().map_while(Result::ok) {
            if let (Ok(state), Ok(mut shared)) = (serde_json::from_str(&line), to.lock()) {
                shared.state = Some(state);
            }
        }
    });
    Some(stream)
}
