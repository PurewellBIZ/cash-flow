#[path = "src/version.rs"]
mod version;

fn main() {
    let repository = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let version = version::version(repository).expect("Git 버전을 확인할 수 없습니다");
    version::watch_git(repository).expect("Git 변경 감시 설정에 실패했습니다");
    println!("cargo:rustc-env=CASHFLOW_VERSION={version}");
    for path in [
        "build.rs",
        "Cargo.toml",
        "Cargo.lock",
        "src",
        "web",
        "assets",
        "schema.sql",
        "default_templates.json",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    let built_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock is before the Unix epoch")
        .as_secs();
    println!("cargo:rustc-env=CASHFLOW_BUILD_TIMESTAMP={built_at}");
    if std::env::var("CARGO_CFG_TARGET_OS").expect("Cargo 타깃 OS를 확인할 수 없습니다")
        == "windows"
    {
        #[cfg(windows)]
        {
            let parts: Vec<u16> = version
                .split('.')
                .map(|part| {
                    part.parse()
                        .expect("Windows 버전의 각 숫자는 0부터 65535까지여야 합니다")
                })
                .collect();
            let numeric_version = (u64::from(parts[0]) << 48)
                | (u64::from(parts[1]) << 32)
                | (u64::from(parts[2]) << 16);
            let mut resource = winresource::WindowsResource::new();
            resource.set_icon("assets/icon.ico");
            resource
                .set("FileVersion", &version)
                .set("ProductVersion", &version)
                .set_version_info(winresource::VersionInfo::FILEVERSION, numeric_version)
                .set_version_info(winresource::VersionInfo::PRODUCTVERSION, numeric_version);
            resource
                .compile()
                .expect("failed to embed Windows application icon");
        }
    }
}
