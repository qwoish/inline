//! A plain window of one colour with a moving bar, to try the recorder on. It
//! never takes the focus. Copies of this program under other names stand for other apps.
//!
//!     window <x> <y> <width> <height> <rrggbb> [moves]
//!
//! With `moves` it hides nothing itself but does everything a window can do: moves, grows,
//! goes to the taskbar and back, and closes.

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};

static COLOUR: AtomicU32 = AtomicU32::new(0);
static STEP: AtomicI32 = AtomicI32::new(0);

unsafe extern "system" fn proc(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    // SAFETY: a window procedure painting its own window.
    unsafe {
        match m {
            WM_PAINT => {
                let mut p = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut p);
                let mut r = RECT::default();
                let _ = GetClientRect(h, &mut r);
                let back = CreateSolidBrush(COLORREF(COLOUR.load(Ordering::Relaxed)));
                FillRect(dc, &r, back);
                let x = STEP.load(Ordering::Relaxed) * 6 % r.right.max(1);
                let bar = CreateSolidBrush(COLORREF(0));
                FillRect(
                    dc,
                    &RECT {
                        left: x,
                        right: x + 12,
                        ..r
                    },
                    bar,
                );
                let _ = DeleteObject(back.into());
                let _ = DeleteObject(bar.into());
                let _ = EndPaint(h, &p);
                LRESULT(0)
            }
            WM_TIMER => {
                STEP.fetch_add(1, Ordering::Relaxed);
                let _ = InvalidateRect(Some(h), None, false);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(h, m, a, b),
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let n = |i: usize| a[i].parse::<i32>().unwrap();
    let c = u32::from_str_radix(&a[4], 16).unwrap();
    // Windows keeps colours the other way round.
    COLOUR.store((c & 0xff) << 16 | c & 0xff00 | c >> 16, Ordering::Relaxed);
    let moves = a.len() > 5;
    // SAFETY: one window, its messages, and changes to it from this thread.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            lpszClassName: w!("InlineRecordProof"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let (x, y, cx, cy) = (n(0), n(1), n(2), n(3));
        let h = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            w!("InlineRecordProof"),
            if moves { w!("secret") } else { w!("behind") },
            WS_OVERLAPPEDWINDOW,
            x,
            y,
            cx,
            cy,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        SetTimer(Some(h), 1, 15, None);
        if !moves {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        let started = std::time::Instant::now();
        let mut done = 0;
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
            let ms = started.elapsed().as_millis() as i32;
            if !moves {
                continue;
            }
            let still = SWP_NOACTIVATE | SWP_NOZORDER;
            // Drag it about for a while.
            if (1800..2600).contains(&ms) {
                let by = (ms - 1800) / 8;
                let _ = SetWindowPos(h, None, x - by, y + by / 2, 0, 0, still | SWP_NOSIZE);
            }
            for (i, at) in [1000, 3000, 3700, 4600, 5400, 6200, 7000]
                .into_iter()
                .enumerate()
            {
                if ms >= at && done == i {
                    done = i + 1;
                    let _ = match i {
                        0 => ShowWindow(h, SW_SHOWNOACTIVATE),
                        1 => SetWindowPos(h, None, x - 60, y - 40, cx + 120, cy + 60, still)
                            .is_ok()
                            .into(),
                        2 => ShowWindow(h, SW_SHOWMINNOACTIVE),
                        3 => ShowWindow(h, SW_SHOWNOACTIVATE),
                        4 => SetWindowPos(
                            h,
                            FindWindowW(w!("InlineRecordProof"), w!("behind")).ok(),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                        )
                        .is_ok()
                        .into(),
                        5 => SetWindowPos(
                            h,
                            Some(HWND_TOPMOST),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                        )
                        .is_ok()
                        .into(),
                        _ => DestroyWindow(h).is_ok().into(),
                    };
                }
            }
        }
    }
}
