use std::time::Duration;

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDP_CAPS, HidD_FreePreparsedData, HidD_GetPreparsedData, HidP_GetCaps,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_IO_PENDING, ERROR_SHARING_VIOLATION, GENERIC_READ, GENERIC_WRITE,
    HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, ReadFile, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};

use crate::transport::{LcdError, LcdTransport};

const HID_GUID: windows_sys::core::GUID = windows_sys::core::GUID {
    data1: 0x4D1E55B2,
    data2: 0xF16F,
    data3: 0x11CF,
    data4: [0x88, 0xCB, 0x00, 0x11, 0x11, 0x00, 0x00, 0x30],
};
const WRITE_TIMEOUT_MS: u32 = 2000;

#[derive(Debug, Clone)]
pub struct HidTransportInfo {
    pub path: String,
    pub output_report_length: usize,
    pub input_report_length: usize,
    pub feature_report_length: usize,
    pub usage_page: u16,
    pub usage: u16,
    pub pipeline_depth: usize,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(units: &[u16]) -> String {
    let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

fn win_error(operation: &str, code: u32) -> LcdError {
    let os = std::io::Error::from_raw_os_error(code as i32);
    match code {
        ERROR_SHARING_VIOLATION => LcdError::Busy(format!("{operation}：{os}")),
        ERROR_ACCESS_DENIED => LcdError::AccessDenied(format!("{operation}：{os}")),
        _ => LcdError::Io(format!("{operation}（Win32 {code}）：{os}")),
    }
}

fn enumerate_paths(guid: &windows_sys::core::GUID) -> Result<Vec<String>, LcdError> {
    let set: HDEVINFO = unsafe {
        SetupDiGetClassDevsW(
            guid,
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    if set == -1 || set == 0 {
        let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
        return Err(win_error("枚举 HID 接口失败", code));
    }
    let mut paths = Vec::new();
    let mut index = 0u32;
    loop {
        let mut interface: SP_DEVICE_INTERFACE_DATA = unsafe { std::mem::zeroed() };
        interface.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
        let found =
            unsafe { SetupDiEnumDeviceInterfaces(set, std::ptr::null(), guid, index, &mut interface) };
        if found == 0 {
            break;
        }
        index += 1;
        let mut required = 0u32;
        unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                set,
                &interface,
                std::ptr::null_mut(),
                0,
                &mut required,
                std::ptr::null_mut(),
            );
        }
        if required == 0 {
            continue;
        }
        let mut buffer = vec![0u8; required as usize];
        let cb_size = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        buffer[..4].copy_from_slice(&cb_size.to_ne_bytes());
        let ok = unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                set,
                &interface,
                buffer.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>(),
                required,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            continue;
        }
        // cbSize includes tail padding on x64. DevicePath starts immediately after the DWORD.
        let start = std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
        let mut units = Vec::new();
        for bytes in buffer[start..].as_chunks::<2>().0 {
            units.push(u16::from_ne_bytes([bytes[0], bytes[1]]));
        }
        let path = from_wide(&units);
        if !path.is_empty() {
            paths.push(path);
        }
    }
    unsafe {
        SetupDiDestroyDeviceInfoList(set);
    }
    Ok(paths)
}

pub fn enumerate_hid_paths() -> Result<Vec<String>, LcdError> {
    enumerate_paths(&HID_GUID).map(|paths| {
        paths
            .into_iter()
            .filter(|path| {
                let lower = path.to_ascii_lowercase();
                lower.contains("vid_0416&pid_5302") && lower.contains("mi_00")
            })
            .collect()
    })
}

pub fn enumerate_usb_paths() -> Result<Vec<String>, LcdError> {
    enumerate_paths(&HID_GUID).map(|paths| {
        paths
            .into_iter()
            .filter(|path| {
                let lower = path.to_ascii_lowercase();
                lower.contains("vid_0416&pid_5302") && lower.contains("mi_01")
            })
            .collect()
    })
}

pub struct HidTransport {
    handle: HANDLE,
    read_event: HANDLE,
    info: HidTransportInfo,
    buffers: Vec<Vec<u8>>,
    overlaps: Vec<OVERLAPPED>,
    pending: Vec<bool>,
    next_slot: usize,
}
unsafe impl Send for HidTransport {}

impl HidTransport {
    pub fn info(&self) -> &HidTransportInfo {
        &self.info
    }

    fn new(
        path: String,
        handle: HANDLE,
        caps: HIDP_CAPS,
        report_id: u8,
        pipeline_depth: usize,
    ) -> Result<Self, LcdError> {
        let depth = pipeline_depth.clamp(1, 64);
        let output_length = caps.OutputReportByteLength as usize;
        if output_length < 2 {
            unsafe { CloseHandle(handle) };
            return Err(LcdError::Protocol(format!(
                "HID 输出报告长度异常：{output_length}"
            )));
        }
        let read_event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if read_event.is_null() {
            unsafe { CloseHandle(handle) };
            let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
            return Err(win_error("创建读取事件失败", code));
        }
        let mut buffers = Vec::with_capacity(depth);
        let mut overlaps: Vec<OVERLAPPED> = Vec::with_capacity(depth);
        for _ in 0..depth {
            let mut buffer = vec![0u8; output_length];
            buffer[0] = report_id;
            buffers.push(buffer);
            let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
            if event.is_null() {
                let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
                unsafe {
                    for prior in &overlaps {
                        CloseHandle(prior.hEvent);
                    }
                    CloseHandle(read_event);
                    CloseHandle(handle);
                }
                return Err(win_error("创建写入事件失败", code));
            }
            let mut overlap: OVERLAPPED = unsafe { std::mem::zeroed() };
            overlap.hEvent = event;
            overlaps.push(overlap);
        }
        let info = HidTransportInfo {
            path,
            output_report_length: output_length,
            input_report_length: caps.InputReportByteLength as usize,
            feature_report_length: caps.FeatureReportByteLength as usize,
            usage_page: caps.UsagePage,
            usage: caps.Usage,
            pipeline_depth: depth,
        };
        Ok(Self {
            handle,
            read_event,
            info,
            buffers,
            overlaps,
            pending: vec![false; depth],
            next_slot: 0,
        })
    }

    fn payload_offset(&self) -> usize {
        usize::from(self.info.output_report_length >= 513)
    }

    fn payload_size(&self) -> usize {
        self.info.output_report_length - self.payload_offset()
    }

    fn wait_slot(&mut self, slot: usize) -> Result<(), LcdError> {
        if !self.pending[slot] {
            return Ok(());
        }
        let event = self.overlaps[slot].hEvent;
        let wait = unsafe { WaitForSingleObject(event, WRITE_TIMEOUT_MS) };
        if wait != WAIT_OBJECT_0 {
            unsafe {
                CancelIoEx(self.handle, &self.overlaps[slot]);
                let mut ignored = 0u32;
                GetOverlappedResult(self.handle, &self.overlaps[slot], &mut ignored, 1);
            }
            self.pending[slot] = false;
            return Err(if wait == WAIT_TIMEOUT {
                LcdError::Timeout(format!("HID 输出报告超过 {WRITE_TIMEOUT_MS} ms 未完成"))
            } else {
                LcdError::Io(format!("等待 HID 完成事件失败：Win32 {wait}"))
            });
        }
        let mut transferred = 0u32;
        let ok = unsafe { GetOverlappedResult(self.handle, &self.overlaps[slot], &mut transferred, 1) };
        self.pending[slot] = false;
        if ok == 0 {
            let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
            return Err(win_error("HID 异步写入失败", code));
        }
        let expected = self.buffers[slot].len();
        if transferred as usize != expected {
            return Err(LcdError::ShortWrite {
                expected,
                actual: transferred as usize,
            });
        }
        Ok(())
    }

    fn submit(&mut self, slot: usize) -> Result<(), LcdError> {
        self.overlaps[slot].Internal = 0;
        self.overlaps[slot].InternalHigh = 0;
        self.overlaps[slot].Anonymous.Anonymous.Offset = 0;
        self.overlaps[slot].Anonymous.Anonymous.OffsetHigh = 0;
        let event = self.overlaps[slot].hEvent;
        unsafe { ResetEvent(event) };
        let mut written = 0u32;
        let ok = unsafe {
            WriteFile(
                self.handle,
                self.buffers[slot].as_ptr(),
                self.buffers[slot].len() as u32,
                &mut written,
                &mut self.overlaps[slot],
            )
        };
        if ok != 0 {
            let expected = self.buffers[slot].len();
            if written as usize != expected {
                return Err(LcdError::ShortWrite {
                    expected,
                    actual: written as usize,
                });
            }
            self.pending[slot] = false;
        } else {
            let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
            if code != ERROR_IO_PENDING {
                self.pending[slot] = false;
                return Err(win_error("HID 写入失败", code));
            }
            self.pending[slot] = true;
        }
        Ok(())
    }
}

impl LcdTransport for HidTransport {
    fn write(&mut self, data: &[u8]) -> Result<(), LcdError> {
        let payload_size = self.payload_size();
        let offset = self.payload_offset();
        for chunk in data.chunks(payload_size) {
            let slot = self.next_slot;
            if self.pending[slot] {
                self.wait_slot(slot)?;
            }
            {
                let buffer = &mut self.buffers[slot];
                buffer[offset..offset + chunk.len()].copy_from_slice(chunk);
                buffer[offset + chunk.len()..].fill(0);
            }
            self.submit(slot)?;
            self.next_slot = (slot + 1) % self.info.pipeline_depth;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), LcdError> {
        for slot in 0..self.info.pipeline_depth {
            self.wait_slot(slot)?;
        }
        Ok(())
    }

    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> Result<usize, LcdError> {
        self.flush()?;
        let len = self.info.input_report_length.max(1);
        let mut input = vec![0u8; len];
        let mut overlap: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlap.hEvent = self.read_event;
        unsafe { ResetEvent(self.read_event) };
        let mut read = 0u32;
        let ok = unsafe {
            ReadFile(
                self.handle,
                input.as_mut_ptr(),
                len as u32,
                &mut read,
                &mut overlap,
            )
        };
        if ok == 0 {
            let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
            if code != ERROR_IO_PENDING {
                return Err(win_error("HID 读取失败", code));
            }
            let wait_ms = timeout.as_millis().clamp(1, 60_000) as u32;
            let wait = unsafe { WaitForSingleObject(self.read_event, wait_ms) };
            if wait != WAIT_OBJECT_0 {
                unsafe {
                    CancelIoEx(self.handle, &overlap);
                    GetOverlappedResult(self.handle, &overlap, &mut read, 1);
                }
                return Err(if wait == WAIT_TIMEOUT {
                    LcdError::Timeout(format!("HID 输入报告等待超过 {wait_ms} ms"))
                } else {
                    LcdError::Io(format!("等待 HID 读取事件失败：Win32 {wait}"))
                });
            }
            let result = unsafe { GetOverlappedResult(self.handle, &overlap, &mut read, 1) };
            if result == 0 {
                let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
                return Err(win_error("HID 异步读取失败", code));
            }
        }
        // Windows includes a report id byte even on short, unnumbered reports.
        let offset = 1;
        let count = buffer.len().min(len.saturating_sub(offset));
        let read = (read as usize).min(len);
        let copy = count.min(read.saturating_sub(offset));
        buffer[..copy].copy_from_slice(&input[offset..offset + copy]);
        Ok(copy)
    }
}

impl Drop for HidTransport {
    fn drop(&mut self) {
        if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
            unsafe { CancelIoEx(self.handle, std::ptr::null()) };
        }
        for (index, overlap) in self.overlaps.iter().enumerate() {
            if self.pending[index] {
                let mut ignored = 0u32;
                unsafe { GetOverlappedResult(self.handle, overlap, &mut ignored, 1) };
            }
            if !overlap.hEvent.is_null() {
                unsafe { CloseHandle(overlap.hEvent) };
            }
        }
        if !self.read_event.is_null() {
            unsafe { CloseHandle(self.read_event) };
        }
        if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
            unsafe { CloseHandle(self.handle) };
        }
    }
}

pub fn open(path: &str, report_id: u8, pipeline_depth: usize) -> Result<HidTransport, LcdError> {
    let path_w = wide(path);
    let handle = unsafe {
        CreateFileW(
            path_w.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
        return match code {
            ERROR_SHARING_VIOLATION => Err(LcdError::Busy(
                "HID 接口被独占，请先关闭 TRCC 或旧版 OpenTRCC".into(),
            )),
            ERROR_ACCESS_DENIED => Err(LcdError::AccessDenied("无法打开 HID 接口".into())),
            _ => Err(win_error("CreateFileW 打开 HID 失败", code)),
        };
    }
    let mut preparsed: isize = 0;
    let ok = unsafe { HidD_GetPreparsedData(handle, &mut preparsed) };
    if ok == 0 {
        let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
        unsafe { CloseHandle(handle) };
        return Err(win_error("HidD_GetPreparsedData 失败", code));
    }
    let mut caps: HIDP_CAPS = unsafe { std::mem::zeroed() };
    let status = unsafe { HidP_GetCaps(preparsed, &mut caps) };
    unsafe { HidD_FreePreparsedData(preparsed) };
    if status < 0 {
        unsafe { CloseHandle(handle) };
        return Err(LcdError::Protocol(format!(
            "HidP_GetCaps 返回 0x{:08X}",
            status as u32
        )));
    }
    HidTransport::new(path.to_string(), handle, caps, report_id, pipeline_depth)
}

pub fn open_first(pipeline_depth: usize) -> Result<HidTransport, LcdError> {
    let paths = enumerate_hid_paths()?;
    let path = paths.first().ok_or(LcdError::NotFound)?;
    open(path, 0, pipeline_depth)
}
