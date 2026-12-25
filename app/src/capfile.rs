//! Reads UDP packets from pcap and pcapng files, and writes the recorder's own raw pcap.
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4};

pub struct Datagram {
    pub time: f64,
    pub from: SocketAddrV4,
    pub to: SocketAddrV4,
    pub data: Vec<u8>,
}

const RAW_IP: u32 = 101;
const MAX_BLOCK: usize = 16 << 20;

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

/// Fills `buf`, or returns false at the end of the file (a cut-off last packet counts as the end).
fn fill(r: &mut impl Read, buf: &mut [u8]) -> io::Result<bool> {
    match r.read_exact(buf) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(e),
    }
}

/// Calls `each` for every IPv4 UDP packet in a pcap or pcapng file.
pub fn read(mut r: impl Read, mut each: impl FnMut(Datagram)) -> io::Result<()> {
    let mut magic = [0u8; 4];
    r.read_exact(&mut magic)?;
    match u32::from_le_bytes(magic) {
        0xa1b2c3d4 => pcap(r, true, 1e-6, &mut each),
        0xa1b23c4d => pcap(r, true, 1e-9, &mut each),
        0xd4c3b2a1 => pcap(r, false, 1e-6, &mut each),
        0x4d3cb2a1 => pcap(r, false, 1e-9, &mut each),
        0x0a0d0d0a => pcapng(r, &mut each),
        _ => Err(bad("This isn't a pcap or pcapng recording.")),
    }
}

fn u32_at(b: &[u8], at: usize, little: bool) -> u32 {
    let raw = b.get(at..at + 4).and_then(|s| s.try_into().ok()).unwrap_or([0; 4]);
    if little { u32::from_le_bytes(raw) } else { u32::from_be_bytes(raw) }
}

fn pcap(mut r: impl Read, little: bool, tick: f64, each: &mut impl FnMut(Datagram)) -> io::Result<()> {
    let mut head = [0u8; 20];
    r.read_exact(&mut head)?;
    let link = u32_at(&head, 16, little) & 0xffff;
    let mut record = [0u8; 16];
    while fill(&mut r, &mut record)? {
        let size = u32_at(&record, 8, little) as usize;
        if size > MAX_BLOCK {
            return Err(bad("The recording is damaged."));
        }
        let mut data = vec![0; size];
        if !fill(&mut r, &mut data)? {
            break;
        }
        let time = u32_at(&record, 0, little) as f64 + u32_at(&record, 4, little) as f64 * tick;
        if let Some(d) = udp(link, &data, time) {
            each(d);
        }
    }
    Ok(())
}

fn pcapng(mut r: impl Read, each: &mut impl FnMut(Datagram)) -> io::Result<()> {
    let (mut little, mut links, mut first) = (true, Vec::<(u32, f64)>::new(), true);
    loop {
        let mut head = [0u8; 8];
        // The caller has already read the first block's type.
        if first {
            head[..4].copy_from_slice(&[0x0a, 0x0d, 0x0d, 0x0a]);
            r.read_exact(&mut head[4..])?;
        } else if !fill(&mut r, &mut head)? {
            return Ok(());
        }
        first = false;
        let section = head[..4] == [0x0a, 0x0d, 0x0d, 0x0a];
        let mut order = [0u8; 4];
        if section {
            r.read_exact(&mut order)?;
            little = order == [0x4d, 0x3c, 0x2b, 0x1a];
            links.clear();
        }
        let read = if section { 12 } else { 8 };
        let size = u32_at(&head, 4, little) as usize;
        if !(read + 4..=MAX_BLOCK).contains(&size) {
            return Err(bad("The recording is damaged."));
        }
        let mut body = vec![0; size - read];
        if !fill(&mut r, &mut body)? {
            return Ok(());
        }
        match u32_at(&head, 0, little) {
            1 => links.push((u32_at(&body, 0, little) & 0xffff, resolution(&body, little))),
            6 => {
                let Some(&(link, tick)) = links.get(u32_at(&body, 0, little) as usize) else { continue };
                let stamp = (u32_at(&body, 4, little) as u64) << 32 | u32_at(&body, 8, little) as u64;
                let size = u32_at(&body, 12, little) as usize;
                if let Some(d) = body.get(20..20 + size).and_then(|p| udp(link, p, stamp as f64 * tick)) {
                    each(d);
                }
            }
            _ => {}
        }
    }
}

/// Seconds per timestamp step, from an interface's options (microseconds unless it says otherwise).
fn resolution(body: &[u8], little: bool) -> f64 {
    let mut at = 8;
    while let Some(head) = body.get(at..at + 4) {
        let word = |i: usize| if little { u16::from_le_bytes([head[i], head[i + 1]]) } else { u16::from_be_bytes([head[i], head[i + 1]]) };
        let (code, size) = (word(0), word(2) as usize);
        match (code, body.get(at + 4)) {
            (0, _) => break,
            (9, Some(&v)) if v & 0x80 != 0 => return 0.5f64.powi((v & 0x7f) as i32),
            (9, Some(&v)) => return 0.1f64.powi(v as i32),
            _ => at += 4 + size.next_multiple_of(4),
        }
    }
    1e-6
}

fn udp(link: u32, frame: &[u8], time: f64) -> Option<Datagram> {
    let ip = match link {
        1 => {
            let mut at = 12;
            while frame.get(at..at + 2)? == [0x81, 0x00] {
                at += 4; // VLAN tag
            }
            (frame.get(at..at + 2)? == [0x08, 0x00]).then(|| &frame[at + 2..])?
        }
        RAW_IP | 12 | 228 => frame,
        113 => (frame.get(14..16)? == [0x08, 0x00]).then(|| &frame[16..])?,
        276 => (frame.get(..2)? == [0x08, 0x00]).then(|| frame.get(20..))??,
        _ => return None,
    };
    udp_in_ip(ip, time)
}

/// The UDP packet inside an IPv4 packet. IP fragments are skipped: the game never sends them.
pub fn udp_in_ip(ip: &[u8], time: f64) -> Option<Datagram> {
    let fragment = u16::from_be_bytes(ip.get(6..8)?.try_into().ok()?) & 0x3fff;
    if ip[0] >> 4 != 4 || *ip.get(9)? != 17 || fragment != 0 {
        return None;
    }
    let at = (ip[0] & 15) as usize * 4;
    let word = |i: usize| Some(u16::from_be_bytes(ip.get(i..i + 2)?.try_into().ok()?));
    let address = |i: usize| Some(Ipv4Addr::from(<[u8; 4]>::try_from(ip.get(i..i + 4)?).ok()?));
    let end = at + word(at + 4)? as usize;
    Some(Datagram {
        time,
        from: SocketAddrV4::new(address(12)?, word(at)?),
        to: SocketAddrV4::new(address(16)?, word(at + 2)?),
        data: ip.get(at + 8..end)?.to_vec(),
    })
}

/// The bare IP packet for a datagram (checksums left empty).
#[cfg(any(windows, test))]
pub fn ip_of(d: &Datagram) -> Vec<u8> {
    let mut p = vec![0x45, 0];
    p.extend((28 + d.data.len() as u16).to_be_bytes());
    p.extend([0, 0, 0, 0, 64, 17, 0, 0]);
    p.extend(d.from.ip().octets());
    p.extend(d.to.ip().octets());
    p.extend(d.from.port().to_be_bytes());
    p.extend(d.to.port().to_be_bytes());
    p.extend((8 + d.data.len() as u16).to_be_bytes());
    p.extend([0, 0]);
    p.extend(&d.data);
    p
}

/// Starts a pcap file of bare IP packets.
pub fn write_header(w: &mut impl Write) -> io::Result<()> {
    for v in [0xa1b2c3d4u32, 0x0004_0002, 0, 0, 65535, RAW_IP] {
        w.write_all(&v.to_le_bytes())?;
    }
    Ok(())
}

pub fn write_packet(w: &mut impl Write, time: std::time::Duration, ip: &[u8]) -> io::Result<()> {
    for v in [time.as_secs() as u32, time.subsec_micros(), ip.len() as u32, ip.len() as u32] {
        w.write_all(&v.to_le_bytes())?;
    }
    w.write_all(ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(data: &[u8]) -> Datagram {
        Datagram { time: 0.0, from: "10.0.0.1:5".parse().unwrap(), to: "1.2.3.4:6".parse().unwrap(), data: data.to_vec() }
    }

    #[test]
    fn round_trip_and_cut_off_end() {
        let mut file = Vec::new();
        write_header(&mut file).unwrap();
        for text in [&b"one"[..], b"two"] {
            write_packet(&mut file, std::time::Duration::from_millis(1500), &ip_of(&packet(text))).unwrap();
        }
        let load = |b: &[u8]| {
            let mut out = Vec::new();
            read(b, |d| out.push((d.time, d.to.port(), d.data))).unwrap();
            out
        };
        assert_eq!(load(&file), [(1.5, 6, b"one".to_vec()), (1.5, 6, b"two".to_vec())]);
        assert_eq!(load(&file[..file.len() - 1]).len(), 1);
        assert!(read(&b"not a capture"[..], |_| ()).is_err());
    }
}
