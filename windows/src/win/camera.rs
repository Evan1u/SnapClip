//! The camera picture as a round bubble. While the area is being chosen it is
//! painted there; during the recording it is a small window inside the area, so
//! that it gets recorded like everything else.

use super::media::Reader;
use super::sys;
use super::{create_window, post, set_cursor, Event, WM_REPAINT};
use crate::core::geom::*;
use crate::core::image::Image;
use crate::core::record::bubble;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::*;

struct Shared {
    stop: AtomicBool,
    latest: Mutex<Option<Image>>,
    /// Window to tell about new pictures.
    viewer: AtomicIsize,
    size: AtomicU32,
}

pub struct Camera(Arc<Shared>);

impl Drop for Camera {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Relaxed);
    }
}

impl Camera {
    pub fn open(id: String, viewer: HWND, size: u32) -> Camera {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            latest: Mutex::new(None),
            viewer: AtomicIsize::new(viewer.0 as isize),
            size: AtomicU32::new(size),
        });
        let s = shared.clone();
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let watch = || -> windows::core::Result<()> {
                let mut reader = Reader::open(&id)?;
                while !s.stop.load(Ordering::Relaxed) {
                    let Some((w, h, px)) = reader.read()? else { continue };
                    let size = s.size.load(Ordering::Relaxed).max(8);
                    let img = Image::from_vec(size, size, bubble(&px, w, h, size, (size as f32 / 60.0).max(2.0)));
                    *s.latest.lock().unwrap() = Some(img);
                    let viewer = HWND(s.viewer.load(Ordering::Relaxed) as *mut _);
                    unsafe {
                        let _ = PostMessageW(Some(viewer), WM_REPAINT, WPARAM(0), LPARAM(0));
                    }
                }
                Ok(())
            };
            if let Err(e) = watch() {
                if !s.stop.load(Ordering::Relaxed) {
                    post(Event::CameraFailed(e.message()));
                }
            }
        });
        Camera(shared)
    }

    pub fn picture(&self) -> Option<Image> {
        self.0.latest.lock().unwrap().clone()
    }

    pub fn resize(&self, size: u32) {
        self.0.size.store(size, Ordering::Relaxed);
    }
}

/// Lower right corner of the recorded area.
pub fn place(area: R, k: f32) -> R {
    let size = (area.w.min(area.h) * 0.3).clamp(72.0 * k, 220.0 * k).round();
    let gap = (16.0 * k).round();
    r(area.right() - gap - size, area.bottom() - gap - size, size, size)
}

/// The window during a recording. It can be dragged around.
pub struct Bubble {
    pub hwnd: HWND,
    camera: Camera,
}

impl Bubble {
    pub fn open(camera: Camera, at: R) -> Option<Bubble> {
        let rc = RECT { left: at.x as i32, top: at.y as i32, right: at.right() as i32, bottom: at.bottom() as i32 };
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
        let hwnd = create_window(ex, WS_POPUP, rc, None).ok()?;
        camera.0.viewer.store(hwnd.0 as isize, Ordering::Relaxed);
        camera.resize(at.w as u32);
        let b = Bubble { hwnd, camera };
        b.show();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        Some(b)
    }

    pub fn show(&self) {
        if let Some(img) = self.camera.picture() {
            sys::show_layer(self.hwnd, &img);
        }
    }

    pub fn handle(&self, msg: u32) -> Option<LRESULT> {
        match msg {
            WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
            // Windows moves windows by their caption.
            WM_NCHITTEST => Some(LRESULT(HTCAPTION as isize)),
            WM_SETCURSOR => {
                set_cursor(Some(IDC_SIZEALL));
                Some(LRESULT(1))
            }
            _ => None,
        }
    }
}

impl Drop for Bubble {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
