use std::{
    error::Error,
    time::{Duration, Instant},
};
use windows::{
    core::{w, BOOL, PCWSTR},
    Win32::{
        Foundation::{
            CloseHandle, HANDLE, HWND, LPARAM, WAIT_ABANDONED, WAIT_FAILED, WAIT_OBJECT_0,
            WAIT_TIMEOUT,
        },
        System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
        UI::WindowsAndMessaging::{
            EnumWindows, FlashWindowEx, GetLastActivePopup, GetPropW, IsIconic, IsWindowVisible,
            RemovePropW, SetForegroundWindow, SetPropW, ShowWindowAsync, FLASHWINFO,
            FLASHW_TIMERNOFG, FLASHW_TRAY, SW_RESTORE,
        },
    },
};

const WINDOW_MARKER: windows::core::PCWSTR = w!("CashFlowRust.SingleInstance.Window");
const INSTANCE_NAME: windows::core::PCWSTR = w!("Local\\CashFlowRust.SingleInstance");

pub(crate) struct Instance {
    handle: HANDLE,
    owned: bool,
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            if self.owned {
                if let Err(err) = ReleaseMutex(self.handle) {
                    eprintln!("인스턴스 잠금 해제 실패: {err}");
                }
            }
            if let Err(err) = CloseHandle(self.handle) {
                eprintln!("인스턴스 잠금 핸들 닫기 실패: {err}");
            }
        }
    }
}

unsafe extern "system" fn find_window(hwnd: HWND, param: LPARAM) -> BOOL {
    if !GetPropW(hwnd, WINDOW_MARKER).is_invalid() {
        *(param.0 as *mut HWND) = hwnd;
    }
    BOOL(1)
}

pub(crate) fn mark_window(hwnd: HWND) -> Result<(), Box<dyn Error>> {
    unsafe { SetPropW(hwnd, WINDOW_MARKER, Some(HANDLE(hwnd.0)))? };
    Ok(())
}

pub(crate) fn unmark_window(hwnd: HWND) {
    unsafe {
        if !GetPropW(hwnd, WINDOW_MARKER).is_invalid() {
            if let Err(err) = RemovePropW(hwnd, WINDOW_MARKER) {
                eprintln!("인스턴스 창 표시 제거 실패: {err}");
            }
        }
    }
}

fn new_instance(name: PCWSTR) -> Result<Instance, Box<dyn Error>> {
    let handle = unsafe { CreateMutexW(None, false, name)? };
    Ok(Instance {
        handle,
        owned: false,
    })
}

fn try_acquire_named(name: PCWSTR) -> Result<Option<Instance>, Box<dyn Error>> {
    let mut instance = new_instance(name)?;
    match unsafe { WaitForSingleObject(instance.handle, 0) } {
        WAIT_OBJECT_0 | WAIT_ABANDONED => {
            instance.owned = true;
            Ok(Some(instance))
        }
        WAIT_TIMEOUT => Ok(None),
        WAIT_FAILED => Err(std::io::Error::last_os_error().into()),
        result => Err(format!("인스턴스 잠금 대기 실패: {result:?}").into()),
    }
}

#[allow(dead_code)]
pub(crate) fn try_acquire() -> Result<Option<Instance>, Box<dyn Error>> {
    try_acquire_named(INSTANCE_NAME)
}

pub(crate) fn acquire() -> Result<Option<Instance>, Box<dyn Error>> {
    let mut instance = new_instance(INSTANCE_NAME)?;
    let handle = instance.handle;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match unsafe { WaitForSingleObject(handle, 0) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => {
                instance.owned = true;
                return Ok(Some(instance));
            }
            WAIT_TIMEOUT => {}
            WAIT_FAILED => return Err(std::io::Error::last_os_error().into()),
            result => return Err(format!("인스턴스 잠금 대기 실패: {result:?}").into()),
        }

        let mut hwnd = HWND::default();
        unsafe { EnumWindows(Some(find_window), LPARAM(&mut hwnd as *mut HWND as isize))? };
        if !hwnd.is_invalid() {
            unsafe {
                if IsIconic(hwnd).as_bool() && !ShowWindowAsync(hwnd, SW_RESTORE).as_bool() {
                    return Err("실행 중인 창을 복원하지 못했습니다.".into());
                }
                let popup = GetLastActivePopup(hwnd);
                let target = if IsWindowVisible(popup).as_bool() {
                    popup
                } else {
                    hwnd
                };
                if !SetForegroundWindow(target).as_bool() {
                    eprintln!("Windows에서 포커스 전환을 막아 작업 표시줄로 알려.");
                    let flash = FLASHWINFO {
                        cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                        hwnd,
                        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
                        uCount: 0,
                        dwTimeout: 0,
                    };
                    // The return value reports the previous active state, not success.
                    let _ = FlashWindowEx(&flash);
                }
            }
            return Ok(None);
        }
        if Instant::now() >= deadline {
            return Err(
                "실행 중인 창을 찾지 못했습니다. 기존 프로그램의 시작 상태를 확인해야 합니다."
                    .into(),
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_lock_blocks_other_threads() {
        let name = w!("Local\\CashFlowRust.SingleInstance.Test");
        let lock = try_acquire_named(name).unwrap().unwrap();
        let blocked = std::thread::spawn(|| {
            try_acquire_named(w!("Local\\CashFlowRust.SingleInstance.Test"))
                .unwrap()
                .is_none()
        });
        assert!(blocked.join().unwrap());
        drop(lock);
        assert!(try_acquire_named(name).unwrap().is_some());
    }
}
