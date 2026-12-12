//! startDragging() sends WM_NCLBUTTONDOWN/HTCAPTION to our HWND. Windows
//! normally handles it. In outline-only mode use native mouse capture and
//! move just our own HWND, without changing the user's desktop settings.
use super::{finish_drag, store};
use std::cell::{Cell, OnceCell};
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::WebviewWindow;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, ReleaseCapture, SetCapture, VK_LBUTTON},
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

// There is one transparent surface. Windows can reapply the system's
// minimum tracking width when it shows the HWND or changes its styles.
// Keep the physical size requested by the animation, including the first
// frame. Do not lock the layout mutex inside reentrant window messages.
static REQUESTED_SIZE: AtomicU64 = AtomicU64::new(0);

pub(super) fn request_size(width: i32, height: i32) {
    REQUESTED_SIZE.store(((width as u64) << 32) | height as u64, Ordering::Release);
}

thread_local! {
    static WINDOW: OnceCell<WebviewWindow> = const { OnceCell::new() };
    static START_BOUNDS: Cell<Option<[i32; 4]>> = const { Cell::new(None) };
    static OFFSET: Cell<Option<(i32,i32)>> = const { Cell::new(None) };
}

pub(super) fn install(window: &WebviewWindow, bounds: [i32; 4]) -> store::Result<()> {
    START_BOUNDS.set(Some(bounds));
    WINDOW
        .with(|w| w.set(window.clone()))
        .map_err(|_| "Duplicate drag handler")?;
    if unsafe { SetWindowSubclass(window.hwnd()?.0, Some(handle), 1, 0) } == 0 {
        return Err("Cannot attach native drag handler".into());
    }
    Ok(())
}

unsafe extern "system" fn handle(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    match msg {
        // Wry normally resizes its child to the client rect on WM_SIZE.
        // Layout::apply positions the full canvas independently of that clip.
        WM_SIZE if REQUESTED_SIZE.load(Ordering::Acquire) != 0 => return 0,
        WM_WINDOWPOSCHANGING => {
            let result = DefSubclassProc(hwnd, msg, wp, lp);
            let size = REQUESTED_SIZE.load(Ordering::Acquire);
            let pos = &mut *(lp as *mut WINDOWPOS);
            // A first-show placement may still be clamped for the wider
            // system tracking size. Stop pinning as soon as motion begins.
            if let Some([x, y, w, h]) = START_BOUNDS.get() {
                if (size >> 32) as i32 != w || size as i32 != h {
                    START_BOUNDS.set(None);
                } else if pos.flags & SWP_NOMOVE == 0 {
                    pos.x = x;
                    pos.y = y;
                }
            }
            if size != 0 && pos.flags & SWP_NOSIZE == 0 {
                pos.cx = (size >> 32) as i32;
                pos.cy = size as i32;
            }
            return result;
        }
        WM_ENTERSIZEMOVE | WM_DPICHANGED => START_BOUNDS.set(None),
        WM_NCLBUTTONDOWN if wp == HTCAPTION as usize => {
            START_BOUNDS.set(None);
            let mut full = 0i32;
            SystemParametersInfoW(SPI_GETDRAGFULLWINDOWS, 0, (&mut full as *mut i32).cast(), 0);
            if full == 0 {
                let mut cursor = POINT::default();
                let mut rect = RECT::default();
                if GetAsyncKeyState(VK_LBUTTON as i32) < 0
                    && GetCursorPos(&mut cursor) != 0
                    && GetWindowRect(hwnd, &mut rect) != 0
                {
                    SendMessageW(hwnd, WM_ENTERSIZEMOVE, 0, 0);
                    SetCapture(hwnd);
                    OFFSET.set(Some((cursor.x - rect.left, cursor.y - rect.top)));
                } else {
                    SendMessageW(hwnd, WM_EXITSIZEMOVE, 0, 0);
                }
                return 0;
            }
        }
        WM_MOUSEMOVE if OFFSET.get().is_some() => {
            if let Some((dx, dy)) = OFFSET.get() {
                let mut p = POINT::default();
                if GetCursorPos(&mut p) != 0 {
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        p.x - dx,
                        p.y - dy,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
                    );
                }
            }
            return 0;
        }
        WM_LBUTTONUP | WM_CANCELMODE | WM_CAPTURECHANGED if OFFSET.take().is_some() => {
            if msg != WM_CAPTURECHANGED {
                ReleaseCapture();
            }
            // Tao clears its drag flag on this message before the next gesture.
            SendMessageW(hwnd, WM_EXITSIZEMOVE, 0, 0);
            return 0;
        }
        WM_EXITSIZEMOVE => {
            let result = DefSubclassProc(hwnd, msg, wp, lp);
            WINDOW.with(|slot| {
                if let Some(window) = slot.get() {
                    if let Err(err) = finish_drag(window) {
                        eprintln!("Drag: {err}");
                    }
                }
            });
            return result;
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}
