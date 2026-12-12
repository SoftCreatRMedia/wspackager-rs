//! Reveal a built archive without evaluating a command line or opening the file.
use ::windows::{
    Win32::{
        Foundation::HWND,
        System::Com::{
            CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance,
            CoInitializeEx, CoTaskMemFree, CoUninitialize, IServiceProvider,
        },
        UI::{
            Accessibility::{
                CUIAutomation, IUIAutomation, IUIAutomationSelectionItemPattern,
                TreeScope_Descendants, UIA_ControlTypePropertyId, UIA_SelectionItemPatternId,
                UIA_TabControlTypeId, UIA_TabItemControlTypeId,
            },
            Shell::{
                Common::ITEMIDLIST, IFolderView, ILFindLastID, ILIsEqual, IPersistFolder2,
                IShellBrowser, IShellWindows, SHOpenFolderAndSelectItems, SHParseDisplayName,
                SID_STopLevelBrowser, SVSI_DESELECTOTHERS, SVSI_ENSUREVISIBLE, SVSI_FOCUSED,
                SVSI_SELECT, ShellWindows,
            },
            WindowsAndMessaging::{
                GA_ROOT, GetAncestor, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
            },
        },
    },
    core::{HSTRING, Interface, Result},
};
use std::{path::Path, ptr};

struct Item(*mut ITEMIDLIST);

impl Item {
    fn parse(path: &Path) -> Result<Self> {
        let mut item = ptr::null_mut();
        // SAFETY: the string is NUL terminated and the output pointer is writable.
        unsafe { SHParseDisplayName(&HSTRING::from(path.as_os_str()), None, &mut item, 0, None)? };
        Ok(Self(item))
    }
}

impl Drop for Item {
    fn drop(&mut self) {
        // SAFETY: both SHParseDisplayName and GetCurFolder return owned task allocations.
        unsafe { CoTaskMemFree(Some(self.0.cast())) }
    }
}

// A Windows 11 folder view may be visible to the shell even when another
// tab is active. Search only the tab strip and match the full folder path.
fn activate_tab(window: HWND, parent: &Path) -> Result<()> {
    // SAFETY: the window belongs to the matched shell view, and the UI Automation
    // interfaces are confined to the COM apartment initialized by reveal().
    unsafe {
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let root = automation.ElementFromHandle(window)?;
        let strip = automation
            .CreatePropertyCondition(UIA_ControlTypePropertyId, &UIA_TabControlTypeId.0.into())?;
        let tabs = root.FindFirst(TreeScope_Descendants, &strip)?;
        let tab = automation.CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &UIA_TabItemControlTypeId.0.into(),
        )?;
        let items = tabs.FindAll(TreeScope_Descendants, &tab)?;
        let destination = parent.to_string_lossy();
        for index in 0..items.Length()? {
            let item = items.GetElement(index)?;
            if item
                .CurrentName()?
                .to_string()
                .eq_ignore_ascii_case(&destination)
            {
                let pattern: IUIAutomationSelectionItemPattern =
                    item.GetCurrentPatternAs(UIA_SelectionItemPatternId)?;
                if !pattern.CurrentIsSelected()?.as_bool() {
                    pattern.Select()?;
                }
                break;
            }
        }
        Ok(())
    }
}

fn select_in_window(
    windows: &IShellWindows,
    index: i32,
    parent: &Path,
    folder: &Item,
    file: &Item,
) -> Result<bool> {
    // SAFETY: the COM references and both absolute PIDLs remain live throughout.
    // The borrowed child PIDL is only used after matching its parent to the view.
    unsafe {
        let service: IServiceProvider = windows.Item(&index.into())?.cast()?;
        let browser: IShellBrowser = service.QueryService(&SID_STopLevelBrowser)?;
        let view = browser.QueryActiveShellView()?;
        let current: IPersistFolder2 = view.cast::<IFolderView>()?.GetFolder()?;
        let current = Item(current.GetCurFolder()?);
        if current.0.is_null() || !ILIsEqual(current.0, folder.0).as_bool() {
            return Ok(false);
        }

        let pane = view.GetWindow()?;
        let window = GetAncestor(pane, GA_ROOT);
        if window.is_invalid() {
            return Ok(false);
        }
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        // Older Explorer versions have no tab strip.
        let _ = activate_tab(window, parent);
        let flags = SVSI_SELECT.0 | SVSI_DESELECTOTHERS.0 | SVSI_ENSUREVISIBLE.0 | SVSI_FOCUSED.0;
        view.SelectItem(ILFindLastID(file.0), flags as u32)?;
        // Windows controls foreground permission. A denied request must not open a duplicate.
        let _ = SetForegroundWindow(window);
        Ok(true)
    }
}

fn select_existing(path: &Path, file: &Item) -> Result<bool> {
    let Some(parent) = path.parent() else {
        return Ok(false);
    };
    let folder = Item::parse(parent)?;
    // SAFETY: COM is initialized on the caller's thread, and the collection
    // and its items are released before CoUninitialize.
    let windows: IShellWindows =
        unsafe { CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)? };
    let count = unsafe { windows.Count()? };
    // A view may close while enumerating, or belong to a different shell extension.
    Ok((0..count).any(|i| select_in_window(&windows, i, parent, &folder, file).unwrap_or(false)))
}

pub fn reveal(path: &Path) -> Result<()> {
    // SAFETY: this is a dedicated activation process. Release all COM objects
    // before uninitializing the apartment, including on an error path.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let result = (|| {
        let file = Item::parse(path)?;
        if !select_existing(path, &file).unwrap_or(false) {
            // SAFETY: with zero children the shell expects the full file PIDL
            // and opens the containing folder with that single item selected.
            unsafe { SHOpenFolderAndSelectItems(file.0, None, 0)? };
        }
        Ok(())
    })();
    unsafe { CoUninitialize() };
    result
}
