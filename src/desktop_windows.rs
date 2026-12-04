use crate::{
    menu::menu_text,
    storage::{backup_db, Db},
};
use std::{
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
};
use webview2_com::{
    CoTaskMemPWSTR,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2ScriptDialogOpeningEventArgs, COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT,
        COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD, COREWEBVIEW2_SCRIPT_DIALOG_KIND_CONFIRM,
    },
};
use windows::{
    core::{PCWSTR, PWSTR},
    Win32::{
        Foundation::HWND,
        UI::{
            Controls::Dialogs::{
                CommDlgExtendedError, GetSaveFileNameW, OFN_EXPLORER, OFN_NOCHANGEDIR,
                OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
            },
            WindowsAndMessaging::{
                MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONQUESTION, MB_OK, MB_YESNO,
            },
        },
    },
};

pub(super) fn choose_csv_path(hwnd: HWND) -> Result<Option<PathBuf>, String> {
    let mut filename = vec![0u16; 32768];
    let default = menu_text(&super::csv_default_filename(
        chrono::Local::now().naive_local(),
    ));
    filename[..default.len()].copy_from_slice(&default);
    let filter = menu_text("CSV 파일\0*.csv\0");
    let extension = menu_text("csv");
    let title = menu_text("검색 결과 CSV 저장");
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        nFilterIndex: 1,
        lpstrFile: PWSTR(filename.as_mut_ptr()),
        nMaxFile: filename.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        lpstrDefExt: PCWSTR(extension.as_ptr()),
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if !unsafe { GetSaveFileNameW(&mut dialog) }.as_bool() {
        let error = unsafe { CommDlgExtendedError() }.0;
        return if error == 0 {
            Ok(None)
        } else {
            Err(format!("저장 대화상자 오류: {error}"))
        };
    }
    let length = filename
        .iter()
        .position(|&value| value == 0)
        .ok_or("저장 경로가 올바르지 않습니다.")?;
    Ok(Some(PathBuf::from(std::ffi::OsString::from_wide(
        &filename[..length],
    ))))
}

pub(super) fn show_script_dialog(
    args: &ICoreWebView2ScriptDialogOpeningEventArgs,
    hwnd: HWND,
) -> windows::core::Result<()> {
    let mut kind = COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT;
    let mut message = PWSTR::null();
    unsafe {
        args.Kind(&mut kind)?;
        args.Message(&mut message)?;
        let message = CoTaskMemPWSTR::from(message);
        let text = if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD {
            menu_text("이 페이지를 떠나시겠습니까?")
        } else {
            menu_text(&message.to_string())
        };
        let (title, flags) = if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT {
            ("알림", MB_OK)
        } else if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_CONFIRM
            || kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD
        {
            ("확인", MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2)
        } else {
            let title = menu_text("대화상자 오류");
            let text = menu_text("입력 대화상자는 지원하지 않습니다.");
            MessageBoxW(
                hwnd,
                PCWSTR(text.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_OK | MB_ICONERROR,
            );
            return Ok(());
        };
        let title = menu_text(title);
        let result = MessageBoxW(hwnd, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), flags);
        if result.0 == 0 {
            return Err(windows::core::Error::from_win32());
        }
        if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT || result == IDYES {
            args.Accept()?;
        }
    }
    Ok(())
}

pub(super) fn confirm_exit(db: &Db, hwnd: HWND) -> bool {
    match super::should_confirm_exit(db) {
        Ok(false) => return true,
        Ok(true) => {}
        Err(err) => {
            let text = menu_text(&format!("종료 확인 설정을 읽지 못했습니다: {err}"));
            let title = menu_text("종료 오류");
            unsafe {
                MessageBoxW(
                    hwnd,
                    PCWSTR(text.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    MB_ICONERROR | MB_OK,
                );
            }
            return false;
        }
    }
    let text = menu_text("종료할까요?");
    let title = menu_text("종료 확인");
    unsafe {
        MessageBoxW(
            hwnd,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) == IDYES
    }
}

pub(super) fn backup_on_exit(db: &Db, directory: &Path, hwnd: HWND) -> bool {
    let result = db
        .lock()
        .map_err(|_| "데이터베이스 잠금에 실패했습니다.".to_owned())
        .and_then(|db| backup_db(&db, directory).map_err(|err| err.to_string()));
    if let Err(err) = result {
        let text = menu_text(&format!(
            "백업에 실패했습니다: {}\n{err}\n원본 데이터는 그대로 저장되어 있습니다.\n백업 없이 종료하시겠습니까?",
            directory.display()
        ));
        let title = menu_text("백업 오류");
        return unsafe {
            MessageBoxW(
                hwnd,
                PCWSTR(text.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_YESNO | MB_ICONERROR,
            ) == IDYES
        };
    }
    true
}
