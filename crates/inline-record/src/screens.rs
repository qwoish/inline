//! The displays, and Windows' capture of one of them or of a single window.

use std::ffi::c_void;

use windows::Foundation::TimeSpan;
use windows::Graphics::Capture::{
    Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Direct3D11::{D3D11_TEXTURE2D_DESC, ID3D11Texture2D};
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW,
    HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{BOOL, Interface, PCWSTR};

use crate::gpu::{Gpu, Texture};
use crate::windows_on_screen::Area;
use crate::{Doing, MS, Result};

/// A screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Display {
    /// Windows' name for it, which is what's remembered: `\\.\DISPLAY2`.
    pub id: String,
    /// Counting from 1, left to right as they stand.
    pub number: usize,
    pub width: i32,
    pub height: i32,
    pub left: i32,
    pub top: i32,
    /// How often it's drawn a second.
    pub rate: u32,
    pub main: bool,
}

impl Display {
    pub fn area(&self) -> Area {
        Area::sized(self.width, self.height).moved(self.left, self.top)
    }
}

const MAIN: u32 = 1;

fn monitors() -> Vec<(HMONITOR, Display)> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        // SAFETY: `out` is the list below, which outlives the walk; the rest asks about one
        // monitor into sized buffers.
        unsafe {
            let out = &mut *(out.0 as *mut Vec<(HMONITOR, Display)>);
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(m, (&mut info as *mut MONITORINFOEXW).cast()).as_bool() {
                let a = Area::from(info.monitorInfo.rcMonitor);
                let mut mode = DEVMODEW {
                    dmSize: size_of::<DEVMODEW>() as u16,
                    ..Default::default()
                };
                let known = EnumDisplaySettingsW(
                    PCWSTR(info.szDevice.as_ptr()),
                    ENUM_CURRENT_SETTINGS,
                    &mut mode,
                );
                let len = info
                    .szDevice
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(info.szDevice.len());
                out.push((
                    m,
                    Display {
                        id: String::from_utf16_lossy(&info.szDevice[..len]),
                        number: 0,
                        width: a.width(),
                        height: a.height(),
                        left: a.left,
                        top: a.top,
                        rate: if known.as_bool() {
                            mode.dmDisplayFrequency.max(1)
                        } else {
                            60
                        },
                        main: info.monitorInfo.dwFlags & MAIN != 0,
                    },
                ));
            }
        }
        true.into()
    }
    let mut out: Vec<(HMONITOR, Display)> = Vec::new();
    // SAFETY: the list outlives the walk.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out.sort_by_key(|(_, d)| (d.left, d.top));
    for (i, (_, d)) in out.iter_mut().enumerate() {
        d.number = i + 1;
    }
    out
}

/// Every display, left to right.
pub fn displays() -> Vec<Display> {
    monitors().into_iter().map(|(_, d)| d).collect()
}

/// The display with this id, or the main one when it isn't there.
fn monitor(id: &str) -> Option<(HMONITOR, Display)> {
    let mut all = monitors();
    let at = all
        .iter()
        .position(|(_, d)| d.id == id)
        .or_else(|| all.iter().position(|(_, d)| d.main))
        .unwrap_or(0);
    (at < all.len()).then(|| all.swap_remove(at))
}

/// A capture that's running: of a display or of one window.
pub struct Capture {
    item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
}

const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

impl Capture {
    fn start(gpu: &Gpu, item: GraphicsCaptureItem, cursor: bool) -> Result<Self> {
        let go = || -> windows::core::Result<Self> {
            let size = item.Size()?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&gpu.winrt, FORMAT, 2, size)?;
            let session = pool.CreateCaptureSession(&item)?;
            let _ = session.SetIsCursorCaptureEnabled(cursor);
            // Windows' yellow frame round what's captured. Older Windows 10 keeps it.
            let _ = session.SetIsBorderRequired(false);
            // Newer Windows gives no more than 60 a second unless asked.
            let _ = session.SetMinUpdateInterval(TimeSpan { Duration: MS });
            session.StartCapture()?;
            Ok(Self {
                item: item.clone(),
                pool,
                session,
                size,
            })
        };
        go().doing("capture the screen")
    }

    pub fn display(gpu: &Gpu, id: &str) -> Result<(Self, Display)> {
        let (m, d) =
            monitor(id).ok_or_else(|| crate::Error("There's no display to record.".into()))?;
        let item = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            // SAFETY: a monitor handle Windows just gave.
            .and_then(|f| unsafe { f.CreateForMonitor(m) })
            .doing("capture that display")?;
        Ok((Self::start(gpu, item, true)?, d))
    }

    pub fn window(gpu: &Gpu, hwnd: isize) -> Result<Self> {
        let item = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            // SAFETY: Windows checks the handle.
            .and_then(|f| unsafe { f.CreateForWindow(HWND(hwnd as *mut c_void)) })
            .doing("capture that window")?;
        Self::start(gpu, item, false)
    }

    /// The newest frame since the last time, copied into `keep`, and when it was drawn.
    pub fn newest(&mut self, gpu: &Gpu, keep: &mut Option<Texture>) -> Option<i64> {
        let mut newest = None;
        // The pool hands them out oldest first.
        while let Ok(f) = self.pool.TryGetNextFrame() {
            newest = Some(f);
        }
        let frame = newest?;
        let when = frame.SystemRelativeTime().ok()?.Duration;
        let size = frame.ContentSize().ok()?;
        let raw: ID3D11Texture2D = frame
            .Surface()
            .and_then(|s| s.cast::<IDirect3DDxgiInterfaceAccess>())
            // SAFETY: the surface lives as long as the frame, which is held here.
            .and_then(|a| unsafe { a.GetInterface() })
            .ok()?;
        let mut d = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a live texture.
        unsafe { raw.GetDesc(&mut d) };
        let (w, h) = (
            (size.Width.max(1) as u32).min(d.Width),
            (size.Height.max(1) as u32).min(d.Height),
        );
        if keep.as_ref().is_none_or(|t| (t.width, t.height) != (w, h)) {
            *keep = Some(gpu.texture(w, h).ok()?);
        }
        gpu.copy_part(&raw, keep.as_ref()?, w, h);
        let _ = frame.Close();
        if size.Width != self.size.Width || size.Height != self.size.Height {
            self.size = size;
            let _ = self.pool.Recreate(&gpu.winrt, FORMAT, 2, size);
        }
        Some(when)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
        let _ = &self.item;
    }
}
