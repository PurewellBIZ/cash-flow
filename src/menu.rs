use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use std::sync::Arc;
#[cfg(target_os = "linux")]
use tao::platform::unix::WindowExtUnix;
#[cfg(windows)]
use tao::platform::windows::WindowExtWindows;
use tao::{event_loop::EventLoopProxy, window::Window};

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
const MENU_ABOUT: usize = 1016;
const MENU_DASHBOARD: usize = 1017;
const MENU_BACKUPS: usize = 1018;
const MENU_RECURRING: usize = 1019;
const MENU_BUDGETS: usize = 1020;
const MENU_CALENDAR: usize = 1021;
const MENU_EXPORT: usize = 1022;

#[cfg(windows)]
pub(crate) fn menu_text(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(not(windows))]
pub(crate) fn menu_text(value: &str) -> String {
    value.to_owned()
}

fn item(command: usize, label: &str) -> MenuItem {
    MenuItem::with_id(command.to_string(), label, true, None)
}

pub(crate) fn install_application_menu(
    window: &Window,
    proxy: EventLoopProxy<usize>,
) -> Result<Menu, Box<dyn std::error::Error>> {
    let menu = application_menu()?;
    #[cfg(windows)]
    unsafe {
        menu.init_for_hwnd(window.hwnd() as isize)?;
        let hwnd = windows::Win32::Foundation::HWND(window.hwnd() as *mut _);
        if windows::Win32::UI::WindowsAndMessaging::GetMenu(hwnd).is_invalid() {
            return Err("네이티브 메뉴를 창에 연결하지 못했습니다.".into());
        }
    }
    #[cfg(target_os = "linux")]
    menu.init_for_gtk_window(window.gtk_window(), window.default_vbox())?;
    #[cfg(target_os = "macos")]
    {
        let _ = window;
        menu.init_for_nsapp();
    }

    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        if let Ok(command) = event.id.0.parse::<usize>() {
            if menu_script(command).is_none() && command != MENU_EXIT {
                eprintln!("알 수 없는 메뉴 명령: {command}");
                return;
            }
            if let Err(err) = proxy.send_event(command) {
                eprintln!("메뉴 이벤트 전달 실패: {err}");
            }
        } else {
            eprintln!("잘못된 메뉴 명령: {}", event.id.0);
        }
    })));
    Ok(menu)
}

fn application_menu() -> Result<Menu, muda::Error> {
    let menu = Menu::new();
    #[cfg(target_os = "macos")]
    {
        let app = Submenu::new("Cash Flow", true);
        app.append_items(&[
            &item(MENU_ABOUT, "이것은"),
            &PredefinedMenuItem::separator(),
            &item(MENU_EXIT, "종료"),
        ])?;
        menu.append(&app)?;
    }
    let file = Submenu::new("파일", true);
    file.append_items(&[
        &item(MENU_SAVE, "저장 (F12)"),
        &PredefinedMenuItem::separator(),
        &item(MENU_EXPORT, "내보내기"),
        &item(MENU_EXIT, "종료"),
    ])?;
    let assets = Submenu::new("자산관리", true);
    assets.append_items(&[
        &item(MENU_DASHBOARD, "요약"),
        &PredefinedMenuItem::separator(),
        &item(MENU_CALENDAR, "달력"),
        &item(MENU_LEDGER, "가계부 (F1)"),
        &item(MENU_ACCOUNTS, "통장 (F2)"),
        &item(MENU_CARDS, "카드 (F3)"),
        &PredefinedMenuItem::separator(),
        &item(MENU_SEARCH, "검색"),
        &item(MENU_RECURRING, "고정 거래"),
    ])?;
    let reports = Submenu::new("결산", true);
    reports.append_items(&[
        &item(MENU_REPORT, "월결산"),
        &item(MENU_YEAR_REPORT, "연결산"),
        &PredefinedMenuItem::separator(),
        &item(MENU_BUDGETS, "예산 설정"),
    ])?;
    let settings = Submenu::new("설정", true);
    settings.append_items(&[
        &item(MENU_SETTINGS, "환경설정"),
        &item(MENU_CATEGORIES, "계정과목 관리"),
        &item(MENU_ITEMS, "템플릿관리"),
        &item(MENU_BACKUPS, "백업관리"),
        &PredefinedMenuItem::separator(),
        &item(MENU_ABOUT, "이것은"),
    ])?;
    menu.append_items(&[&file, &assets, &reports, &settings])?;
    Ok(menu)
}

pub(crate) fn menu_script(command: usize) -> Option<&'static str> {
    match command {
        MENU_SAVE => Some("window.saveActiveInput?.()"),
        MENU_EXPORT => Some("go('export')"),
        MENU_DASHBOARD => Some("go('dashboard')"),
        MENU_CALENDAR => Some("go('calendar')"),
        MENU_LEDGER => Some("go('ledger')"),
        MENU_SEARCH => Some("go('search')"),
        MENU_RECURRING => Some("go('recurring')"),
        MENU_ACCOUNTS => Some("go('accounts')"),
        MENU_CARDS => Some("go('cards')"),
        MENU_REPORT => Some("go('report')"),
        MENU_YEAR_REPORT => Some("go('year')"),
        MENU_BUDGETS => Some("go('budgets')"),
        MENU_SETTINGS => Some("go('settings')"),
        MENU_BACKUPS => Some("go('backups')"),
        MENU_CATEGORIES => Some("go('categories')"),
        MENU_ITEMS => Some("go('items')"),
        MENU_ABOUT => Some("window.openAbout?.()"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[cfg(windows)]
    static NATIVE_MENU_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    #[cfg(windows)]
    fn menus_group_navigation_and_dispatch_all_commands() {
        let _guard = NATIVE_MENU_TEST_LOCK.lock().unwrap();
        let menu = application_menu().unwrap();
        let groups = menu.items();
        let groups: Vec<_> = groups
            .iter()
            .map(|entry| entry.as_submenu().unwrap())
            .collect();
        assert_eq!(groups.len(), 4);
        let assets = groups[1].items();
        assert_eq!(assets.len(), 9);
        let file = groups[0].items();
        assert_eq!(file.len(), 4);
        assert!(file[1].as_predefined_menuitem().is_some());
        assert_eq!(
            file[2].as_menuitem().unwrap().id().0,
            MENU_EXPORT.to_string()
        );
        assert_eq!(menu_script(MENU_EXPORT), Some("go('export')"));
        assert_eq!(menu_script(MENU_DASHBOARD), Some("go('dashboard')"));
        assert!(assets[1].as_predefined_menuitem().is_some());
        assert!(assets[6].as_predefined_menuitem().is_some());
        for (index, command) in [
            (0, MENU_DASHBOARD),
            (2, MENU_CALENDAR),
            (3, MENU_LEDGER),
            (4, MENU_ACCOUNTS),
            (5, MENU_CARDS),
            (7, MENU_SEARCH),
            (8, MENU_RECURRING),
        ] {
            assert_eq!(
                assets[index].as_menuitem().unwrap().id().0,
                command.to_string()
            );
        }
        assert_eq!(menu_script(MENU_CALENDAR), Some("go('calendar')"));
        assert_eq!(menu_script(MENU_RECURRING), Some("go('recurring')"));
        let reports = groups[2].items();
        assert_eq!(reports.len(), 4);
        assert_eq!(
            reports[0].as_menuitem().unwrap().id().0,
            MENU_REPORT.to_string()
        );
        assert_eq!(
            reports[1].as_menuitem().unwrap().id().0,
            MENU_YEAR_REPORT.to_string()
        );
        assert!(reports[2].as_predefined_menuitem().is_some());
        assert_eq!(
            reports[3].as_menuitem().unwrap().id().0,
            MENU_BUDGETS.to_string()
        );
        assert_eq!(menu_script(MENU_BUDGETS), Some("go('budgets')"));
        let settings = groups[3].items();
        assert_eq!(settings.len(), 6);
        assert!(settings[4].as_predefined_menuitem().is_some());
        for group in groups {
            for entry in group.items() {
                if let Some(item) = entry.as_menuitem() {
                    let command = item.id().0.parse::<usize>().unwrap();
                    assert!(command == MENU_EXIT || menu_script(command).is_some());
                }
            }
        }
    }

    #[test]
    #[cfg(windows)]
    fn native_menu_selection_emits_the_command() {
        let _guard = NATIVE_MENU_TEST_LOCK.lock().unwrap();
        use windows::{
            core::w,
            Win32::{
                Foundation::{LPARAM, WPARAM},
                UI::WindowsAndMessaging::{
                    CreateWindowExW, DestroyWindow, GetMenu, GetMenuItemID, GetMenuStringW,
                    GetSubMenu, SendMessageW, MF_BYPOSITION, WINDOW_EX_STYLE, WINDOW_STYLE,
                    WM_COMMAND,
                },
            },
        };

        unsafe {
            let window = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!(""),
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let menu = application_menu().unwrap();
            menu.init_for_hwnd(window.0 as isize).unwrap();
            let mut label = [0u16; 16];
            let length = GetMenuStringW(
                GetSubMenu(GetMenu(window), 1),
                0,
                Some(&mut label),
                MF_BYPOSITION,
            );
            assert_eq!(
                String::from_utf16(&label[..length as usize]).unwrap(),
                "요약"
            );
            for (group, index, command) in [
                (0, 0, MENU_SAVE),
                (0, 2, MENU_EXPORT),
                (0, 3, MENU_EXIT),
                (1, 0, MENU_DASHBOARD),
                (1, 2, MENU_CALENDAR),
                (1, 3, MENU_LEDGER),
                (1, 4, MENU_ACCOUNTS),
                (1, 5, MENU_CARDS),
                (1, 7, MENU_SEARCH),
                (1, 8, MENU_RECURRING),
                (2, 0, MENU_REPORT),
                (2, 1, MENU_YEAR_REPORT),
                (2, 3, MENU_BUDGETS),
                (3, 0, MENU_SETTINGS),
                (3, 1, MENU_CATEGORIES),
                (3, 2, MENU_ITEMS),
                (3, 3, MENU_BACKUPS),
                (3, 5, MENU_ABOUT),
            ] {
                let submenu = GetSubMenu(GetMenu(window), group);
                let id = GetMenuItemID(submenu, index);
                assert_ne!(id, u32::MAX);
                SendMessageW(
                    window,
                    WM_COMMAND,
                    Some(WPARAM(id as usize)),
                    Some(LPARAM(0)),
                );
                let event = MenuEvent::receiver().try_recv().unwrap();
                assert_eq!(event.id.0, command.to_string());
            }
            menu.remove_for_hwnd(window.0 as isize).unwrap();
            DestroyWindow(window).unwrap();
        }
    }

    #[test]
    fn about_menu_opens_modal_without_navigation() {
        assert_eq!(menu_script(MENU_ABOUT), Some("window.openAbout?.()"));
    }
}
