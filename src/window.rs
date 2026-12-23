//! Native placement preserves the restore rectangle even when closed maximized.
//! Use the embedded ICO frames for both the window and the taskbar.
use eframe::egui::*;
#[cfg(windows)]
use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::{fs, path::Path};

#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct WindowPlacement {
    length: u32,
    flags: u32,
    show: u32,
    minimized: [i32; 2],
    maximized: [i32; 2],
    normal: [i32; 4],
}
#[cfg(windows)]
#[derive(Serialize, Deserialize)]
struct Saved {
    normal: [i32; 4],
    maximized: bool,
}

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn EnumThreadWindows(
        thread: u32,
        callback: unsafe extern "system" fn(isize, isize) -> i32,
        param: isize,
    ) -> i32;
    fn GetWindowTextW(hwnd: isize, text: *mut u16, len: i32) -> i32;
    fn GetWindowPlacement(hwnd: isize, placement: *mut WindowPlacement) -> i32;
    fn SetWindowPlacement(hwnd: isize, placement: *const WindowPlacement) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn SystemParametersInfoW(action: u32, param: u32, rect: *mut [i32; 4], flags: u32) -> i32;
    fn GetDC(hwnd: isize) -> isize;
    fn ReleaseDC(hwnd: isize, dc: isize) -> i32;
    fn SetClassLongPtrW(hwnd: isize, index: i32, value: isize) -> usize;
    fn LoadImageW(module: isize, resource: usize, kind: u32, w: i32, h: i32, flags: u32) -> isize;
    fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
}
#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetProcAddress(module: isize, name: *const u8) -> *const ();
    fn GetCurrentThreadId() -> u32;
    fn GetModuleHandleW(name: *const u16) -> isize;
}

#[cfg(windows)]
#[link(name = "gdi32")]
extern "system" {
    fn GetDeviceCaps(dc: isize, index: i32) -> i32;
}

#[cfg(windows)]
fn system_dpi() -> u32 {
    // user32 is statically linked. GetDpiForSystem first shipped with Windows 10.
    unsafe {
        let module = GetModuleHandleW("user32.dll\0".encode_utf16().collect::<Vec<_>>().as_ptr());
        let addr = GetProcAddress(module, c"GetDpiForSystem".as_ptr().cast());
        if !addr.is_null() {
            let dpi: unsafe extern "system" fn() -> u32 = std::mem::transmute(addr);
            return dpi();
        }
        let dc = GetDC(0);
        if dc == 0 {
            return 96;
        }
        let dpi = GetDeviceCaps(dc, 88); // LOGPIXELSX
        ReleaseDC(0, dc);
        if dpi > 0 {
            dpi as u32
        } else {
            96
        }
    }
}

/// Primary display in pixels, at most 2560 wide.
pub fn screen() -> (u32, u32) {
    #[cfg(windows)]
    let (width, height) = unsafe { (GetSystemMetrics(0), GetSystemMetrics(1)) };
    #[cfg(not(windows))]
    let (width, height) = (1920, 1080);
    if width < 640 || height < 480 {
        return (1920, 1080);
    }
    let scale = (2560. / width as f32).min(1.);
    (
        (width as f32 * scale) as u32,
        (height as f32 * scale) as u32,
    )
}

/// "Show animations in Windows" is off.
pub fn still() -> bool {
    #[cfg(windows)]
    {
        const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
        let mut on = [1, 0, 0, 0];
        unsafe {
            SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on, 0) != 0 && on[0] == 0
        }
    }
    #[cfg(not(windows))]
    false
}

pub const TITLE: &str = "Brentwood Project";
#[cfg(windows)]
const PLACEMENT: &str = "window-v2.json";
#[cfg(windows)]
pub struct Window(isize);

// This hook runs after winit enables DPI awareness. First launch is on the
// primary display, whose usable bounds exclude the taskbar on any edge.
#[cfg(windows)]
pub fn fit_work_area(viewport: ViewportBuilder) -> ViewportBuilder {
    const SPI_GETWORKAREA: u32 = 0x30;
    let mut work = [0; 4];
    if unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work, 0) } == 0 {
        return viewport;
    }
    let scale = system_dpi() as f32 / 96.;
    fit_viewport(viewport, work, scale)
}

#[cfg(windows)]
fn fit_viewport(viewport: ViewportBuilder, work: [i32; 4], scale: f32) -> ViewportBuilder {
    let [left, top, right, bottom] = work.map(|v| v as f32 / scale);
    let area = Rect::from_min_max(pos2(left, top), pos2(right, bottom));
    let size = viewport.inner_size.unwrap_or(area.size()).min(area.size());
    let min = viewport.min_inner_size.unwrap_or_default().min(size);
    viewport
        .with_inner_size(size)
        .with_min_inner_size(min)
        .with_position(area.center() - size * 0.5)
}

#[cfg(windows)]
#[test]
fn default_window_fits_scaled_work_area() {
    let viewport = ViewportBuilder::default()
        .with_inner_size([1440., 860.])
        .with_min_inner_size([960., 600.]);
    let small = fit_viewport(viewport.clone(), [0, 60, 1440, 900], 1.5);
    assert_eq!(small.position, Some(pos2(0., 40.)));
    assert_eq!(small.inner_size, Some(vec2(960., 560.)));
    assert_eq!(small.min_inner_size, small.inner_size);
    let wide = fit_viewport(viewport, [80, 0, 1920, 1080], 1.);
    assert_eq!(wide.position, Some(pos2(280., 110.)));
    assert_eq!(wide.inner_size, Some(vec2(1440., 860.)));
}

#[cfg(windows)]
#[link(name = "shell32")]
extern "system" {
    fn SetCurrentProcessExplicitAppUserModelID(id: *const u16) -> i32;
}

#[cfg(windows)]
pub fn set_app_id() {
    // Match the installer shortcuts before Windows creates the taskbar group.
    let id: Vec<_> = "SFRP.Launcher\0".encode_utf16().collect();
    unsafe { SetCurrentProcessExplicitAppUserModelID(id.as_ptr()) };
}

#[cfg(windows)]
unsafe extern "system" fn find(hwnd: isize, out: isize) -> i32 {
    let mut buf = [0u16; 64];
    let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    if buf[..len as usize].iter().copied().eq(TITLE.encode_utf16()) {
        *(out as *mut isize) = hwnd;
        return 0;
    }
    1
}
#[cfg(windows)]
impl Window {
    pub fn init(home: &Path) -> Self {
        let mut hwnd = 0isize;
        // Enumeration is synchronous and confined to this UI thread.
        unsafe {
            EnumThreadWindows(GetCurrentThreadId(), find, &mut hwnd as *mut _ as isize);
            if hwnd != 0 {
                let module = GetModuleHandleW(std::ptr::null());
                const SM_CXSMICON: i32 = 49;
                const SM_CXICON: i32 = 11;
                const IMAGE_ICON: u32 = 1;
                const LR_SHARED: u32 = 0x8000;
                const GCLP_HICON: i32 = -14;
                const GCLP_HICONSM: i32 = -34;
                const WM_SETICON: u32 = 0x80;
                // winit registers the class with both icon handles null. Supply
                // shared resource handles for shell queries even before activation.
                for (slot, metric, class) in
                    [(1, SM_CXICON, GCLP_HICON), (0, SM_CXSMICON, GCLP_HICONSM)]
                {
                    let size = GetSystemMetrics(metric);
                    let icon = LoadImageW(module, 1, IMAGE_ICON, size, size, LR_SHARED);
                    if icon != 0 {
                        SetClassLongPtrW(hwnd, class, icon);
                        // eframe scales its PNG after app construction. Queue the
                        // native-size ICO frames after that initialization.
                        PostMessageW(hwnd, WM_SETICON, slot, icon);
                    }
                }
                if let Some(saved) = fs::read(home.join(PLACEMENT))
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Saved>(&b).ok())
                {
                    let [x, y, right, bottom] = saved.normal;
                    if (480..=32768).contains(&right.saturating_sub(x))
                        && (300..=32768).contains(&bottom.saturating_sub(y))
                    {
                        // SetWindowPlacement also relocates windows from disconnected displays.
                        let place = WindowPlacement {
                            length: std::mem::size_of::<WindowPlacement>() as u32,
                            show: if saved.maximized { 3 } else { 1 },
                            normal: saved.normal,
                            minimized: [-1, -1],
                            maximized: [-1, -1],
                            flags: 0,
                        };
                        SetWindowPlacement(hwnd, &place);
                    }
                }
            }
        }
        Self(hwnd)
    }

    pub fn save(&self, home: &Path) {
        let mut place = WindowPlacement {
            length: std::mem::size_of::<WindowPlacement>() as u32,
            ..Default::default()
        };
        if self.0 != 0 && unsafe { GetWindowPlacement(self.0, &mut place) } != 0 {
            let saved = Saved {
                normal: place.normal,
                maximized: place.show == 3 || place.flags & 2 != 0,
            };
            let _ = fs::write(home.join(PLACEMENT), serde_json::to_vec(&saved).unwrap());
        }
    }
}

// winit delegates these commands to Windows' native caption and sizing loops (including Snap).
pub fn frame(ui: &Ui, bar: Rect, maximized: bool) {
    let ctx = ui.ctx();
    let drag = ui.interact(bar.shrink(6.), "caption".into(), Sense::click_and_drag());
    if drag.double_clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if drag.drag_started() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if maximized {
        return;
    }
    let r = ui.max_rect();
    let Some(p) = ctx.pointer_hover_pos() else {
        return;
    };
    let edge = |a: f32, b: f32| {
        if a < 6. {
            -1
        } else if b < 6. {
            1
        } else {
            0
        }
    };
    use ResizeDirection::*;
    let (direction, cursor) = match (
        edge(p.x - r.left(), r.right() - p.x),
        edge(p.y - r.top(), r.bottom() - p.y),
    ) {
        (-1, -1) => (NorthWest, CursorIcon::ResizeNwSe),
        (1, -1) => (NorthEast, CursorIcon::ResizeNeSw),
        (1, 1) => (SouthEast, CursorIcon::ResizeNwSe),
        (-1, 1) => (SouthWest, CursorIcon::ResizeNeSw),
        (-1, 0) => (West, CursorIcon::ResizeHorizontal),
        (1, 0) => (East, CursorIcon::ResizeHorizontal),
        (0, -1) => (North, CursorIcon::ResizeVertical),
        (0, 1) => (South, CursorIcon::ResizeVertical),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
    }
}
