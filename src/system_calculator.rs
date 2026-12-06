use std::{io, process::Command};

#[cfg(windows)]
pub(crate) fn open() -> io::Result<()> {
    let root = std::env::var_os("SystemRoot")
        .ok_or_else(|| io::Error::other("Windows 시스템 경로를 찾을 수 없습니다."))?;
    Command::new(
        std::path::PathBuf::from(root)
            .join("System32")
            .join("calc.exe"),
    )
    .spawn()?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub(crate) fn open() -> io::Result<()> {
    let status = Command::new("open")
        .args(["-b", "com.apple.calculator"])
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "시스템 계산기 열기 실패: {status}"
        )));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(crate) fn open() -> io::Result<()> {
    open_first(&[
        "gnome-calculator",
        "kcalc",
        "mate-calc",
        "galculator",
        "xcalc",
    ])
}

#[cfg(target_os = "linux")]
fn open_first(commands: &[&str]) -> io::Result<()> {
    for command in commands {
        match Command::new(command).spawn() {
            Ok(_) => return Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "설치된 시스템 계산기를 찾을 수 없습니다.",
    ))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn tries_next_calculator_only_when_command_is_missing() {
        assert!(open_first(&["/nonexistent/cash-flow-calculator", "/bin/true"]).is_ok());
        assert_eq!(
            open_first(&["/nonexistent/cash-flow-calculator"])
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(
            open_first(&["/", "/bin/true"]).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }
}
