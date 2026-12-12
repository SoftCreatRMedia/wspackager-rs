//! Fonts are private to the wizard process. The dialog template still uses
//! Windows dialog units so the standard controls retain their native sizing.
use std::{cell::Cell, ptr::null};
use windows_sys::Win32::{
    Foundation::{HANDLE, HWND},
    Graphics::Gdi::*,
    UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{SendDlgItemMessageW, WM_SETFONT},
    },
};

const REGULAR: &[u8] = include_bytes!("../../../assets/geist/Geist-Regular.ttf");
const SEMIBOLD: &[u8] = include_bytes!("../../../assets/geist/Geist-SemiBold.ttf");

pub struct PrivateFonts([HANDLE; 2]);

impl PrivateFonts {
    pub fn load() -> Self {
        Self([REGULAR, SEMIBOLD].map(|data| {
            let mut count = 0;
            // Windows copies the font and writes the number of loaded faces.
            unsafe {
                AddFontMemResourceEx(
                    data.as_ptr().cast(),
                    data.len() as u32,
                    null(),
                    &raw mut count,
                )
            }
        }))
    }
}

impl Drop for PrivateFonts {
    fn drop(&mut self) {
        for handle in self.0 {
            if !handle.is_null() {
                unsafe {
                    RemoveFontMemResourceEx(handle);
                }
            }
        }
    }
}

thread_local! {
    static FONTS: Cell<[HFONT; 5]> = const { Cell::new([std::ptr::null_mut(); 5]) };
}

fn replace(next: [HFONT; 5]) {
    for old in FONTS.replace(next) {
        if !old.is_null() {
            unsafe {
                DeleteObject(old);
            }
        }
    }
}

pub fn clear() {
    replace([std::ptr::null_mut(); 5]);
}

pub fn apply(hwnd: HWND) {
    // All sizes are logical pixels at 96 DPI. Recreate these after Windows
    // relayouts the dialog when it changes monitors.
    let dpi = unsafe { GetDpiForWindow(hwnd) } as i32;
    let set = |ids: &[i32], size: i32, bold: bool| {
        let mut font = LOGFONTW {
            lfHeight: -(size * dpi + 48) / 96,
            lfCharSet: DEFAULT_CHARSET,
            lfQuality: CLEARTYPE_QUALITY,
            lfWeight: if bold { 600 } else { 400 },
            ..Default::default()
        };
        let face = if bold { "Geist SemiBold" } else { "Geist" };
        for (dst, src) in font.lfFaceName.iter_mut().zip(face.encode_utf16()) {
            *dst = src;
        }
        let handle = unsafe { CreateFontIndirectW(&font) };
        for &id in ids {
            unsafe {
                SendDlgItemMessageW(hwnd, id, WM_SETFONT, handle as _, 1);
            }
        }
        handle
    };
    replace([
        set(&[103], 27, true),
        set(&[110, 112, 114], 16, true),
        set(&[102, 1], 14, true),
        set(&[104, 111, 113, 115, 120, 121], 15, false),
        set(&[116, 117, 2], 14, false),
    ]);
}
