use std::collections::VecDeque;
use std::time::Duration;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum LcdError {
    #[error("未找到小屏设备")]
    NotFound,
    #[error("设备正被其他程序占用：{0}")]
    Busy(String),
    #[error("Windows 拒绝访问 HID 接口：{0}")]
    AccessDenied(String),
    #[error("设备操作超时：{0}")]
    Timeout(String),
    #[error("设备协议错误：{0}")]
    Protocol(String),
    #[error("设备短写，期望 {expected} 字节，实际 {actual} 字节")]
    ShortWrite { expected: usize, actual: usize },
    #[error("设备 I/O 错误：{0}")]
    Io(String),
    #[error("当前平台不支持此设备接口")]
    Unsupported,
}
impl LcdError {
    pub fn is_transient(&self) -> bool {
        matches!(self, Self::Timeout(_) | Self::Io(_) | Self::ShortWrite { .. })
    }
}

pub trait LcdTransport: Send {
    fn write(&mut self, data: &[u8]) -> Result<(), LcdError>;
    fn flush(&mut self) -> Result<(), LcdError>;
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> Result<usize, LcdError>;
}

/// Deterministic transport used by protocol and recovery tests.
#[derive(Debug, Default)]
pub struct MockTransport {
    pub writes: Vec<u8>,
    pub replies: VecDeque<Vec<u8>>,
    pub fail_after_bytes: Option<usize>,
}
impl LcdTransport for MockTransport {
    fn write(&mut self, data: &[u8]) -> Result<(), LcdError> {
        if let Some(limit) = self.fail_after_bytes
            && self.writes.len() + data.len() > limit
        {
            return Err(LcdError::Timeout("模拟写入超时".into()));
        }
        self.writes.extend_from_slice(data);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), LcdError> {
        Ok(())
    }
    fn read(&mut self, buffer: &mut [u8], _timeout: Duration) -> Result<usize, LcdError> {
        let Some(reply) = self.replies.pop_front() else {
            return Err(LcdError::Timeout("没有模拟回复".into()));
        };
        let count = buffer.len().min(reply.len());
        buffer[..count].copy_from_slice(&reply[..count]);
        Ok(count)
    }
}
