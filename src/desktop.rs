#[cfg(windows)]
#[path = "desktop_windows.rs"]
mod desktop_windows;

#[cfg(windows)]
pub(crate) use desktop_windows::run;

#[cfg(not(windows))]
#[path = "desktop_unix.rs"]
mod desktop_unix;

#[cfg(not(windows))]
pub(crate) use desktop_unix::run;
