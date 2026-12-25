//! Pictures of a screen area, many times a second, with mouse pointer and
//! clicks. The graphics card hands them over (desktop duplication) where that
//! works; otherwise they are copied like a screenshot.

use super::gfx::ACCENT;
use super::sys;
use crate::core::geom::*;
use crate::core::record::click_mark;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Grab {
    area: RECT,
    size: (usize, usize),
    scale: f32,
    pointer: bool,
    clicks: bool,
    dc: HDC,
    bmp: HBITMAP,
    bits: *mut u8,
    fast: Option<Duplication>,
    /// When to try again after the graphics card has let us down.
    retry: Instant,
    /// Everything drawn on top of the last picture.
    drawn: Option<Marks>,
    click: (f32, POINT),
}

#[derive(Clone, Copy, PartialEq, Default)]
struct Marks {
    pointer: Option<(isize, POINT)>,
    click: (f32, POINT),
}

impl Grab {
    pub fn new(area: RECT, scale: f32, pointer: bool, clicks: bool) -> Option<Grab> {
        let (w, h) = (area.right - area.left, area.bottom - area.top);
        unsafe {
            let dc = CreateCompatibleDC(None);
            let bi = BITMAPINFO { bmiHeader: sys::dib_header(w, -h), ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            SelectObject(dc, bmp.into());
            // Forget the click that started the recording.
            for k in [VK_LBUTTON, VK_RBUTTON] {
                GetAsyncKeyState(k.0 as i32);
            }
            Some(Grab {
                area, size: (w as usize, h as usize), scale, pointer, clicks, dc, bmp, bits: bits as *mut u8,
                fast: Duplication::new(area).ok(), retry: Instant::now() + RETRY, drawn: None, click: (0.0, POINT::default()),
            })
        }
    }

    pub fn is_fast(&self) -> bool {
        self.fast.is_some()
    }

    /// The area as it is now, and whether it differs from last time.
    pub fn take(&mut self) -> (&[u8], bool) {
        let marks = self.marks();
        let mut fresh = true;
        if self.fast.is_none() && Instant::now() > self.retry {
            // Locking the screen, for example, ends the duplication.
            self.fast = Duplication::new(self.area).ok();
            self.retry = Instant::now() + RETRY;
        }
        match self.fast.as_mut().map(Duplication::update) {
            Some(Ok(changed)) => fresh = changed,
            Some(Err(_)) => self.fast = None,
            None => {}
        }
        let same = !fresh && self.drawn == Some(marks);
        if !same {
            let copied = self.fast.as_ref().is_some_and(|f| f.copy(self.bits, self.size));
            if !copied {
                self.copy_screen();
            }
            self.draw(marks);
            self.drawn = Some(marks);
        }
        let n = self.size.0 * self.size.1 * 4;
        (unsafe { std::slice::from_raw_parts(self.bits, n) }, !same)
    }

    /// Fails while the screen is locked; the last picture stays then.
    fn copy_screen(&self) {
        unsafe {
            let screen = GetDC(None);
            let (w, h) = (self.size.0 as i32, self.size.1 as i32);
            let _ = BitBlt(self.dc, 0, 0, w, h, Some(screen), self.area.left, self.area.top, SRCCOPY | CAPTUREBLT);
            let _ = GdiFlush();
            ReleaseDC(None, screen);
        }
    }

    fn marks(&mut self) -> Marks {
        let mut c = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        let known = unsafe { GetCursorInfo(&mut c) }.is_ok();
        if self.clicks {
            // The lowest bit tells of clicks shorter than a frame.
            let pressed = [VK_LBUTTON, VK_RBUTTON]
                .iter()
                .fold(false, |p, k| unsafe { GetAsyncKeyState(k.0 as i32) } as u16 & 0x8001 != 0 || p);
            self.click = if pressed && known {
                (1.0, c.ptScreenPos)
            } else {
                ((self.click.0 - 0.15).max(0.0), self.click.1)
            };
        }
        let shown = self.pointer && known && c.flags == CURSOR_SHOWING;
        let click = if self.click.0 > 0.0 { self.click } else { Default::default() };
        Marks { pointer: shown.then_some((c.hCursor.0 as isize, c.ptScreenPos)), click }
    }

    fn draw(&mut self, m: Marks) {
        let (w, h) = self.size;
        if m.click.0 > 0.0 {
            let at = p((m.click.1.x - self.area.left) as f32 + 0.5, (m.click.1.y - self.area.top) as f32 + 0.5);
            let px = unsafe { std::slice::from_raw_parts_mut(self.bits, w * h * 4) };
            click_mark(px, w as u32, h as u32, at, 20.0 * self.scale, ACCENT, 0.7 * m.click.0);
        }
        if let Some((cursor, at)) = m.pointer {
            let icon = HICON(cursor as *mut _);
            let mut info = ICONINFO::default();
            unsafe {
                if GetIconInfo(icon, &mut info).is_ok() {
                    let (x, y) = (at.x - self.area.left - info.xHotspot as i32, at.y - self.area.top - info.yHotspot as i32);
                    let _ = DrawIconEx(self.dc, x, y, icon, 0, 0, 0, None, DI_NORMAL);
                    let _ = GdiFlush();
                    let _ = DeleteObject(info.hbmMask.into());
                    let _ = DeleteObject(info.hbmColor.into());
                }
            }
        }
    }
}

impl Drop for Grab {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bmp.into());
        }
    }
}

const RETRY: Duration = Duration::from_millis(1000);

struct Duplication {
    context: ID3D11DeviceContext,
    output: IDXGIOutputDuplication,
    copy: ID3D11Texture2D,
    /// The area within the monitor.
    part: D3D11_BOX,
    has_picture: bool,
}

impl Duplication {
    fn new(area: RECT) -> Result<Duplication> {
        let unsupported = || Error::from(DXGI_ERROR_UNSUPPORTED);
        unsafe {
            let monitor = MonitorFromRect(&area, MONITOR_DEFAULTTONEAREST);
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            // Only the card that drives the monitor can duplicate it.
            let (adapter, output) = (0..)
                .map_while(|i| factory.EnumAdapters1(i).ok())
                .find_map(|a| {
                    let o = (0..).map_while(|i| a.EnumOutputs(i).ok()).find(|o| o.GetDesc().is_ok_and(|d| d.Monitor == monitor))?;
                    Some((a, o))
                })
                .ok_or_else(unsupported)?;
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                &adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION,
                Some(&mut device), None, Some(&mut context),
            )?;
            let (device, context) = (device.ok_or_else(unsupported)?, context.ok_or_else(unsupported)?);
            let screen = output.GetDesc()?.DesktopCoordinates;
            let output = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
            let desc = output.GetDesc();
            // Turned screens arrive unturned; a plain copy is easier.
            let upright = desc.Rotation == DXGI_MODE_ROTATION_IDENTITY || desc.Rotation == DXGI_MODE_ROTATION_UNSPECIFIED;
            if !upright || desc.ModeDesc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
                return Err(unsupported());
            }
            let part = D3D11_BOX {
                left: (area.left - screen.left) as u32,
                top: (area.top - screen.top) as u32,
                front: 0,
                right: (area.right - screen.left) as u32,
                bottom: (area.bottom - screen.top) as u32,
                back: 1,
            };
            if part.right > desc.ModeDesc.Width || part.bottom > desc.ModeDesc.Height {
                return Err(unsupported());
            }
            let desc = D3D11_TEXTURE2D_DESC {
                Width: part.right - part.left,
                Height: part.bottom - part.top,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut copy = None;
            device.CreateTexture2D(&desc, None, Some(&mut copy))?;
            Ok(Duplication { context, output, copy: copy.ok_or_else(unsupported)?, part, has_picture: false })
        }
    }

    /// Takes over the latest picture. False means nothing has changed.
    fn update(&mut self) -> Result<bool> {
        unsafe {
            let (mut info, mut frame) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match self.output.AcquireNextFrame(0, &mut info, &mut frame) {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(!self.has_picture),
                r => r?,
            }
            // Without a time only the pointer has moved.
            let new = info.LastPresentTime != 0;
            if let (true, Some(frame)) = (new, &frame) {
                let texture: ID3D11Texture2D = frame.cast()?;
                self.context.CopySubresourceRegion(&self.copy, 0, 0, 0, 0, &texture, 0, Some(&self.part));
                self.has_picture = true;
            }
            self.output.ReleaseFrame()?;
            Ok(new || !self.has_picture)
        }
    }

    fn copy(&self, to: *mut u8, (w, h): (usize, usize)) -> bool {
        if !self.has_picture {
            return false;
        }
        unsafe {
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            if self.context.Map(&self.copy, 0, D3D11_MAP_READ, 0, Some(&mut m)).is_err() {
                return false;
            }
            for y in 0..h {
                let from = (m.pData as *const u8).add(y * m.RowPitch as usize);
                std::ptr::copy_nonoverlapping(from, to.add(y * w * 4), w * 4);
            }
            self.context.Unmap(&self.copy, 0);
            true
        }
    }
}
