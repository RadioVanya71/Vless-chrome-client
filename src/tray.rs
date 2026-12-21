// Keep a message loop even while Chrome owns a background-only session.
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::{Arc, Mutex};
use vless_chrome_client::model::State;
use windows_sys::Win32::{
    System::LibraryLoader::GetModuleHandleW,
    UI::{Shell::*, WindowsAndMessaging::*},
};

const CLICK: u32 = WM_APP + 1;
const STOP: u32 = WM_APP + 2;

pub struct Tray {
    window: usize,
    thread: std::thread::JoinHandle<()>,
}

impl Tray {
    pub fn start(state: Arc<Mutex<State>>) -> Option<Self> {
        let (tx, rx) = std::sync::mpsc::channel();
        // The helper owns its window. Only its numeric handle crosses threads.
        let thread = std::thread::Builder::new()
            .name("Onyx tray".into())
            .spawn(move || unsafe {
                let module = GetModuleHandleW(null_mut());
                let icon = LoadIconW(module, std::ptr::without_provenance(1));
                if icon.is_null() {
                    return;
                }
                let class: Vec<_> = "STATIC".encode_utf16().chain(Some(0)).collect();
                let window = CreateWindowExW(
                    0,
                    class.as_ptr(),
                    null_mut(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    null_mut(),
                    module,
                    null_mut(),
                );
                if window.is_null() {
                    return;
                }
                let mut data: NOTIFYICONDATAW = zeroed();
                data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
                data.hWnd = window;
                data.uID = 1;
                data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
                data.uCallbackMessage = CLICK;
                data.hIcon = icon;
                for (dst, ch) in data.szTip.iter_mut().zip("Onyx VPN".encode_utf16()) {
                    *dst = ch;
                }
                if Shell_NotifyIconW(NIM_ADD, &data) != 0 {
                    if tx.send(window as usize).is_ok() {
                        let mut msg: MSG = zeroed();
                        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                            if msg.message == STOP {
                                break;
                            }
                            if msg.message == CLICK && msg.lParam as u32 == WM_LBUTTONUP {
                                if let Ok(mut s) = state.lock() {
                                    s.show_window = true;
                                }
                            } else {
                                DispatchMessageW(&msg);
                            }
                        }
                    }
                    Shell_NotifyIconW(NIM_DELETE, &data);
                }
                DestroyWindow(window);
            })
            .ok()?;
        let window = rx.recv().ok()?;
        Some(Self { window, thread })
    }

    pub fn stop(self) {
        unsafe {
            if PostMessageW(self.window as _, STOP, 0, 0) != 0 {
                let _ = self.thread.join();
            }
        }
    }
}
