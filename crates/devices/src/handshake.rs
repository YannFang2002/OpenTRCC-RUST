use std::time::Duration;

use opentrcc_protocol::DeviceProfile;

use crate::transport::{LcdError, LcdTransport};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandshakeMode {
    Auto,
    Standard,
    Streamed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandshakeResult {
    pub product_id: i32,
    pub sub_version: i32,
    pub status: u8,
    pub serial_number: Option<String>,
    pub reply_length: usize,
}
impl HandshakeResult {
    pub fn profile(&self) -> DeviceProfile {
        DeviceProfile {
            serial_number: self.serial_number.clone(),
            ..opentrcc_protocol::DeviceCatalog::resolve_or_default(self.product_id, self.sub_version)
        }
    }
}

pub fn build_request() -> [u8; 512] {
    let mut packet = [0u8; 512];
    packet[..4].copy_from_slice(&[0xDA, 0xDB, 0xDC, 0xDD]);
    packet[12] = 0x01;
    packet
}

pub fn parse_reply(reply: &[u8]) -> Result<HandshakeResult, LcdError> {
    if reply.len() < 16 {
        return Err(LcdError::Protocol(format!(
            "握手回复太短（{} 字节）",
            reply.len()
        )));
    }
    if reply[..4] != [0xDA, 0xDB, 0xDC, 0xDD] {
        return Err(LcdError::Protocol("握手回复 magic 不匹配".into()));
    }
    if reply[12] != 0x01 {
        return Err(LcdError::Protocol(format!(
            "握手回复状态异常：0x{:02X}",
            reply[12]
        )));
    }
    let serial_number = (reply.len() >= 36).then(|| {
        reply[20..36]
            .iter()
            .take_while(|b| **b != 0)
            .map(|b| {
                if (0x20..=0x7e).contains(b) {
                    *b as char
                } else {
                    '?'
                }
            })
            .collect::<String>()
    });
    Ok(HandshakeResult {
        sub_version: reply[4] as i32,
        product_id: reply[5] as i32,
        status: reply[12],
        serial_number,
        reply_length: reply.len(),
    })
}

pub fn handshake(
    transport: &mut dyn LcdTransport,
    mode: HandshakeMode,
    timeout: Duration,
) -> Result<HandshakeResult, LcdError> {
    transport.write(&build_request())?;
    transport.flush()?;
    let mut reply = vec![0u8; 512];
    let mut total = 0usize;
    let started = std::time::Instant::now();
    let mut header_seen = false;
    while total < reply.len() {
        let mut remaining = timeout.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            break;
        }
        // Firmware answers are either one 512-byte packet or a short (for example
        // 37-byte) final reply. Once the header is valid, allow a short grace
        // window for queued HID input reports instead of consuming the whole
        // startup timeout when the reply really is short.
        if header_seen {
            remaining = remaining.min(Duration::from_millis(50));
        }
        let read = match transport.read(&mut reply[total..], remaining) {
            Ok(n) if n > 0 => n,
            Ok(_) | Err(LcdError::Timeout(_)) => break,
            Err(error) => return Err(error),
        };
        total += read;
        if total >= 20 && reply[..4] == [0xDA, 0xDB, 0xDC, 0xDD] && reply[12] == 0x01 {
            header_seen = true;
        }
    }
    if mode == HandshakeMode::Streamed && total < 8 {
        return Err(LcdError::Protocol(format!("流式握手回复太短（{total} 字节）")));
    }
    parse_reply(&reply[..total])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::MockTransport;

    fn reply() -> Vec<u8> {
        let mut reply = vec![0u8; 512];
        reply[..4].copy_from_slice(&[0xDA, 0xDB, 0xDC, 0xDD]);
        reply[4] = 0;
        reply[5] = 53;
        reply[12] = 1;
        reply[20..24].copy_from_slice(b"TEST");
        reply
    }

    #[test]
    fn parses_pm_and_sub_from_real_layout() {
        let parsed = parse_reply(&reply()).unwrap();
        assert_eq!(parsed.product_id, 53);
        assert_eq!(parsed.sub_version, 0);
        assert_eq!(parsed.serial_number.as_deref(), Some("TEST"));
    }

    #[test]
    fn rejects_bad_magic_and_status() {
        let mut bad = reply();
        bad[0] = 0;
        assert!(matches!(parse_reply(&bad), Err(LcdError::Protocol(_))));
        let mut bad_status = reply();
        bad_status[12] = 0;
        assert!(parse_reply(&bad_status).is_err());
    }

    #[test]
    fn handshake_accumulates_short_input_reports() {
        let r = reply();
        let mut mock = MockTransport::default();
        for chunk in r.chunks(37) {
            mock.replies.push_back(chunk.to_vec());
        }
        let parsed = handshake(&mut mock, HandshakeMode::Auto, Duration::from_secs(1)).unwrap();
        assert_eq!(mock.writes.len(), 512);
        assert_eq!(parsed.product_id, 53);
        assert_eq!(parsed.reply_length, 512);
    }
}
