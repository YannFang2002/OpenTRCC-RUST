//! Windows integration. All instance and startup names are isolated from OpenTRCC.
use anyhow::{Result, ensure};
use std::{
    io,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, GetLastError, HANDLE},
    System::{Registry::*, Threading::CreateMutexW},
    UI::{
        Controls::Dialogs::*,
        Shell::{IsUserAnAdmin, ShellExecuteW},
        WindowsAndMessaging::*,
    },
};
const NAME: &str = "OpenTRCC-Rust";
const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub struct Instance(HANDLE);
impl Instance {
    pub fn acquire(restart: bool) -> Result<Option<Self>> {
        let instance_name = window_title();
        let start = Instant::now();
        loop {
            let handle = unsafe {
                CreateMutexW(
                    null(),
                    0,
                    wide(&format!(r"Local\{instance_name}.Desktop")).as_ptr(),
                )
            };
            let code = unsafe { GetLastError() };
            if handle.is_null() {
                return Err(io::Error::from_raw_os_error(code as i32).into());
            }
            if code != ERROR_ALREADY_EXISTS {
                return Ok(Some(Self(handle)));
            }
            unsafe { CloseHandle(handle) };
            if restart && start.elapsed() < Duration::from_secs(8) {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            show_window();
            return Ok(None);
        }
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
pub fn window_title() -> String {
    std::env::var("OPENTRCC_INSTANCE_NAME").unwrap_or_else(|_| NAME.into())
}
pub fn window_visible() -> bool {
    unsafe {
        let window = FindWindowW(null(), wide(&window_title()).as_ptr());
        !window.is_null() && IsWindowVisible(window) != 0
    }
}
fn show_window() {
    unsafe {
        let window = FindWindowW(null(), wide(&window_title()).as_ptr());
        if !window.is_null() {
            ShowWindowAsync(window, SW_RESTORE);
            SetForegroundWindow(window);
        }
    }
}
pub fn elevated() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}
pub fn restart_as_admin() -> Result<()> {
    let exe = std::env::current_exe()?;
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            wide("runas").as_ptr(),
            wide(&exe.to_string_lossy()).as_ptr(),
            wide("--restart").as_ptr(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    ensure!(result as isize > 32, "提升权限已取消或失败");
    Ok(())
}
pub fn open_directory(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)?;
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            wide("open").as_ptr(),
            wide(&path.to_string_lossy()).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    ensure!(result as isize > 32, "无法打开目录");
    Ok(())
}
pub fn autostart() -> bool {
    let mut size = 0;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(KEY).as_ptr(),
            wide(NAME).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            &mut size,
        ) == 0
    }
}
pub fn set_autostart(enable: bool) -> Result<()> {
    let exe = std::env::current_exe()?;
    let value = wide(&format!("\"{}\" --startup", exe.display()));
    let mut key = null_mut();
    unsafe {
        let result = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            wide(KEY).as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            null(),
            &mut key,
            null_mut(),
        );
        if result != 0 {
            return Err(io::Error::from_raw_os_error(result as i32).into());
        }
        let result = if enable {
            RegSetValueExW(
                key,
                wide(NAME).as_ptr(),
                0,
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        } else {
            RegDeleteValueW(key, wide(NAME).as_ptr())
        };
        RegCloseKey(key);
        if result != 0 && (enable || result != ERROR_FILE_NOT_FOUND) {
            return Err(io::Error::from_raw_os_error(result as i32).into());
        }
    }
    Ok(())
}
/// Only enumerate applications with a visible window, and only when the user
/// opens the picker. No background process scanning is needed for pinned FPS.
pub fn window_processes() -> Vec<String> {
    use windows_sys::Win32::{
        Foundation::HWND,
        System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
    };
    unsafe extern "system" fn collect(window: HWND, context: isize) -> i32 {
        // SAFETY: EnumWindows calls synchronously with the live Vec passed below.
        unsafe {
            if IsWindowVisible(window) == 0 || GetWindowTextLengthW(window) == 0 {
                return 1;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(window, &mut pid);
            if pid == 0 || pid == std::process::id() {
                return 1;
            }
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return 1;
            }
            let mut path = [0u16; 1024];
            let mut len = path.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut len);
            CloseHandle(handle);
            if ok != 0
                && let Some(name) = Path::new(&String::from_utf16_lossy(&path[..len as usize])).file_name()
            {
                (*(context as *mut Vec<String>)).push(name.to_string_lossy().into_owned());
            }
        }
        1
    }
    let mut out: Vec<String> = vec![];
    unsafe {
        EnumWindows(Some(collect), (&raw mut out) as isize);
    }
    out.sort_by_cached_key(|s| s.to_ascii_lowercase());
    out.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    out
}
pub fn choose_media() -> Option<PathBuf> {
    let mut buf = vec![0u16; 32768];
    let filters = wide(
        "图片或视频\0*.png;*.jpg;*.jpeg;*.gif;*.webp;*.mp4;*.mov;*.mkv;*.wmv;*.avi;*.webm;*.m4v;meta.json\0所有文件\0*.*\0",
    );
    let dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: unsafe { GetForegroundWindow() },
        lpstrFilter: filters.as_ptr(),
        lpstrFile: buf.as_mut_ptr(),
        nMaxFile: buf.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..unsafe { std::mem::zeroed() }
    };
    let mut dialog = dialog;
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(
        &buf[..buf.iter().position(|v| *v == 0)?],
    )))
}
pub fn error_box(text: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(text).as_ptr(),
            wide(NAME).as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Show,
    Start,
    Stop,
    Quit,
}
pub struct Tray {
    _tray: TrayIcon,
    pub events: Receiver<TrayAction>,
}
impl Tray {
    pub fn new(wakeup: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        let icon = image::load_from_memory(include_bytes!("../../../assets/icon/opentrcc.png"))?
            .thumbnail(32, 32)
            .into_rgba8();
        let (w, h) = icon.dimensions();
        let icon = Icon::from_rgba(icon.into_raw(), w, h)?;
        let menu = Menu::new();
        for (id, title) in [
            ("show", "打开控制台"),
            ("start", "开始推送"),
            ("stop", "停止推送"),
            ("exit", "退出 OpenTRCC Rust"),
        ] {
            if id == "exit" {
                menu.append(&PredefinedMenuItem::separator())?;
            }
            menu.append(&MenuItem::with_id(id, title, true, None))?;
        }
        let tray = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip(NAME)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()?;
        let (tx, events) = channel();
        let send = std::sync::Arc::new(move |action| {
            let _ = tx.send(action);
            wakeup();
        });
        let click = send.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                click(TrayAction::Show)
            }
        }));
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| match event.id.0.as_str() {
            "show" => send(TrayAction::Show),
            "start" => send(TrayAction::Start),
            "stop" => send(TrayAction::Stop),
            "exit" => send(TrayAction::Quit),
            _ => {}
        }));
        Ok(Self { _tray: tray, events })
    }
}
