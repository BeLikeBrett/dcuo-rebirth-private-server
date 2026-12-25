//! Who is connected, and their messages to and from the rules of the game (`Rules`). One thread runs all of it, so rules
//! never have to worry about two things happening at once.
use crate::link::Link;
use dcuo_net::cipher::Cipher;
use dcuo_net::wire::{be16, be32, CONNECT};
use std::collections::HashMap;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A connection: which of our ports it came in on, and where from.
pub type Who = (u16, SocketAddr);
/// Messages to send, in order.
pub type Out = Vec<(Who, Vec<u8>)>;

pub trait Rules {
    fn joined(&mut self, who: Who, now: Instant, out: &mut Out);
    fn said(&mut self, who: Who, message: &[u8], now: Instant, out: &mut Out);
    /// Called `TICK` after the last time.
    fn tick(&mut self, now: Instant, out: &mut Out);
    fn left(&mut self, who: Who);
}

/// The game counts time in thirtieths of a second.
pub const TICK: Duration = Duration::from_nanos(1_000_000_000 / 30);
/// A game that crashed never says goodbye. After this it makes room for a new one.
const SILENT: Duration = Duration::from_secs(10);
/// And after this it is gone in any case. Loading screens can be long.
const GONE: Duration = Duration::from_secs(120);
/// Anybody can say hello to an open port.
const MOST: usize = 256;

pub struct Host<R> {
    pub rules: R,
    cipher: Cipher,
    links: HashMap<Who, Link>,
    inbox: Vec<Vec<u8>>,
    out: Out,
    seed: u32,
}

/// The number in a hello, if it is one.
fn hello(packet: &[u8]) -> Option<u32> {
    (packet.len() >= 14 && be16(packet, 0)? == CONNECT).then(|| be32(packet, 6))?
}

impl<R: Rules> Host<R> {
    pub fn new(cipher: Cipher, rules: R) -> Self {
        Self { rules, cipher, links: HashMap::new(), inbox: Vec::new(), out: Out::new(), seed: std::process::id() }
    }

    pub fn packet(&mut self, who: Who, packet: &[u8], now: Instant) {
        if let Some(code) = hello(packet) {
            if self.links.get(&who).is_none_or(|l| l.code != code) {
                self.drop_where(|w, l| *w == who || w.0 == who.0 && now.duration_since(l.last_heard) > SILENT);
                if self.links.len() >= MOST {
                    return;
                }
                self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                self.links.insert(who, Link::new(code, self.seed, now));
                self.rules.joined(who, now, &mut self.out);
            }
            if let Some(link) = self.links.get_mut(&who) {
                link.confirm();
            }
        } else if let Some(link) = self.links.get_mut(&who) {
            link.packet(packet, now, &mut self.inbox);
            for message in self.inbox.drain(..) {
                if let Some(plain) = self.cipher.open(&message).filter(|p| p.len() >= 4) {
                    self.rules.said(who, &plain, now, &mut self.out);
                }
            }
        }
        self.deliver(now);
    }

    pub fn tick(&mut self, now: Instant) {
        self.rules.tick(now, &mut self.out);
        self.drop_where(|_, l| now.duration_since(l.last_heard) > GONE);
        self.deliver(now);
        for link in self.links.values_mut() {
            link.tick(now);
        }
    }

    fn deliver(&mut self, now: Instant) {
        for (who, message) in self.out.drain(..) {
            if let Some(link) = self.links.get_mut(&who).filter(|l| !l.closed) {
                link.send(&self.cipher.seal(&message), now);
            }
        }
    }

    fn drop_where(&mut self, gone: impl Fn(&Who, &Link) -> bool) {
        let rules = &mut self.rules;
        self.links.retain(|who, link| {
            let stay = !gone(who, link);
            if !stay {
                rules.left(*who);
            }
            stay
        });
    }

    /// Hands every packet that is ready to `send`, then forgets the connections that said goodbye.
    pub fn flush(&mut self, mut send: impl FnMut(Who, &[u8])) {
        for (who, link) in &mut self.links {
            link.out.drain(..).for_each(|p| send(*who, &p));
        }
        self.drop_where(|_, l| l.closed);
    }
}

/// Runs until `stop`. Answers leave as soon as they are ready, not on the next tick.
pub fn run<R: Rules>(mut host: Host<R>, sockets: Vec<(u16, UdpSocket)>, stop: &Arc<AtomicBool>) -> io::Result<Host<R>> {
    let (send, packets) = channel();
    let mut listeners = Vec::new();
    for (port, socket) in &sockets {
        let (port, socket, send, stop) = (*port, socket.try_clone()?, send.clone(), stop.clone());
        socket.set_read_timeout(Some(Duration::from_millis(200)))?;
        listeners.push(std::thread::spawn(move || {
            let mut buffer = [0; 2048];
            while !stop.load(Relaxed) {
                // Windows reports a player who left as an error on the next read. That's no reason to stop.
                if let Ok((size, from)) = socket.recv_from(&mut buffer) {
                    if send.send(((port, from), buffer[..size].to_vec())).is_err() {
                        return;
                    }
                }
            }
        }));
    }
    drop(send);
    let ports: HashMap<u16, UdpSocket> = sockets.into_iter().collect();
    let mut next = Instant::now() + TICK;
    while !stop.load(Relaxed) {
        match packets.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok((who, packet)) => host.packet(who, &packet, Instant::now()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let now = Instant::now();
        if now >= next {
            host.tick(now);
            // After a pause (a sleeping laptop) go on from now instead of catching up.
            next = (next + TICK).max(now);
        }
        host.flush(|who, p| {
            let _ = ports[&who.0].send_to(p, who.1);
        });
    }
    listeners.into_iter().for_each(|l| drop(l.join()));
    Ok(host)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcuo_net::wire;

    const KEY: [u8; 32] = [7; 32];

    /// Says everything back and greets. Remembers who came and went.
    #[derive(Default)]
    struct Echo(Vec<(Who, &'static str)>);
    impl Rules for Echo {
        fn joined(&mut self, who: Who, _: Instant, out: &mut Out) {
            self.0.push((who, "in"));
            out.push((who, b"welcome".to_vec()));
        }
        fn said(&mut self, who: Who, message: &[u8], _: Instant, out: &mut Out) {
            out.push((who, message.to_vec()));
        }
        fn tick(&mut self, _: Instant, _: &mut Out) {}
        fn left(&mut self, who: Who) {
            self.0.push((who, "out"));
        }
    }

    /// The game's side of a connection, over a real socket.
    struct Player {
        socket: UdpSocket,
        link: Link,
        cipher: Cipher,
    }

    impl Player {
        fn new(server: SocketAddr, code: u32) -> Self {
            let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
            socket.connect(server).unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            socket.send(&wire::connect(code, "x")).unwrap();
            let mut buffer = [0; 2048];
            let size = socket.recv(&mut buffer).unwrap();
            assert_eq!(wire::confirmed(&buffer[..size]).or(Some(code)), Some(code));
            Self { socket, link: Link::new(code, 0, Instant::now()), cipher: Cipher::new(&KEY) }
        }

        fn say(&mut self, message: &[u8]) {
            self.link.send(&self.cipher.seal(message), Instant::now());
            self.flush();
        }

        fn flush(&mut self) {
            for p in self.link.out.drain(..) {
                self.socket.send(&p).unwrap();
            }
        }

        fn hear(&mut self, count: usize) -> Vec<Vec<u8>> {
            let (mut inbox, mut buffer) = (Vec::new(), [0; 2048]);
            while inbox.len() < count {
                let size = self.socket.recv(&mut buffer).unwrap();
                self.link.packet(&buffer[..size], Instant::now(), &mut inbox);
                self.flush();
            }
            inbox.iter().map(|m| self.cipher.open(m).unwrap()).collect()
        }
    }

    #[test]
    fn two_players_at_once_each_get_their_own_answers() {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let (server, stop) = (socket.local_addr().unwrap(), Arc::new(AtomicBool::new(false)));
        let running = {
            let stop = stop.clone();
            std::thread::spawn(move || run(Host::new(Cipher::new(&KEY), Echo::default()), vec![(1, socket)], &stop).unwrap())
        };
        let (mut a, mut b) = (Player::new(server, 5), Player::new(server, 6));
        a.say(b"from a");
        b.say(&[9; 5000]);
        assert_eq!(a.hear(2), [b"welcome".to_vec(), b"from a".to_vec()]);
        assert_eq!(b.hear(2), [b"welcome".to_vec(), vec![9; 5000]]);

        // An answer must not wait for the next tick.
        let mut times: Vec<Duration> = (0..200u8).map(|i| {
            let start = Instant::now();
            a.say(&[i; 40]);
            assert_eq!(a.hear(1), [vec![i; 40]]);
            start.elapsed()
        }).collect();
        times.sort();
        assert!(times[100] < TICK / 4, "half of the answers took longer than {:?}", times[100]);

        a.socket.send(&wire::terminate(5)).unwrap();
        b.say(b"still here");
        b.hear(1);
        stop.store(true, Relaxed);
        let host = running.join().unwrap();
        let of = |p: &Player| host.rules.0.iter().filter(|(w, _)| w.1 == p.socket.local_addr().unwrap()).map(|e| e.1).collect::<Vec<_>>();
        assert_eq!((of(&a), of(&b)), (vec!["in", "out"], vec!["in"]));
        println!("answer: half within {:?}, slowest {:?}", times[100], times[199]);
    }

    #[test]
    fn a_crashed_game_makes_room_and_a_repeated_hello_does_not() {
        let at = |p: u16| -> Who { (1, ([127, 0, 0, 1], p).into()) };
        let mut host = Host::new(Cipher::new(&KEY), Echo::default());
        let start = Instant::now();
        host.packet(at(100), &wire::connect(1, "x"), start);
        host.packet(at(100), &wire::connect(1, "x"), start);
        assert_eq!(host.rules.0, [(at(100), "in")]);
        host.packet(at(101), &wire::connect(2, "x"), start + SILENT / 2);
        assert_eq!(host.links.len(), 2);
        host.packet(at(102), &wire::connect(3, "x"), start + SILENT + Duration::from_secs(1));
        assert_eq!(host.rules.0[2..], [(at(100), "out"), (at(102), "in")]);
        // The same place with a new number is a game that was started again.
        host.packet(at(102), &wire::connect(4, "x"), start + SILENT + Duration::from_secs(2));
        assert_eq!(host.rules.0[4..], [(at(102), "out"), (at(102), "in")]);
        host.packet(at(500), b"\0\x09\0\0nobody said hello", start);
        assert_eq!(host.links.len(), 2);
    }
}
