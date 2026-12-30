use opentrcc_core::BgraFrame;
use opentrcc_devices::{
    HandshakeMode, HidTransport, LcdError, LcdTransport, enumerate_hid_paths, handshake, open,
};
use opentrcc_protocol::{DeviceProfile, DisplayScheduler, assemble_frame};
use std::time::{Duration, Instant};

pub struct DisplaySession<T: LcdTransport> {
    transport: T,
    pub profile: DeviceProfile,
    packet: Vec<u8>,
    draft: Vec<u8>,
    schedule: DisplayScheduler,
}

pub fn connect() -> Result<DisplaySession<HidTransport>, LcdError> {
    let mut last = Some(LcdError::NotFound);
    for path in enumerate_hid_paths()? {
        let transport = match open(&path, 0, 16) {
            Ok(transport) => transport,
            Err(error) => {
                last = Some(error);
                continue;
            }
        };
        let info = transport.info();
        if info.usage_page != 0xff06
            || info.usage != 1
            || info.output_report_length != 513
            || info.input_report_length < 2
        {
            last = Some(LcdError::Protocol("HID 接口与 PM53 不匹配".into()));
            continue;
        }
        return DisplaySession::start(transport);
    }
    Err(last.unwrap_or(LcdError::NotFound))
}

impl<T: LcdTransport> DisplaySession<T> {
    pub fn start(mut transport: T) -> Result<Self, LcdError> {
        let reply = handshake(&mut transport, HandshakeMode::Auto, Duration::from_millis(1500))?;
        if (reply.product_id, reply.sub_version) != (53, 0) {
            return Err(LcdError::Protocol(format!(
                "此版本尚未验证 PM{} SUB{}",
                reply.product_id, reply.sub_version
            )));
        }
        let mut profile = reply.profile();
        profile.target_fps = 20;
        profile.settle_ms = 0;
        Ok(Self {
            transport,
            profile,
            packet: Vec::new(),
            draft: Vec::new(),
            schedule: DisplayScheduler::new(Instant::now()),
        })
    }
    pub fn next_keep_alive(&self, now: Instant) -> Duration {
        self.schedule.remaining(now)
    }
    pub fn present(&mut self, frame: Option<&BgraFrame>, now: Instant) -> Result<bool, LcdError> {
        let mut changed = false;
        if let Some(frame) = frame {
            assemble_frame(
                &self.profile,
                &frame.pixels,
                frame.width as usize,
                frame.height as usize,
                &mut self.draft,
            )
            .map_err(LcdError::Protocol)?;
            // Compare actual wire bytes, with early exit on the first changed block.
            changed = self.packet != self.draft;
            if changed {
                std::mem::swap(&mut self.packet, &mut self.draft);
            }
        }
        if !self.packet.is_empty() && self.schedule.should_send(now, changed) {
            self.transport.write(&self.packet)?;
            self.transport.flush()?;
            self.schedule.mark_sent(now);
            return Ok(true);
        }
        Ok(false)
    }
}

/// Behaves like a PM53 through the handshake and frame assembly, but never opens
/// a device or accumulates frame payloads during a long-running benchmark.
pub(super) struct Discard;
impl LcdTransport for Discard {
    fn write(&mut self, bytes: &[u8]) -> Result<(), LcdError> {
        if bytes.len() != 512 && bytes.len() != 154112 {
            return Err(LcdError::Protocol("无效的模拟数据包".into()));
        }
        std::hint::black_box(bytes);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), LcdError> {
        Ok(())
    }
    fn read(&mut self, out: &mut [u8], _: Duration) -> Result<usize, LcdError> {
        let mut bytes = opentrcc_devices::build_request();
        bytes[5] = 53;
        let n = out.len().min(bytes.len());
        out[..n].copy_from_slice(&bytes[..n]);
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opentrcc_devices::MockTransport;
    fn mock(pm: u8) -> MockTransport {
        let mut t = MockTransport::default();
        let mut reply = opentrcc_devices::build_request();
        reply[5] = pm;
        t.replies.push_back(reply.into());
        t
    }
    #[test]
    fn full_display_path_and_keepalive() {
        let mut session = DisplaySession::start(mock(53)).unwrap();
        let lib = crate::ThemeLibrary::new("fake".into(), "fake".into());
        let theme = &lib.entries[0];
        let frame = theme
            .renderer()
            .unwrap()
            .0
            .render(&theme.doc, &Default::default(), Duration::ZERO)
            .unwrap();
        let now = Instant::now();
        assert!(session.present(Some(&frame), now).unwrap());
        assert!(
            !session
                .present(Some(&frame), now + Duration::from_millis(50))
                .unwrap()
        );
        assert!(
            !session
                .present(Some(&frame), now + Duration::from_secs(1))
                .unwrap()
        );
        assert!(session.present(None, now + Duration::from_millis(1200)).unwrap());
        assert_eq!(session.transport.writes.len(), 512 + 154112 * 2);
        session.transport.fail_after_bytes = Some(512);
        assert!(
            session
                .present(None, now + Duration::from_secs(3))
                .unwrap_err()
                .is_transient()
        );
    }
    #[test]
    fn unknown_device_never_gets_frames() {
        assert!(DisplaySession::start(mock(99)).is_err());
    }
}
