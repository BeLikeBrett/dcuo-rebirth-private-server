//! Asks a server whether it is up, with the same first packet the game sends.
use crate::wire;
use std::io;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

/// Round-trip time to the first port that answers, then hangs up.
pub fn probe(host: &str, ports: std::ops::RangeInclusive<u16>, timeout: Duration) -> io::Result<Duration> {
    let ip = (host, *ports.start()).to_socket_addrs()?.next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such server"))?.ip();
    let socket = UdpSocket::bind(if ip.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" })?;
    let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let code = clock.subsec_nanos() ^ std::process::id().rotate_left(16);
    let start = Instant::now();
    let hello = wire::connect(code, "");
    let mut answer = [0u8; 1500];
    while start.elapsed() < timeout {
        for port in ports.clone() {
            // Windows reports a closed port on the next call; that only means "not this one".
            let _ = socket.send_to(&hello, SocketAddr::new(ip, port));
        }
        let resend = Instant::now() + Duration::from_millis(400).min(timeout);
        while let Some(left) = resend.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
            socket.set_read_timeout(Some(left))?;
            let Ok((n, from)) = socket.recv_from(&mut answer) else { continue };
            if from.ip() == ip && wire::confirmed(&answer[..n]) == Some(code) {
                let took = start.elapsed();
                let _ = socket.send_to(&wire::terminate(code), from);
                return Ok(took);
            }
        }
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, "no answer"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_live_server_and_gives_up_on_a_dead_one() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut b = [0u8; 600];
            let (_, from) = server.recv_from(&mut b).unwrap();
            let mut reply = vec![0, 2];
            reply.extend(&b[6..10]);
            reply.extend([0; 15]);
            server.send_to(&reply, from).unwrap();
        });
        assert!(probe("127.0.0.1", port..=port, Duration::from_secs(2)).is_ok());
        let closed = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert!(probe("127.0.0.1", closed..=closed, Duration::from_millis(300)).is_err());
    }
}
