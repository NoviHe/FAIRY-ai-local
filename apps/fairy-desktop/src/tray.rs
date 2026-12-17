use std::{mem::size_of, ptr::null_mut};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    UI::{
        Shell::{
            DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
            RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW,
        },
        WindowsAndMessaging::{
            AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, IDI_APPLICATION, LoadIconW,
            MF_STRING, PostMessageW, RegisterWindowMessageW, SC_MINIMIZE, SW_HIDE, SW_RESTORE,
            SetForegroundWindow, ShowWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
            WM_APP, WM_CLOSE, WM_LBUTTONUP, WM_NCDESTROY, WM_NULL, WM_RBUTTONUP, WM_SYSCOMMAND,
        },
    },
};
use windows_sys::w;

const ICON_ID: u32 = 1;
const TRAY_EVENT: u32 = WM_APP + 81;

pub(super) fn install(window: &gpui::Window) -> bool {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return false;
    };
    let hwnd = handle.hwnd.get() as HWND;
    // This runs on the GPUI thread that owns the window.
    unsafe {
        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        if SetWindowSubclass(
            hwnd,
            Some(tray_window),
            ICON_ID as usize,
            taskbar_created as usize,
        ) == 0
        {
            return false;
        }
        if !add_icon(hwnd) {
            RemoveWindowSubclass(hwnd, Some(tray_window), ICON_ID as usize);
            return false;
        }
    }
    true
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    // All fields outside the selected notification flags are unused.
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = ICON_ID;
    data
}

fn add_icon(hwnd: HWND) -> bool {
    let mut data = icon_data(hwnd);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = TRAY_EVENT;
    data.hIcon = unsafe { LoadIconW(null_mut(), IDI_APPLICATION) };
    data.szTip[..5].copy_from_slice(&[70, 65, 73, 82, 89]);
    unsafe { Shell_NotifyIconW(NIM_ADD, &data) != 0 }
}

fn restore(hwnd: HWND) {
    unsafe {
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
}

fn open_menu(hwnd: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let mut cursor = POINT { x: 0, y: 0 };
        if AppendMenuW(menu, MF_STRING, 1, w!("Buka FAIRY")) != 0
            && AppendMenuW(menu, MF_STRING, 2, w!("Keluar FAIRY")) != 0
            && GetCursorPos(&mut cursor) != 0
        {
            SetForegroundWindow(hwnd);
            let chosen = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                cursor.x,
                cursor.y,
                0,
                hwnd,
                null_mut(),
            );
            PostMessageW(hwnd, WM_NULL, 0, 0);
            match chosen {
                1 => restore(hwnd),
                2 => {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
                _ => {}
            }
        }
        DestroyMenu(menu);
    }
}

unsafe extern "system" fn tray_window(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    taskbar_created: usize,
) -> LRESULT {
    match message {
        TRAY_EVENT if wparam == ICON_ID as usize => match lparam as u32 {
            WM_LBUTTONUP => {
                restore(hwnd);
                return 0;
            }
            WM_RBUTTONUP => {
                open_menu(hwnd);
                return 0;
            }
            _ => {}
        },
        WM_SYSCOMMAND if wparam & 0xfff0 == SC_MINIMIZE as usize => {
            unsafe { ShowWindow(hwnd, SW_HIDE) };
            return 0;
        }
        WM_NCDESTROY => unsafe {
            Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd));
            RemoveWindowSubclass(hwnd, Some(tray_window), id);
        },
        message
            if taskbar_created != 0 && message as usize == taskbar_created && !add_icon(hwnd) =>
        {
            restore(hwnd);
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}
