//! Minimal, read-only UI Automation inventory for FAIRY's own visible top-level window.
//! Call from a dedicated background thread; no names, values, or patterns are requested.

#[cfg(windows)]
pub fn own_controls() -> Option<String> {
    use std::collections::VecDeque;
    use windows::{
        Win32::{
            Foundation::{HWND, LPARAM},
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            UI::{
                Accessibility::{
                    CUIAutomation, IUIAutomation, IUIAutomationElement, UIA_ButtonControlTypeId,
                    UIA_EditControlTypeId, UIA_StatusBarControlTypeId,
                },
                WindowsAndMessaging::{
                    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, WNDENUMPROC,
                },
            },
        },
        core::IUnknown,
    };

    struct ComApartment;
    impl Drop for ComApartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    struct FindWindow {
        pid: u32,
        hwnd: Option<HWND>,
    }
    unsafe extern "system" fn find_window(hwnd: HWND, data: LPARAM) -> windows::core::BOOL {
        let state = unsafe { &mut *(data.0 as *mut FindWindow) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == state.pid && unsafe { IsWindowVisible(hwnd) }.as_bool() {
            state.hwnd = Some(hwnd);
            windows::core::BOOL::from(false)
        } else {
            windows::core::BOOL::from(true)
        }
    }

    // RPC_E_CHANGED_MODE and all other failures are reported as unavailable.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return None;
    }
    let _apartment = ComApartment;
    let mut state = FindWindow {
        pid: std::process::id(),
        hwnd: None,
    };
    let callback: WNDENUMPROC = Some(find_window);
    // FALSE stops enumeration after the first visible own-process window; EnumWindows can
    // represent this intentional stop as an error, so the captured HWND is authoritative.
    let _ = unsafe { EnumWindows(callback, LPARAM(&mut state as *mut FindWindow as isize)) };
    let hwnd = state.hwnd?;

    let automation: IUIAutomation = unsafe {
        CoCreateInstance::<_, IUIAutomation>(
            &CUIAutomation,
            None::<&IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    }
    .ok()?;
    let root = unsafe { automation.ElementFromHandle(hwnd) }.ok()?;
    if unsafe { root.CurrentProcessId() }.ok()? != std::process::id() as i32 {
        return None;
    }
    let walker = unsafe { automation.ControlViewWalker() }.ok()?;
    let own_pid = std::process::id() as i32;
    let mut queue = VecDeque::<IUIAutomationElement>::new();
    if let Ok(mut child) = unsafe { walker.GetFirstChildElement(&root) } {
        loop {
            queue.push_back(child.clone());
            if queue.len() >= 64 {
                break;
            }
            match unsafe { walker.GetNextSiblingElement(&child) } {
                Ok(next) => child = next,
                Err(_) => break,
            }
        }
    }

    let (mut buttons, mut edits, mut status_bars, mut examined) = (0_u8, 0_u8, 0_u8, 0_u8);
    while let Some(element) = queue.pop_front() {
        if examined >= 64 {
            break;
        }
        examined += 1;
        if unsafe { element.CurrentProcessId() }.ok() != Some(own_pid) {
            continue;
        }
        let visible = unsafe { element.CurrentIsOffscreen() }
            .map(|offscreen| !offscreen.as_bool())
            .unwrap_or(false);
        if visible {
            match unsafe { element.CurrentControlType() }.ok() {
                Some(control) if control == UIA_ButtonControlTypeId => buttons += 1,
                Some(control) if control == UIA_EditControlTypeId => edits += 1,
                Some(control) if control == UIA_StatusBarControlTypeId => status_bars += 1,
                _ => {}
            }
            if let Ok(mut child) = unsafe { walker.GetFirstChildElement(&element) } {
                loop {
                    if queue.len() + usize::from(examined) >= 64 {
                        break;
                    }
                    queue.push_back(child.clone());
                    match unsafe { walker.GetNextSiblingElement(&child) } {
                        Ok(next) => child = next,
                        Err(_) => break,
                    }
                }
            }
        }
    }

    Some(format!(
        "UI FAIRY sendiri: {buttons} tombol, {edits} input, {status_bars} status; {examined}/64 elemen diperiksa. Nilai dan teks tidak dibaca."
    ))
}

#[cfg(not(windows))]
pub fn own_controls() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn public_api_is_read_only_and_platform_neutral() {
        #[cfg(not(windows))]
        assert_eq!(super::own_controls(), None);
    }
}
