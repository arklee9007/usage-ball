//! One transparent host. The visual outline lives entirely in the WebView.
//! Only hit testing and the end of a native move need desktop coordinates.
use super::{message, store, work_area, App};
use serde::Serialize;
use tauri::{Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewWindow};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
        WindowsAndMessaging::{GetCursorPos, GetWindowRect},
    },
};

pub const WIDTH: f64 = 960.;
pub const HEIGHT: f64 = 944.;
const BALL: f64 = 128.;

#[derive(Default, Clone, Copy, Serialize)]
pub struct Layout {
    x: f64,
    y: f64,
    side: Option<&'static str>,
    #[serde(skip)]
    level: u8,
    #[serde(skip)]
    scale: f64,
}

#[tauri::command]
pub fn layout(state: State<'_, App>) -> Result<Layout, String> {
    Ok(*state.surface.lock().map_err(message)?)
}

#[tauri::command]
pub fn stage(state: State<'_, App>, level: u8, docked: bool) -> Result<(), String> {
    let mut surface = state.surface.lock().map_err(message)?;
    surface.level = level.min(2);
    if !docked {
        surface.side = None;
    }
    Ok(())
}

impl Layout {
    fn hit(self, x: f64, y: f64, width: f64, height: f64) -> bool {
        let (dx, dy) = (x - self.x, y - self.y);
        let mid = BALL / 2.;
        match self.side {
            Some("left") => return dx <= 14. && (dy - mid).abs() <= 30.,
            Some("right") => return dx >= BALL - 14. && (dy - mid).abs() <= 30.,
            Some("top") => return dy <= 14. && (dx - mid).abs() <= 30.,
            Some("bottom") => return dy >= BALL - 14. && (dx - mid).abs() <= 30.,
            _ => {}
        }
        let (left, top, w, h, r) = match self.level {
            0 => (self.x, self.y, BALL, BALL, mid),
            1 => (0., self.y, width, BALL, mid),
            _ => (0., 0., width, height, 28.),
        };
        let ax = ((x - left - w / 2.).abs() - w / 2. + r).max(0.);
        let ay = ((y - top - h / 2.).abs() - h / 2. + r).max(0.);
        ax * ax + ay * ay <= (r + 1.).powi(2)
    }
}

// The saved point is always the orb's top left, including after dragging the dashboard.
fn position(w: &WebviewWindow, saved: Option<[i32; 2]>, dragged: bool) -> store::Result<()> {
    let app = w.state::<App>();
    let prev = *app.surface.lock().map_err(message)?;
    let [l, t, r, b] = work_area(w)?;
    let scale = w.scale_factor()?;
    let px = |n: f64| (n * scale).round() as i32;
    let width = px(WIDTH).min(r - l);
    let height = px(HEIGHT).min(b - t);
    let diameter = px(BALL);
    let p = w.outer_position()?;
    let [mut x, mut y] = if prev.scale == 0. {
        saved.unwrap_or([r - diameter - px(24.), b - diameter - px(24.)])
    } else {
        [p.x + px(prev.x), p.y + px(prev.y)]
    };
    let mut side = None;
    // Dragging an open view never collapses it. Only an explicit orb drag docks.
    if dragged && prev.level == 0 {
        if let Some((_, edge)) = [
            (x - l, "left"),
            (r - x - diameter, "right"),
            (y - t, "top"),
            (b - y - diameter, "bottom"),
        ]
        .into_iter()
        .min_by_key(|g| g.0)
        .filter(|g| g.0 <= px(9.))
        {
            side = Some(edge);
            match edge {
                "left" => x = l,
                "right" => x = r - diameter,
                "top" => y = t,
                _ => y = b - diameter,
            }
        }
    }
    x = x.clamp(l, r - diameter);
    y = y.clamp(t, b - diameter);
    let ox = if prev.scale == 0. {
        (x - (width - diameter) / 2).clamp(l, r - width)
    } else {
        p.x.clamp(l, r - width)
    };
    let oy = if prev.scale == 0. {
        y.clamp(t, b - height)
    } else {
        p.y.clamp(t, b - height)
    };
    if prev.level > 0 {
        x = ox + px(prev.x).clamp(0, width - diameter);
    }
    if prev.level == 2 {
        y = oy + px(prev.y).clamp(0, height - diameter);
    }
    let layout = Layout {
        x: (x - ox).clamp(0, width - diameter) as f64 / scale,
        y: (y - oy).clamp(0, height - diameter) as f64 / scale,
        side,
        scale,
        level: prev.level,
    };
    *app.surface.lock().map_err(message)? = layout;
    let size = PhysicalSize::new(width as u32, height as u32);
    if w.inner_size()? != size {
        w.set_size(size)?;
    }
    if (p.x, p.y) != (ox, oy) {
        w.set_position(PhysicalPosition::new(ox, oy))?;
    }
    w.emit("surface-layout", layout)?;
    if dragged {
        let mut c = store::open(&app.db)?;
        store::update_settings(&mut c, |s| s.position = Some([x, y]))?;
    }
    Ok(())
}

pub fn start(w: &WebviewWindow, saved: Option<[i32; 2]>) -> store::Result<()> {
    if let Some([x, y]) = saved {
        w.set_position(PhysicalPosition::new(x, y))?;
    }
    position(w, saved, false)?;
    let hwnd = w.hwnd()?.0 as usize;
    let w = w.clone();
    // WebView2 consumes input even in clear pixels. Change the OS pass-through flag
    // only when crossing the shape, never during a system drag or a button press.
    std::thread::spawn(move || {
        let mut ignored = false;
        let mut last = RECT::default();
        let mut moved = false;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(12));
            let mut point = POINT::default();
            let mut rect = RECT::default();
            if unsafe { GetWindowRect(hwnd as _, &mut rect) } == 0 {
                break;
            }
            if unsafe { GetCursorPos(&mut point) } == 0 {
                continue;
            }
            let down = unsafe { GetAsyncKeyState(VK_LBUTTON as i32) } < 0;
            if last.right != last.left
                && (last.left, last.top, last.right, last.bottom)
                    != (rect.left, rect.top, rect.right, rect.bottom)
            {
                moved = true;
            }
            last = rect;
            if down {
                continue;
            }
            if moved {
                moved = false;
                if let Err(e) = position(&w, None, true) {
                    eprintln!("Position: {e}");
                }
                unsafe {
                    GetWindowRect(hwnd as _, &mut last);
                }
                continue;
            }
            let app = w.state::<App>();
            let Ok(layout) = app.surface.lock().map(|s| *s) else {
                break;
            };
            let logical = |v: i32| v as f64 / layout.scale;
            let outside = !layout.hit(
                logical(point.x - rect.left),
                logical(point.y - rect.top),
                logical(rect.right - rect.left),
                logical(rect.bottom - rect.top),
            );
            if outside != ignored && w.set_ignore_cursor_events(outside).is_ok() {
                ignored = outside;
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transparent_pixels_pass_through() {
        let mut s = Layout {
            x: 200.,
            y: 300.,
            ..Default::default()
        };
        assert!(s.hit(264., 364., WIDTH, HEIGHT));
        assert!(!s.hit(200., 300., WIDTH, HEIGHT));
        assert!(!s.hit(500., 364., WIDTH, HEIGHT));
        s.level = 1;
        assert!(s.hit(500., 364., WIDTH, HEIGHT));
        assert!(!s.hit(1., 301., WIDTH, HEIGHT));
        s.level = 2;
        assert!(s.hit(500., 600., WIDTH, HEIGHT));
        assert!(!s.hit(0., 0., WIDTH, HEIGHT));
        s.side = Some("right");
        assert!(s.hit(325., 364., WIDTH, HEIGHT));
        assert!(!s.hit(264., 364., WIDTH, HEIGHT));
    }
}
