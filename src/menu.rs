use crate::single_instance;
use tao::{event_loop::EventLoopProxy, platform::windows::WindowExtWindows};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        UI::{
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::{
                AppendMenuW, CreateMenu, CreatePopupMenu, SetMenu, MF_POPUP, MF_SEPARATOR,
                MF_STRING, WM_COMMAND, WM_NCDESTROY,
            },
        },
    },
};

const MENU_LEDGER: usize = 1001;
const MENU_ACCOUNTS: usize = 1002;
const MENU_CARDS: usize = 1003;
const MENU_REPORT: usize = 1004;
const MENU_CATEGORIES: usize = 1005;
const MENU_ITEMS: usize = 1006;
const MENU_SAVE: usize = 1010;
pub(crate) const MENU_EXIT: usize = 1011;
const MENU_SEARCH: usize = 1012;
const MENU_YEAR_REPORT: usize = 1013;
const MENU_SETTINGS: usize = 1014;
pub(crate) const MENU_IMPORT: usize = 1015;
const MENU_ABOUT: usize = 1016;

pub(crate) fn menu_text(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(crate) fn install_application_menu(
    window: &tao::window::Window,
) -> Result<(), Box<dyn std::error::Error>> {
    unsafe {
        let menu = CreateMenu()?;
        let file = CreatePopupMenu()?;
        let settings = CreatePopupMenu()?;
        let file_text = menu_text("파일");
        let settings_text = menu_text("설정");
        let save_text = menu_text("저장 (F12)");
        let import_text = menu_text("예전 가계부 가져오기");
        let exit_text = menu_text("종료");
        let environment_text = menu_text("환경설정");
        let categories_text = menu_text("계정코드");
        let items_text = menu_text("템플릿관리");
        let about_text = menu_text("이것은");
        AppendMenuW(file, MF_STRING, MENU_SAVE, PCWSTR(save_text.as_ptr()))?;
        AppendMenuW(file, MF_STRING, MENU_IMPORT, PCWSTR(import_text.as_ptr()))?;
        AppendMenuW(file, MF_STRING, MENU_EXIT, PCWSTR(exit_text.as_ptr()))?;
        AppendMenuW(menu, MF_POPUP, file.0 as usize, PCWSTR(file_text.as_ptr()))?;
        let entries = [
            (MENU_LEDGER, "가계부 (F1)"),
            (MENU_SEARCH, "검색"),
            (MENU_ACCOUNTS, "통장 (F2)"),
            (MENU_CARDS, "카드 (F3)"),
            (MENU_REPORT, "월결산"),
            (MENU_YEAR_REPORT, "연결산"),
        ];
        for (id, label) in entries {
            let text = menu_text(label);
            AppendMenuW(menu, MF_STRING, id, PCWSTR(text.as_ptr()))?;
        }
        AppendMenuW(
            settings,
            MF_STRING,
            MENU_SETTINGS,
            PCWSTR(environment_text.as_ptr()),
        )?;
        AppendMenuW(
            settings,
            MF_STRING,
            MENU_CATEGORIES,
            PCWSTR(categories_text.as_ptr()),
        )?;
        AppendMenuW(settings, MF_STRING, MENU_ITEMS, PCWSTR(items_text.as_ptr()))?;
        AppendMenuW(settings, MF_SEPARATOR, 0, PCWSTR::null())?;
        AppendMenuW(settings, MF_STRING, MENU_ABOUT, PCWSTR(about_text.as_ptr()))?;
        AppendMenuW(
            menu,
            MF_POPUP,
            settings.0 as usize,
            PCWSTR(settings_text.as_ptr()),
        )?;
        SetMenu(HWND(window.hwnd() as *mut _), menu)?;
    }
    Ok(())
}

unsafe extern "system" fn menu_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _subclass_id: usize,
    data: usize,
) -> LRESULT {
    if message == WM_COMMAND && wparam.0 >> 16 == 0 && lparam.0 == 0 {
        let command = wparam.0 & 0xffff;
        if menu_script(command).is_some() || command == MENU_EXIT || command == MENU_IMPORT {
            let proxy = &*(data as *const EventLoopProxy<usize>);
            if let Err(err) = proxy.send_event(command) {
                eprintln!("메뉴 이벤트 전달 실패: {err}");
            }
            return LRESULT(0);
        }
    } else if message == WM_NCDESTROY {
        single_instance::unmark_window(hwnd);
        drop(Box::from_raw(data as *mut EventLoopProxy<usize>));
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

pub(crate) fn install_menu_handler(
    window: &tao::window::Window,
    proxy: EventLoopProxy<usize>,
) -> Result<(), Box<dyn std::error::Error>> {
    let proxy = Box::into_raw(Box::new(proxy));
    let installed = unsafe {
        SetWindowSubclass(
            HWND(window.hwnd() as *mut _),
            Some(menu_window_proc),
            1,
            proxy as usize,
        )
    };
    if !installed.as_bool() {
        unsafe { drop(Box::from_raw(proxy)) };
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

pub(crate) fn menu_script(command: usize) -> Option<&'static str> {
    match command {
        MENU_SAVE => Some("window.saveActiveInput?.()"),
        MENU_LEDGER => Some("go('ledger')"),
        MENU_SEARCH => Some("go('search')"),
        MENU_ACCOUNTS => Some("go('accounts')"),
        MENU_CARDS => Some("go('cards')"),
        MENU_REPORT => Some("go('report')"),
        MENU_YEAR_REPORT => Some("go('year')"),
        MENU_SETTINGS => Some("go('settings')"),
        MENU_CATEGORIES => Some("go('categories')"),
        MENU_ITEMS => Some("go('items')"),
        MENU_ABOUT => Some("window.openAbout?.()"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn about_menu_opens_modal_without_navigation() {
        assert_eq!(menu_script(MENU_ABOUT), Some("window.openAbout?.()"));
    }
}
