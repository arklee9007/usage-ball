//! The transparent HWND follows the SVG. Only a completed native drag changes
//! the saved orb anchor. Resizing during a morph must never count as dragging.
use super::{message, store, work_area, App};
use serde::Serialize;
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager, PhysicalPosition, State, WebviewWindow};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON},
        WindowsAndMessaging::{
            GetCursorPos, GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER,
        },
    },
};

mod drag;
pub const BALL: f64 = 92.;
const WIDTH: f64 = 688.;
const HEIGHT: f64 = 500.;

#[derive(Default, Clone, Copy)]
pub struct Layout {
    anchor: [i32; 2],
    area: [i32; 4],
    scale: f64,
    side: Option<&'static str>,
    progress: f64,
    disable_expanded_dock: bool,
    preferred: [f64; 2],
    menu: f64,
    reveal: f64,
}

#[derive(Serialize, Clone)]
pub struct View {
    side: Option<&'static str>,
    width: f64,
    height: f64,
    opens_left: bool,
    offset: [f64; 2],
    menu_offset: f64,
}

impl Layout {
    fn view(self) -> View {
        let [l, t, r, b] = self.area;
        let width = self.preferred[0].max(WIDTH).min((r - l) as f64 / self.scale);
        let height = self.preferred[1].max(HEIGHT).min((b - t) as f64 / self.scale);
        let [x, y] = self.anchor;
        let d = self.px(BALL);
        let extra = self.px(width) - d;
        let opens_left = x - l >= extra || (r - x - d < extra && x - l >= r - x - d);
        let offset = |delta: i32| {
            let origin = if opens_left { x - delta } else { x };
            (x - origin.clamp(l, (r - d - delta).max(l))) as f64 / self.scale
        };
        View {
            side: self.side, width, height, opens_left,
            offset: [offset(extra), (y - y.min(b - self.px(height))) as f64 / self.scale],
            menu_offset: offset(self.px(452.)),
        }
    }

    fn px(self, n: f64) -> i32 {
        (n * self.scale).round() as i32
    }

    fn bounds(self) -> [i32; 4] {
        let [l, t, r, b] = self.area;
        let [x, y] = self.anchor;
        let d = self.px(BALL);
        let view = self.view();
        if self.menu > 0. {
            let extra = self.px(self.menu);
            let left = if view.opens_left { x - extra } else { x };
            return [left.clamp(l, (r - d - extra).max(l)), y, d + extra, d];
        }
        if self.progress == -2. {
            let width = self.px(view.width).min(r-l);
            let height = self.px(12.);
            return [(if view.opens_left { x + d - width } else { x }).clamp(l,r-width),
                if self.side == Some("bottom") { b-height } else { t }, width, height];
        }
        let w = self
            .px(BALL + (view.width - BALL) * self.progress.clamp(0., 1.))
            .min(r - l);
        let h = self
            .px(BALL + (view.height - BALL) * (self.progress - 1.).clamp(0., 1.))
            .min(b - t);
        [(if view.opens_left { x - (w - d) } else { x }).clamp(l, r - w), y.clamp(t, b - h), w, h]
    }

    // Keep the opposite edge still. If space runs out, slide the view
    // into the work area. A docked orb retains its original return point.
    fn resized(mut self, size: [f64; 2], left: bool, top: bool) -> Self {
        let [x, y, old_width, old_height] = self.bounds();
        self.preferred[0] = size[0];
        if self.progress == 2. {
            self.preferred[1] = size[1];
        }
        let view = self.view();
        self.preferred[0] = view.width;
        if self.progress == 2. {
            self.preferred[1] = view.height;
        }
        if self.side.is_none() {
            let [l, t, r, b] = self.area;
            let [_, _, width, height] = self.bounds();
            let y = if top { y + old_height - height } else { y };
            let start = if left { x + old_width - width } else { x };
            self.anchor = [
                start.clamp(l, r - width) + width - self.px(BALL),
                y.clamp(t, b - height),
            ];
        }
        self
    }

    fn apply(self, w: &WebviewWindow) -> store::Result<()> {
        let [x, y, width, height] = self.bounds();
        // Keep one WebView at dashboard size. The outer window clips it to
        // the resting stage, so an old texture cannot move with its left edge.
        let mut canvas = self;
        canvas.progress = 2.;
        canvas.menu = 0.;
        let [cx, cy, cw, ch] = canvas.bounds();
        drag::request_size(width, height);
        if unsafe {
            SetWindowPos(
                w.hwnd()?.0,
                std::ptr::null_mut(),
                x,
                y,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        w.with_webview(move |web| unsafe {
            let controller = web.controller();
            let mut child = Default::default();
            let mut rect = Default::default();
            if controller.ParentWindow(&mut child).is_ok() && controller.Bounds(&mut rect).is_ok() {
                rect.left = 0;
                rect.top = 0;
                rect.right = cw;
                rect.bottom = ch;
                let _ = controller.SetBounds(rect);
                SetWindowPos(child.0, std::ptr::null_mut(), cx-x, cy-y, cw, ch,
                    SWP_NOZORDER | SWP_NOACTIVATE);
            }
        })?;
        Ok(())
    }

    fn can_dock(self) -> bool {
        self.side.is_some() && (self.progress == 0. || self.progress == -1. ||
            (!self.disable_expanded_dock && matches!(self.side, Some("top" | "bottom"))))
    }

    fn drop_at(&mut self, px: i32, py: i32) {
        let [l, t, r, b] = self.area;
        let [_, _, width, height] = self.bounds();
        let d = self.px(BALL);
        let x = px.clamp(l, r - width);
        let y = py.clamp(t, b - height);
        let nearest = [(x-l, "left"), (r-x-width, "right"), (y-t, "top"), (b-y-height, "bottom")]
            .into_iter().filter(|(_, side)| self.progress == 0. ||
                (!self.disable_expanded_dock && matches!(*side, "top" | "bottom")))
            .min_by_key(|g| g.0).filter(|g| g.0 <= self.px(9.));
        self.side = nearest.map(|(_, side)| side);
        self.anchor = [
            match self.side {
                Some("left") => l,
                Some("right") => r - d,
                _ => x + width - d,
            },
            match self.side {
                Some("top") => t,
                Some("bottom") => b - d,
                _ => y,
            },
        ];
    }

    fn hit(self, x: f64, y: f64, width: f64, height: f64) -> bool {
        let mut dx = (x - width / 2.).abs();
        let mut dy = (y - height / 2.).abs();
        if self.menu > 0. {
            let offset = self.view().menu_offset * (1. - self.reveal / self.menu);
            let u = if self.view().opens_left { width - x - (self.menu - self.reveal - offset) } else { x - offset };
            let end = (u - (BALL + self.reveal - 25.)).max(0.);
            return (u - 46.).powi(2) + dy * dy <= 46. * 46.
                || (u >= 80. && end * end + dy * dy <= 25. * 25.);
        }
        if self.progress == -2. {
            return dx <= width / 2. && dy <= height / 2.;
        }
        if self.progress < 0. {
            let p = -self.progress;
            let across = BALL + (12. - BALL) * p;
            let along = BALL + (52. - BALL) * p + 16. * (std::f64::consts::PI * p).sin();
            match self.side {
                Some("left") => return x >= 0. && x <= across && dy <= along / 2.,
                Some("right") => return x <= width && x >= width - across && dy <= along / 2.,
                Some("top") => return y >= 0. && y <= across && dx <= along / 2.,
                Some("bottom") => return y <= height && y >= height - across && dx <= along / 2.,
                _ => {}
            }
        }
        let radius = (BALL / 2. - 18. * (self.progress - 1.).max(0.))
            .min(width / 2.)
            .min(height / 2.);
        dx = (dx - width / 2. + radius).max(0.);
        dy = (dy - height / 2. + radius).max(0.);
        dx * dx + dy * dy <= radius.powi(2)
    }
}

// Reapply the stage bounds before showing, then let Tao set its own
// visibility flag so subsequent cursor/style updates keep the HWND visible.
pub fn show(w: &WebviewWindow) -> store::Result<()> {
    let layout = *w.state::<App>().surface.lock().map_err(message)?;
    layout.apply(w)?;
    w.show()?;
    Ok(())
}

#[tauri::command]
pub fn layout(window: WebviewWindow, state: State<'_, App>, preferred: Option<[f64; 2]>) -> Result<View, String> {
    let mut s = state.surface.lock().map_err(message)?;
    if let Some(size) = preferred {
        s.preferred = size;
    }
    let next = *s;
    drop(s);
    next.apply(&window).map_err(message)?;
    Ok(next.view())
}

#[tauri::command]
pub fn resize_surface(
    window: WebviewWindow,
    state: State<'_, App>,
    size: [f64; 2],
    left: bool,
    top: bool,
) -> Result<View, String> {
    let old = *state.surface.lock().map_err(message)?;
    if old.progress != 1. && old.progress != 2. {
        return Ok(old.view());
    }
    let next = old.resized(size, left, top);
    if old.bounds() != next.bounds() {
        next.apply(&window).map_err(message)?;
    }
    *state.surface.lock().map_err(message)? = next;
    Ok(next.view())
}

#[tauri::command]
pub fn stage(
    window: WebviewWindow,
    state: State<'_, App>,
    progress: f64,
    menu: Option<f64>,
    reveal: Option<f64>,
    expanded_dock: Option<bool>,
) -> Result<(), String> {
    let mut next = *state.surface.lock().map_err(message)?;
    let previous = next.bounds();
    next.menu = if progress == 0. {
        menu.unwrap_or_default().clamp(0., 452.)
    } else {
        0.
    };
    next.reveal = reveal.unwrap_or(next.menu).clamp(0., next.menu);
    if let Some(enabled) = expanded_dock {
        next.disable_expanded_dock = !enabled;
    }
    // -1 is the original orb tab, -2 clips the full-width canvas to the edge.
    next.progress = progress.clamp(-2., 2.);
    if previous != next.bounds() {
        next.apply(&window).map_err(message)?;
    }
    *state.surface.lock().map_err(message)? = next;
    Ok(())
}

fn finish_drag(w: &WebviewWindow) -> store::Result<()> {
    let app = w.state::<App>();
    let mut next = *app.surface.lock().map_err(message)?;
    let [left, top, ..] = next.bounds();
    let p = w.outer_position()?;
    if (left, top) == (p.x, p.y) {
        return Ok(());
    }
    next.area = work_area(w)?;
    let ratio = w.scale_factor()? / next.scale;
    next.scale *= ratio;
    next.drop_at(p.x, p.y);
    next.apply(w)?;
    *app.surface.lock().map_err(message)? = next;
    w.emit("surface-layout", next.view())?;
    let mut c = store::open(&app.db)?;
    store::update_settings(&mut c, |s| s.position = Some(next.anchor))?;
    Ok(())
}

pub fn start(w: &WebviewWindow, saved: Option<[i32; 2]>) -> store::Result<()> {
    if let Some([x, y]) = saved {
        w.set_position(PhysicalPosition::new(x, y))?;
    }
    let mut initial = Layout {
        area: work_area(w)?,
        scale: w.scale_factor()?,
        ..Default::default()
    };
    let [_, _, r, b] = initial.area;
    let margin = initial.px(BALL + 24.);
    initial.anchor = saved.unwrap_or([r - margin, b - margin]);
    let [l, t, _, _] = initial.area;
    let d = initial.px(BALL);
    initial.anchor[0] = initial.anchor[0].clamp(l, r-d);
    initial.anchor[1] = initial.anchor[1].clamp(t, b-d);
    drag::install(w, initial.bounds())?;
    initial.apply(w)?;
    *w.state::<App>().surface.lock().map_err(message)? = initial;
    let hwnd = w.hwnd()?.0 as usize;
    let w = w.clone();
    // Observe button transitions without a global hook, focus changes or synthetic
    // clicks. Never change WebView hit testing while a button is held.
    std::thread::spawn(move || {
        let mut ignored = false;
        let mut pressed = false;
        let mut outside_since = None;
        let mut hovering = false;
        loop {
            std::thread::sleep(Duration::from_millis(8));
            let mut point = POINT::default();
            let mut rect = RECT::default();
            if unsafe { GetWindowRect(hwnd as _, &mut rect) } == 0 {
                break;
            }
            if unsafe { GetCursorPos(&mut point) } == 0 {
                continue;
            }
            let app = w.state::<App>();
            let Ok(s) = app.surface.lock().map(|v| *v) else {
                break;
            };
            let logical = |v: i32| v as f64 / s.scale;
            let inside = s.hit(
                logical(point.x - rect.left),
                logical(point.y - rect.top),
                logical(rect.right - rect.left),
                logical(rect.bottom - rect.top),
            );
            let down = unsafe { GetAsyncKeyState(VK_LBUTTON as i32) } < 0;
            if down && !pressed && !inside {
                let _ = w.emit("surface-action", "outside");
            }
            pressed = down;
            if down || unsafe { GetAsyncKeyState(VK_RBUTTON as i32) } < 0 {
                continue;
            }
            if ignored == inside && w.set_ignore_cursor_events(!inside).is_ok() {
                ignored = !inside;
            }
            if !s.can_dock() || s.menu > 0. {
                outside_since = None;
                hovering = false;
            } else if s.progress < 0. {
                if inside && !hovering {
                    let _ = w.emit("surface-action", "reveal");
                }
                hovering = inside;
                outside_since = None;
            } else if s.progress >= 0. && !inside {
                if outside_since.get_or_insert_with(Instant::now).elapsed()
                    >= Duration::from_millis(220)
                {
                    let _ = w.emit("surface-action", "tuck");
                    outside_since = None;
                }
                hovering = false;
            } else {
                hovering = inside;
                outside_since = None;
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn screen() -> Layout {
        Layout {
            area: [0, 0, 1920, 1030],
            scale: 1.25,
            anchor: [1805, 915],
            ..Default::default()
        }
    }
    #[test]
    fn physical_bounds_and_top_edge() {
        let mut s = screen();
        assert_eq!(s.bounds(), [1805, 915, 115, 115]);
        s.progress = 1.;
        assert_eq!(s.bounds(), [1060, 915, 860, 115]);
        s.progress = 2.;
        assert_eq!(s.bounds(), [1060, 405, 860, 625]);
        s.anchor = [500, 0];
        for i in 0..=100 {
            s.progress = i as f64 / 50.;
            let [x, y, w, h] = s.bounds();
            assert_eq!(y, 0);
            assert!(x >= 0 && x + w <= 1920 && h <= 625);
        }
    }
    #[test]
    fn resize_floor_shared_width_and_dock() {
        let mut s = screen();
        s.anchor = [1100, 100];
        s.progress = 1.;
        let [x, _, w, _] = s.bounds();
        s = s.resized([800., 650.], true, false);
        assert_eq!(s.bounds(), [x + w - 1000, 100, 1000, 115]);
        s.progress = 2.;
        assert_eq!(s.bounds()[3], 625);
        s = s.resized([820., 600.], false, false);
        assert_eq!(s.bounds()[2..], [1025, 750]);
        s.progress = 1.;
        assert_eq!(s.bounds()[2..], [1025, 115]);
        s.progress = 0.;
        s.anchor = [0, 100];
        s.drop_at(s.anchor[0], s.anchor[1]);
        s.progress = 2.;
        s = s.resized([300., 200.], false, false);
        assert_eq!(s.bounds(), [0, 100, 860, 625]);
        s.progress = 0.;
        assert_eq!(s.bounds(), [0, 100, 115, 115]);
        assert_eq!(s.side, Some("left"));
    }

    #[test]
    fn top_left_resize_preserves_opposite_corner() {
        let mut s = screen();
        s.progress = 2.;
        let bigger = s.resized([800., 600.], true, true);
        assert_eq!(bigger.bounds(), [920, 280, 1000, 750]);
        assert_eq!(bigger.resized([50., 50.], true, true).bounds(), s.bounds());
    }

    #[test]
    fn menu_grows_inward_and_leaves_transparent_pixels_free() {
        let mut s = screen();
        s.menu = 452.;
        s.reveal = 80.;
        assert!(!s.hit(40., 46., 544., 92.));
        assert!(s.hit(410., 46., 544., 92.));
        s.reveal = s.menu;
        assert_eq!(s.bounds(), [1240, 915, 680, 115]);
        assert!(s.hit(498., 46., 544., 92.));
        assert!(s.hit(40., 46., 544., 92.));
        assert!(!s.hit(40., 6., 544., 92.));
        s.area[2] = 960;
        s.anchor = [420, 0];
        assert_eq!(s.bounds(), [280, 0, 680, 115]);
        s.anchor = [0, 0];
        assert_eq!(s.bounds(), [0, 0, 680, 115]);
        assert!(s.hit(46., 46., 544., 92.));
        assert!(!s.hit(540., 25., 544., 92.));
    }

    #[test]
    fn expanded_dock_and_direction() {
        for progress in [1., 2.] {
            let mut s = screen();
            s.progress = progress;
            s.preferred = [800., 560.];
            let [_, _, w, h] = s.bounds();
            for x in [0,1920-w] {
                s.drop_at(x,100);
                assert!(!s.can_dock());
                assert_eq!(s.bounds(), [x,100,w,h]);
            }
            for (x, y, side, ty) in [(0,2,"top",0),(200,1030-h-3,"bottom",1015)] {
                s.drop_at(x,y);
                assert_eq!(s.side, Some(side));
                assert!(s.can_dock());
                let expanded = s.bounds();
                s.progress = -2.;
                assert_eq!(s.bounds(), [x,ty,w,15]);
                assert!(s.hit(795.,6.,800.,12.));
                assert!(!s.hit(400.,15.,800.,12.));
                s.progress = progress;
                assert_eq!(s.bounds(), expanded);
                s.disable_expanded_dock = true;
                assert!(!s.can_dock());
                s.drop_at(x,y);
                assert_eq!(s.side,None);
                assert_eq!(s.bounds(),[x,y,w,h]);
                s.disable_expanded_dock = false;
            }
            s.drop_at(200,100);
            assert_eq!(s.side, None);
            assert_eq!(s.bounds(), [200,100,w,h]);
        }
        let mut s = screen();
        s.anchor = [800,100];
        assert!(s.view().opens_left);
    }

    #[test]
    fn hit_and_dock() {
        for x in [0,1805] { for y in [0,915] {
            let mut s = screen();
            s.disable_expanded_dock = true;
            s.drop_at(x,y);
            assert!(s.can_dock());
            assert_eq!(s.anchor,[x,y]);
        }}
        for (edge, anchor, point) in [
            ("left", [0, 400], [4., 46.]),
            ("right", [1805, 400], [90., 46.]),
            ("top", [300, 0], [46., 4.]),
            ("bottom", [300, 915], [46., 90.]),
        ] {
            let mut s = screen();
            s.anchor = anchor;
            s.drop_at(s.anchor[0], s.anchor[1]);
            assert_eq!(s.side, Some(edge));
            s.progress = -1.;
            assert!(s.hit(point[0], point[1], 92., 92.));
            assert!(!s.hit(46., 46., 92., 92.));
            for level in [0., 1., 2., 1., 0.] {
                s.progress = level;
                let [_, _, w, h] = s.bounds();
                assert!(s.hit(46., 46., w as f64 / s.scale, h as f64 / s.scale));
                assert!(!s.hit(1., 1., w as f64 / s.scale, h as f64 / s.scale));
                assert_eq!(s.side, Some(edge));
            }
            s.anchor = [300, 400];
            s.drop_at(s.anchor[0], s.anchor[1]);
            assert!(s.side.is_none());
        }
    }
}
