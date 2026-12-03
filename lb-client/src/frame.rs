use std::{borrow::Cow, io::Read};

use flate2::read::GzDecoder;

use crate::{LbError, Result};

const MAX_BODY: usize = 0xFF_FFFF;
const GZIP: u8 = 0x20;
const VERIFY: u8 = 0x10;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Request { id: u32 },
    Response { id: u32, status: u8 },
    Push,
}

pub(crate) struct Frame<'a> {
    pub kind: Kind,
    pub command: u8,
    pub body: Cow<'a, [u8]>,
}

impl<'a> Frame<'a> {
    pub fn decode(bytes: &'a [u8]) -> Result<Self> {
        let [flags, command, rest @ ..] = bytes else {
            return Err(LbError::Frame("missing header"));
        };
        if flags & VERIFY != 0 {
            return Err(LbError::Frame("application signature not negotiated"));
        }
        // In v2 the request id is absent on pushes. Responses carry a status byte.
        let (kind, rest) = match (flags & 0x0f, rest) {
            (1, [a, b, c, d, _, _, rest @ ..]) => (
                Kind::Request {
                    id: u32::from_be_bytes([*a, *b, *c, *d]),
                },
                rest,
            ),
            (2, [a, b, c, d, status, rest @ ..]) => (
                Kind::Response {
                    id: u32::from_be_bytes([*a, *b, *c, *d]),
                    status: *status,
                },
                rest,
            ),
            (3, rest) => (Kind::Push, rest),
            _ => return Err(LbError::Frame("unknown or truncated packet type")),
        };
        let [m1, m2, b1, b2, b3, data @ ..] = rest else {
            return Err(LbError::Frame("missing lengths"));
        };
        let metadata_len = usize::from(u16::from_be_bytes([*m1, *m2]));
        let body_len = u32::from_be_bytes([0, *b1, *b2, *b3]) as usize;
        if data.len() != metadata_len + body_len {
            return Err(LbError::Frame("length does not match payload"));
        }
        let payload = &data[metadata_len..];
        let body = if flags & GZIP != 0 {
            let mut expanded = Vec::new();
            GzDecoder::new(payload)
                .take((MAX_BODY + 1) as u64)
                .read_to_end(&mut expanded)?;
            if expanded.len() > MAX_BODY {
                return Err(LbError::Frame("expanded body too large"));
            }
            Cow::Owned(expanded)
        } else {
            Cow::Borrowed(payload)
        };
        Ok(Self {
            kind,
            command: *command,
            body,
        })
    }

    pub fn request(command: u8, id: u32, timeout: u16, body: &[u8]) -> Result<Vec<u8>> {
        let mut packet = Vec::with_capacity(13 + body.len());
        packet.extend_from_slice(&[1, command]);
        packet.extend_from_slice(&id.to_be_bytes());
        packet.extend_from_slice(&timeout.to_be_bytes());
        Self::append_payload(&mut packet, body)?;
        Ok(packet)
    }

    pub fn response(command: u8, id: u32, body: &[u8]) -> Result<Vec<u8>> {
        let mut packet = Vec::with_capacity(12 + body.len());
        packet.extend_from_slice(&[2, command]);
        packet.extend_from_slice(&id.to_be_bytes());
        packet.push(0);
        Self::append_payload(&mut packet, body)?;
        Ok(packet)
    }

    fn append_payload(packet: &mut Vec<u8>, body: &[u8]) -> Result<()> {
        if body.len() > MAX_BODY {
            return Err(LbError::Frame("body too large"));
        }
        packet.extend_from_slice(&[0, 0]); // metadata length
        packet.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
        packet.extend_from_slice(body);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use prost::Message;

    use super::*;

    #[test]
    fn request_matches_v2_layout() {
        let packet = Frame::request(2, 0x0102_0304, 8000, b"abc").unwrap();
        assert_eq!(
            packet,
            [1, 2, 1, 2, 3, 4, 0x1f, 0x40, 0, 0, 0, 0, 3, 97, 98, 99]
        );
    }

    #[test]
    fn response_status_and_push_metadata_are_independent() {
        let response = Frame::decode(&[2, 2, 0, 0, 0, 7, 5, 0, 1, 0, 0, 1, 99, 42]).unwrap();
        assert_eq!(response.kind, Kind::Response { id: 7, status: 5 });
        assert_eq!(&*response.body, &[42]);

        let push = [3, 101, 0, 2, 0, 0, 1, 98, 99, 42];
        assert_eq!(&*Frame::decode(&push).unwrap().body, &[42]);
        for len in 0..push.len() {
            assert!(Frame::decode(&push[..len]).is_err());
        }
    }

    #[test]
    fn decode_real_auth_response_from_production() {
        // 2026-11-25 真实 WSS AUTH 响应（status=0, 含 x-trace-id meta）
        let bytes = hexlit("02020000000100002c00004e0a782d74726163652d69642064306430303034656230333930663037383338666464343535373266656538650a4139654561322f4f714e54517967784576642b5a4a64673d3d5f323038323035323838343833313535353538342e63484a765a43317a61433168593273744d513d3d10a08e8bb6a33422002a00");
        let frame = Frame::decode(&bytes).expect("frame decode");
        assert_eq!(frame.command, 2);
        let auth = crate::proto::control::DesktopAuthResponse::decode(frame.body.as_ref())
            .expect("AuthResponse decode");
        assert!(!auth.session_id.is_empty());
        assert!(auth.expires > 0);
    }

    fn hexlit(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }
}
