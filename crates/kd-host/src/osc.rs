//! Minimal OSC 1.0 decoding (messages and bundles; int32, float32, string arguments), enough for a
//! controller or a DAW to play the live host over UDP. No dependencies, no allocation beyond the
//! returned messages.

#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    Int(i32),
    Float(f32),
    Str(String),
}

impl Arg {
    /// Numeric value of an int or float argument.
    pub fn num(&self) -> Option<f64> {
        match self {
            Arg::Int(i) => Some(*i as f64),
            Arg::Float(f) => Some(*f as f64),
            Arg::Str(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub addr: String,
    pub args: Vec<Arg>,
}

/// A null-terminated string padded to 4 bytes; returns it and the bytes consumed.
fn read_str(b: &[u8]) -> Option<(String, usize)> {
    let end = b.iter().position(|&c| c == 0)?;
    let s = std::str::from_utf8(&b[..end]).ok()?.to_string();
    let used = (end + 4) & !3;
    (used <= b.len()).then_some((s, used))
}

fn read_u32(b: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(..4)?.try_into().ok()?))
}

/// Decode one UDP packet into its messages (a bundle may hold several, nested). Malformed or
/// unsupported content yields `None` for that packet or is skipped.
pub fn decode(packet: &[u8]) -> Option<Vec<Message>> {
    let mut out = Vec::new();
    decode_into(packet, &mut out, 0)?;
    Some(out)
}

fn decode_into(b: &[u8], out: &mut Vec<Message>, depth: u32) -> Option<()> {
    if depth > 8 {
        return None;
    }
    if b.starts_with(b"#bundle\0") {
        let mut i = 16; // "#bundle\0" + 8-byte time tag (ignored: messages play on arrival)
        while i + 4 <= b.len() {
            let n = read_u32(&b[i..])? as usize;
            i += 4;
            let el = b.get(i..i + n)?;
            decode_into(el, out, depth + 1)?;
            i += n;
        }
        return Some(());
    }
    let (addr, mut i) = read_str(b)?;
    if !addr.starts_with('/') {
        return None;
    }
    let mut args = Vec::new();
    if i < b.len() {
        let (tags, used) = read_str(&b[i..])?;
        i += used;
        for t in tags.strip_prefix(',')?.chars() {
            match t {
                'i' => {
                    args.push(Arg::Int(read_u32(&b[i..])? as i32));
                    i += 4;
                }
                'f' => {
                    args.push(Arg::Float(f32::from_bits(read_u32(&b[i..])?)));
                    i += 4;
                }
                's' => {
                    let (s, used) = read_str(&b[i..])?;
                    args.push(Arg::Str(s));
                    i += used;
                }
                'T' | 'F' | 'N' | 'I' => {} // no payload
                _ => return None,
            }
        }
    }
    out.push(Message { addr, args });
    Some(())
}

/// Encode a message (used by tests and by `kd-play --send`).
pub fn encode(addr: &str, args: &[Arg]) -> Vec<u8> {
    fn put_str(v: &mut Vec<u8>, s: &str) {
        v.extend_from_slice(s.as_bytes());
        v.push(0);
        while !v.len().is_multiple_of(4) {
            v.push(0);
        }
    }
    let mut v = Vec::new();
    put_str(&mut v, addr);
    let tags: String = std::iter::once(',')
        .chain(args.iter().map(|a| match a {
            Arg::Int(_) => 'i',
            Arg::Float(_) => 'f',
            Arg::Str(_) => 's',
        }))
        .collect();
    put_str(&mut v, &tags);
    for a in args {
        match a {
            Arg::Int(i) => v.extend_from_slice(&i.to_be_bytes()),
            Arg::Float(f) => v.extend_from_slice(&f.to_bits().to_be_bytes()),
            Arg::Str(s) => put_str(&mut v, s),
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let args = [Arg::Int(7), Arg::Float(0.5), Arg::Str("abc".into())];
        let m = decode(&encode("/kd/note", &args)).unwrap();
        assert_eq!(
            m,
            vec![Message {
                addr: "/kd/note".into(),
                args: args.to_vec()
            }]
        );
    }

    #[test]
    fn bundle_and_garbage() {
        let a = encode("/kd/note", &[Arg::Int(0)]);
        let b = encode("/kd/master", &[Arg::Float(0.3)]);
        let mut p = b"#bundle\0".to_vec();
        p.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
        for m in [&a, &b] {
            p.extend_from_slice(&(m.len() as u32).to_be_bytes());
            p.extend_from_slice(m);
        }
        let ms = decode(&p).unwrap();
        assert_eq!(ms.len(), 2);
        assert_eq!(ms[1].addr, "/kd/master");
        assert!(decode(b"no slash\0\0\0\0").is_none());
        assert!(decode(&a[..a.len() - 2]).is_none(), "truncated int");
        assert!(decode(&[]).is_none());
    }
}
