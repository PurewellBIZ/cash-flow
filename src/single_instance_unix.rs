use std::{
    error::Error,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::{
        fs::{DirBuilderExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(30);
const INTERVAL: Duration = Duration::from_millis(50);

pub(crate) struct Instance {
    _lock: File,
    socket: PathBuf,
    listener: Option<UnixListener>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            if thread.join().is_err() {
                eprintln!("인스턴스 활성화 스레드 종료 실패");
            }
        }
        self.listener.take();
        if let Err(err) = fs::remove_file(&self.socket) {
            if err.kind() != std::io::ErrorKind::NotFound {
                eprintln!("인스턴스 소켓 삭제 실패: {err}");
            }
        }
    }
}

impl Instance {
    pub(crate) fn start_activation<F>(&mut self, activate: F) -> Result<(), Box<dyn Error>>
    where
        F: Fn() -> Result<(), String> + Send + 'static,
    {
        let listener = self
            .listener
            .take()
            .ok_or("인스턴스 활성화가 이미 시작되었습니다.")?;
        listener.set_nonblocking(true)?;
        let stop = Arc::clone(&self.stop);
        self.thread = Some(
            thread::Builder::new()
                .name("instance-activation".into())
                .spawn(move || {
                    while !stop.load(Ordering::Acquire) {
                        match listener.accept() {
                            Ok((mut stream, _)) => {
                                if let Err(err) = activate() {
                                    eprintln!("실행 중인 창 활성화 요청 실패: {err}");
                                } else if let Err(err) = stream.write_all(b"1") {
                                    eprintln!("인스턴스 활성화 응답 실패: {err}");
                                }
                            }
                            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                                thread::sleep(INTERVAL)
                            }
                            Err(err) => {
                                eprintln!("인스턴스 활성화 수신 실패: {err}");
                                break;
                            }
                        }
                    }
                })?,
        );
        Ok(())
    }
}

pub(crate) fn acquire() -> Result<Option<Instance>, Box<dyn Error>> {
    let local = dirs::data_local_dir().ok_or("로컬 데이터 폴더를 찾을 수 없습니다.")?;
    acquire_in(&local.join("cash-flow").join("instance"))
}

fn acquire_in(directory: &Path) -> Result<Option<Instance>, Box<dyn Error>> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory)?;
    let metadata = fs::symlink_metadata(directory)?;
    if !metadata.file_type().is_dir() || metadata.permissions().mode() & 0o077 != 0 {
        return Err(format!(
            "인스턴스 폴더의 권한이 안전하지 않습니다: {}",
            directory.display()
        )
        .into());
    }
    let socket = directory.join("activation.sock");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .open(directory.join("instance.lock"))?;
    let deadline = Instant::now() + WAIT;
    loop {
        match lock.try_lock() {
            Ok(()) => {
                match fs::remove_file(&socket) {
                    Ok(()) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => return Err(err.into()),
                }
                let listener = UnixListener::bind(&socket)?;
                return Ok(Some(Instance {
                    _lock: lock,
                    socket,
                    listener: Some(listener),
                    stop: Arc::new(AtomicBool::new(false)),
                    thread: None,
                }));
            }
            Err(std::fs::TryLockError::WouldBlock) => {}
            Err(std::fs::TryLockError::Error(err)) => return Err(err.into()),
        }
        if let Ok(mut stream) = UnixStream::connect(&socket) {
            stream.set_read_timeout(Some(INTERVAL))?;
            let mut response = [0];
            if stream.read_exact(&mut response).is_ok() && response == *b"1" {
                return Ok(None);
            }
        }
        if Instant::now() >= deadline {
            return Err(
                "실행 중인 창을 활성화하지 못했습니다. 기존 프로그램의 시작 상태를 확인해 주세요."
                    .into(),
            );
        }
        thread::sleep(INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::SystemTime};

    #[test]
    fn second_instance_activates_and_lock_is_released() -> Result<(), Box<dyn Error>> {
        let directory = std::env::temp_dir().join(format!(
            "cf-inst-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)?
                .as_nanos()
        ));
        let mut first = acquire_in(&directory)?.unwrap();
        let (sender, receiver) = mpsc::channel();
        first.start_activation(move || sender.send(()).map_err(|err| err.to_string()))?;
        let second = std::process::Command::new(std::env::current_exe()?)
            .arg("subprocess_activation")
            .env("CASH_FLOW_TEST_INSTANCE_DIR", &directory)
            .status()?;
        assert!(second.success());
        receiver.recv_timeout(Duration::from_secs(2))?;
        drop(first);
        assert!(acquire_in(&directory)?.is_some());
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn subprocess_activation() -> Result<(), Box<dyn Error>> {
        if let Some(directory) = std::env::var_os("CASH_FLOW_TEST_INSTANCE_DIR") {
            assert!(acquire_in(Path::new(&directory))?.is_none());
        }
        Ok(())
    }

    #[test]
    fn refuses_shared_instance_directory() -> Result<(), Box<dyn Error>> {
        let directory = std::env::temp_dir().join(format!(
            "cf-inst-mode-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir(&directory)?;
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o755))?;
        assert!(acquire_in(&directory).is_err());
        fs::remove_dir(directory)?;
        Ok(())
    }
}
