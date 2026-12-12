use std::{
    cell::Cell,
    env, fs, io,
    path::PathBuf,
    process::Command,
    ptr::{null, null_mut},
    thread,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::*, Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
};
use winreg::HKCU;

#[path = "../../../src/windows/system.rs"]
mod system;
#[path = "../../../src/update_state.rs"]
mod update_state;

#[cfg(target_arch = "x86_64")]
const MSI: &[u8] = include_bytes!("../../../dist/wspackager-win32-x64.msi");
#[cfg(target_arch = "aarch64")]
const MSI: &[u8] = include_bytes!("../../../dist/wspackager-win32-arm64.msi");
const LICENSE: &str = include_str!("../../../LICENSE");
const FINISHED: u32 = WM_APP + 1;
const FEATURES: [(i32, &str); 3] = [(110, "Menus"), (112, "Path"), (114, "Updates")];

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Options,
    License,
    Installing,
    Finished(i32),
}

thread_local! {
    static PAGE: Cell<Page> = const { Cell::new(Page::Options) };
}

fn install_path() -> Option<PathBuf> {
    let key = HKCU.open_subkey(r"Software\SoftCreatR\wspackager").ok()?;
    key.get_value::<String, _>("Location")
        .ok()
        .map(PathBuf::from)
}

fn install(choices: [bool; 3]) -> io::Result<i32> {
    let dir = tempfile::tempdir()?;
    let package = dir.path().join("wspackager.msi");
    fs::write(&package, MSI)?;
    let mut add = vec!["Core"];
    let mut remove = Vec::new();
    for ((_, name), enabled) in FEATURES.into_iter().zip(choices) {
        if enabled {
            add.push(name)
        } else {
            remove.push(name)
        }
    }
    let mut cmd = Command::new(system::system32()?.join("msiexec.exe"));
    cmd.arg("/i")
        .arg(&package)
        .args(["/qn", "/norestart"])
        .arg(format!("ADDLOCAL={}", add.join(",")));
    if !remove.is_empty() {
        cmd.arg(format!("REMOVE={}", remove.join(",")));
    }
    let log = tempfile::Builder::new()
        .prefix("wspackager-setup-")
        .suffix(".log")
        .tempfile()?
        .into_temp_path();
    let code = cmd.arg("/l*v").arg(&log).status()?.code().unwrap_or(1);
    if !matches!(code, 0 | 3010) {
        let path = log.keep().map_err(io::Error::other)?;
        return Err(io::Error::other(format!(
            "Windows Installer reported error {code}.\r\n\r\nSetup log\r\n{}",
            path.display()
        )));
    }
    // Clear stale CLI overrides if this installation changes the user's choice.
    if let Some(path) = install_path() {
        let state = update_state::state_path(&path.join("wspackager.exe"))?;
        let stale = if choices[2] {
            state.with_extension("off")
        } else {
            state
        };
        if let Err(e) = fs::remove_file(stale)
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(e);
        }
    }
    Ok(code)
}

pub fn run() -> i32 {
    // All window handles belong to this dialog on the UI thread. The dialog
    // stays alive while msiexec runs, until the worker posts FINISHED.
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES,
        });
        let result = DialogBoxParamW(
            GetModuleHandleW(null()),
            100 as _,
            null_mut(),
            Some(dialog),
            0,
        );
        if result == -1 {
            let error = wide(&format!(
                "Could not open setup. {}",
                io::Error::last_os_error()
            ));
            MessageBoxW(
                null_mut(),
                error.as_ptr(),
                wide("WoltLab Suite Packager").as_ptr(),
                MB_ICONERROR,
            );
        }
        result as i32
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[derive(Clone, Copy)]
struct Window(HWND);

impl Window {
    fn text(self, id: i32, text: &str) {
        unsafe {
            SetDlgItemTextW(self.0, id, wide(text).as_ptr());
        }
    }

    fn show(self, id: i32, visible: bool) {
        unsafe {
            ShowWindow(
                GetDlgItem(self.0, id),
                if visible { SW_SHOW } else { SW_HIDE },
            );
        }
    }

    fn font(self, ids: &[i32], scale: i32) {
        unsafe {
            let mut font = LOGFONTW::default();
            let original = SendMessageW(self.0, WM_GETFONT, 0, 0);
            GetObjectW(
                original as _,
                size_of::<LOGFONTW>() as i32,
                (&mut font as *mut LOGFONTW).cast(),
            );
            font.lfWeight = 600;
            font.lfHeight = font.lfHeight * scale / 100;
            let handle = CreateFontIndirectW(&font);
            for &id in ids {
                SendDlgItemMessageW(self.0, id, WM_SETFONT, handle as _, 0);
            }
        }
    }

    fn init(self) {
        let key = HKCU.open_subkey(r"Software\SoftCreatR\wspackager").ok();
        let location = install_path();
        let installed = location.is_some();
        let path = location.unwrap_or_else(|| {
            PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_default())
                .join(r"Programs\wspackager")
        });
        let menus = HKCU
            .open_subkey(r"Software\Classes\Directory\shell\SoftCreatR.wspackager")
            .is_ok();
        let enabled = |name| key.as_ref().and_then(|k| k.get_value::<u32, _>(name).ok()) == Some(1);
        let automatic = update_state::state_path(&path.join("wspackager.exe"))
            .map(|state| {
                state.is_file() || (enabled("AutoUpdate") && !state.with_extension("off").is_file())
            })
            .unwrap_or_else(|_| enabled("AutoUpdate"));
        let defaults = [
            !installed || menus,
            !installed || enabled("UserPath"),
            automatic,
        ];
        unsafe {
            let icon = LoadIconW(GetModuleHandleW(null()), 1 as _);
            SendMessageW(self.0, WM_SETICON, ICON_BIG as _, icon as _);
            for ((id, _), checked) in FEATURES.into_iter().zip(defaults) {
                CheckDlgButton(self.0, id, u32::from(checked));
            }
        }
        self.font(&[103], 195);
        self.font(&[102, 110, 112, 114, IDOK], 105);
        let arch = if cfg!(target_arch = "aarch64") {
            "ARM64"
        } else {
            "x64"
        };
        self.text(
            102,
            &format!(
                "WINDOWS   /   {arch}     \u{00b7}     v{}",
                env!("CARGO_PKG_VERSION")
            ),
        );
        self.text(116, &path.to_string_lossy());
        self.text(
            120,
            &LICENSE
                .trim()
                .split("\n\n")
                .map(|part| part.replace('\n', " "))
                .collect::<Vec<_>>()
                .join("\r\n\r\n"),
        );
        if installed {
            self.text(104, "Update your installation and review your preferences.");
            self.text(IDOK, "Update");
        }
    }

    fn page(self, page: Page) {
        PAGE.set(page);
        for id in 110..=117 {
            self.show(id, page == Page::Options);
        }
        self.show(IDCANCEL, page == Page::Options);
        self.show(104, page != Page::License);
        self.show(120, page == Page::License);
        self.show(122, page == Page::Installing);
        self.show(IDOK, page != Page::Installing);
        match page {
            Page::Options => {
                self.text(103, "WoltLab Suite Packager");
                self.text(
                    IDOK,
                    if HKCU.open_subkey(r"Software\SoftCreatR\wspackager").is_ok() {
                        "Update"
                    } else {
                        "Install"
                    },
                );
            }
            Page::License => {
                self.text(103, "MIT License");
                self.text(IDOK, "Back");
            }
            Page::Installing => {
                self.text(103, "Installing\u{2026}");
                self.text(104, "Windows Installer is applying your preferences.");
                unsafe {
                    SendDlgItemMessageW(self.0, 122, PBM_SETMARQUEE, 1, 25);
                }
            }
            Page::Finished(code) => {
                let success = matches!(code, 0 | 3010);
                self.text(
                    103,
                    if success {
                        "Ready to build"
                    } else {
                        "Setup failed"
                    },
                );
                self.text(
                    104,
                    match code {
                        0 => "WoltLab Suite Packager is installed for your account.",
                        3010 => "Restart Windows to finish installing the packager.",
                        _ => "Windows could not complete the installation.",
                    },
                );
                self.text(IDOK, if success { "Finish" } else { "Close" });
                self.show(121, true);
            }
        }
        if page != Page::Installing {
            unsafe {
                SetFocus(GetDlgItem(self.0, IDOK));
            }
        }
    }

    fn start(self) {
        let choices =
            FEATURES.map(|(id, _)| unsafe { IsDlgButtonChecked(self.0, id) == BST_CHECKED });
        self.page(Page::Installing);
        let handle = self.0 as usize;
        let worker = thread::spawn(move || {
            let result = install(choices);
            unsafe {
                PostMessageW(handle as HWND, FINISHED, 0, 0);
            }
            result
        });
        WORKER.set(Some(worker));
    }

    fn finish(self) {
        let Some(worker) = WORKER.take() else { return };
        let result = worker
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("Setup was interrupted.")));
        let (code, message) = match result {
            Ok(code) => {
                let mut next = Vec::new();
                if unsafe { IsDlgButtonChecked(self.0, 110) } == BST_CHECKED {
                    next.push("Right-click a plugin folder in File Explorer and choose Build WoltLab package.");
                }
                if unsafe { IsDlgButtonChecked(self.0, 112) } == BST_CHECKED {
                    next.push("Open a new terminal in a folder containing package.xml and run wspackager.");
                }
                if next.is_empty() {
                    next.push("Run wspackager.exe with --help to see the available options.");
                }
                (code, next.join("\r\n\r\n"))
            }
            Err(err) => (1, err.to_string()),
        };
        self.text(121, &message);
        self.page(Page::Finished(code));
    }
}

thread_local! {
    static WORKER: Cell<Option<thread::JoinHandle<io::Result<i32>>>> = const { Cell::new(None) };
}

unsafe extern "system" fn dialog(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    let window = Window(hwnd);
    let page = PAGE.get();
    // Windows supplies the documented message-specific handles and structures.
    unsafe {
        match msg {
            WM_INITDIALOG => window.init(),
            WM_COMMAND if (wp & 0xffff) as i32 == IDOK => match page {
                Page::Options => window.start(),
                Page::License => window.page(Page::Options),
                Page::Installing => (),
                Page::Finished(code) => {
                    EndDialog(hwnd, code as _);
                }
            },
            WM_COMMAND if (wp & 0xffff) as i32 == 117 && page == Page::Options => {
                window.page(Page::License)
            }
            WM_COMMAND if (wp & 0xffff) as i32 == IDCANCEL => match page {
                Page::Installing => (),
                Page::License => window.page(Page::Options),
                Page::Finished(code) => {
                    EndDialog(hwnd, code as _);
                }
                Page::Options => {
                    EndDialog(hwnd, 1602);
                }
            },
            FINISHED => window.finish(),
            WM_CTLCOLORDLG | WM_CTLCOLORBTN => return GetStockObject(WHITE_BRUSH) as _,
            WM_CTLCOLORSTATIC => {
                SetTextColor(
                    wp as _,
                    match GetDlgCtrlID(lp as _) {
                        102 => 0x706900,
                        103 => 0x362410,
                        _ => 0x665747,
                    },
                );
                SetBkColor(wp as _, 0xffffff);
                return GetStockObject(WHITE_BRUSH) as _;
            }
            WM_DRAWITEM if wp == 101 => panel(&*(lp as *const DRAWITEMSTRUCT)),
            WM_NOTIFY => {
                let info = &*(lp as *const NMHDR);
                if info.idFrom != IDOK as usize || info.code != NM_CUSTOMDRAW {
                    return 0;
                }
                let draw = &*(lp as *const NMCUSTOMDRAW);
                if draw.dwDrawStage != CDDS_PREPAINT {
                    return 0;
                }
                primary(draw);
                SetWindowLongPtrW(hwnd, DWLP_MSGRESULT as _, CDRF_SKIPDEFAULT as _);
            }
            WM_DESTROY => {
                for id in [102, 103] {
                    DeleteObject(SendDlgItemMessageW(hwnd, id, WM_GETFONT, 0, 0) as _);
                }
            }
            _ => return 0,
        }
    }
    1
}

fn panel(item: &DRAWITEMSTRUCT) {
    unsafe {
        let img = LoadBitmapW(GetModuleHandleW(null()), 2 as _);
        let source = CreateCompatibleDC(item.hDC);
        let old = SelectObject(source, img);
        let r = item.rcItem;
        SetStretchBltMode(item.hDC, HALFTONE);
        StretchBlt(
            item.hDC, 0, 0, r.right, r.bottom, source, 0, 0, 512, 1024, SRCCOPY,
        );
        SelectObject(source, old);
        DeleteDC(source);
        DeleteObject(img);
    }
}

fn primary(draw: &NMCUSTOMDRAW) {
    let color = match draw.uItemState {
        state if state & CDIS_SELECTED != 0 => 0x544500,
        state if state & CDIS_HOT != 0 => 0x685800,
        _ => 0x7d7000,
    };
    unsafe {
        let dc = draw.hdc;
        let saved = SaveDC(dc);
        let mut r = draw.rc;
        FillRect(dc, &r, GetStockObject(WHITE_BRUSH) as _);
        SelectObject(dc, GetStockObject(DC_BRUSH));
        SelectObject(dc, GetStockObject(NULL_PEN));
        SetDCBrushColor(dc, color);
        let radius = r.bottom / 3;
        RoundRect(dc, r.left, r.top, r.right, r.bottom, radius, radius);
        let mut label = [0; 32];
        let length = GetWindowTextW(draw.hdr.hwndFrom, label.as_mut_ptr(), label.len() as i32);
        SelectObject(dc, SendMessageW(draw.hdr.hwndFrom, WM_GETFONT, 0, 0) as _);
        SetTextColor(dc, 0xffffff);
        SetBkMode(dc, TRANSPARENT as _);
        DrawTextW(
            dc,
            label.as_ptr(),
            length,
            &mut r,
            DT_SINGLELINE | DT_CENTER | DT_VCENTER,
        );
        if draw.uItemState & CDIS_FOCUS != 0 {
            InflateRect(&mut r, -4, -4);
            DrawFocusRect(dc, &r);
        }
        RestoreDC(dc, saved);
    }
}
