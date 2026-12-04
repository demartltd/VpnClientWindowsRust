//! Binary framed RPC — LE layout parity Throne (method+json body).

use std::io::{self, Read, Write};

pub const MAX_BODY: u32 = 16 * 1024 * 1024;

#[derive(Debug)]
pub enum FrameError {
    Io(io::Error),
    TooLarge(u32),
    BadUtf8,
    Truncated,
}

impl From<io::Error> for FrameError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::TooLarge(n) => write!(f, "payload too large: {n}"),
            Self::BadUtf8 => write!(f, "bad utf8"),
            Self::Truncated => write!(f, "truncated"),
        }
    }
}

fn read_exact_n(r: &mut impl Read, n: usize) -> Result<Vec<u8>, FrameError> {
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

fn u32_le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn u16_le(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

/// Request: `[u32 id][u16 method_len][method][u32 body_len][body]`
pub fn write_req(w: &mut impl Write, id: u32, method: &str, body: &[u8]) -> Result<(), FrameError> {
    if body.len() as u32 > MAX_BODY {
        return Err(FrameError::TooLarge(body.len() as u32));
    }
    let method_b = method.as_bytes();
    if method_b.len() > u16::MAX as usize {
        return Err(FrameError::TooLarge(method_b.len() as u32));
    }
    w.write_all(&id.to_le_bytes())?;
    w.write_all(&(method_b.len() as u16).to_le_bytes())?;
    w.write_all(method_b)?;
    w.write_all(&(body.len() as u32).to_le_bytes())?;
    w.write_all(body)?;
    Ok(())
}

pub fn read_req(r: &mut impl Read) -> Result<(u32, String, Vec<u8>), FrameError> {
    let hdr = read_exact_n(r, 6)?;
    let id = u32_le(&hdr[0..4]);
    let mlen = u16_le(&hdr[4..6]) as usize;
    let method_b = read_exact_n(r, mlen)?;
    let method = String::from_utf8(method_b).map_err(|_| FrameError::BadUtf8)?;
    let blen_b = read_exact_n(r, 4)?;
    let blen = u32_le(&blen_b);
    if blen > MAX_BODY {
        return Err(FrameError::TooLarge(blen));
    }
    let body = read_exact_n(r, blen as usize)?;
    Ok((id, method, body))
}

/// Response: `[u32 id][u8 status 0=ok 1=err][u32 body_len][body]`
pub fn write_rsp(w: &mut impl Write, id: u32, ok: bool, body: &[u8]) -> Result<(), FrameError> {
    if body.len() as u32 > MAX_BODY {
        return Err(FrameError::TooLarge(body.len() as u32));
    }
    w.write_all(&id.to_le_bytes())?;
    w.write_all(&[if ok { 0u8 } else { 1u8 }])?;
    w.write_all(&(body.len() as u32).to_le_bytes())?;
    w.write_all(body)?;
    Ok(())
}

pub fn read_rsp(r: &mut impl Read) -> Result<(u32, bool, Vec<u8>), FrameError> {
    let hdr = read_exact_n(r, 5)?;
    let id = u32_le(&hdr[0..4]);
    let ok = hdr[4] == 0;
    let blen_b = read_exact_n(r, 4)?;
    let blen = u32_le(&blen_b);
    if blen > MAX_BODY {
        return Err(FrameError::TooLarge(blen));
    }
    let body = read_exact_n(r, blen as usize)?;
    Ok((id, ok, body))
}

/// Push (daemon→GUI): same as rsp with id=0, status=0, body = `{"event":…}`.
pub fn write_push(w: &mut impl Write, body: &[u8]) -> Result<(), FrameError> {
    write_rsp(w, 0, true, body)
}

pub fn read_push(r: &mut impl Read) -> Result<Vec<u8>, FrameError> {
    let (_id, _ok, body) = read_rsp(r)?;
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn roundtrip_req_rsp() {
        let mut buf = Vec::new();
        write_req(&mut buf, 7, "Start", b"{\"a\":1}").unwrap();
        let mut c = Cursor::new(buf);
        let (id, m, body) = read_req(&mut c).unwrap();
        assert_eq!((id, m.as_str(), body.as_slice()), (7, "Start", &b"{\"a\":1}"[..]));

        let mut buf = Vec::new();
        write_rsp(&mut buf, 7, true, b"{}").unwrap();
        let mut c = Cursor::new(buf);
        let (id, ok, body) = read_rsp(&mut c).unwrap();
        assert!(ok && id == 7 && body == b"{}");
    }

    #[test]
    fn rejects_huge() {
        let huge = vec![0u8; (MAX_BODY as usize) + 1];
        let err = write_req(&mut Vec::new(), 1, "X", &huge).unwrap_err();
        assert!(matches!(err, FrameError::TooLarge(_)));
    }
}
