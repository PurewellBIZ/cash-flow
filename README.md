# cash-flow-rust

`gagyebu`의 SQLite 스키마와 주요 화면 흐름을 Windows 전용 Rust 데스크톱 앱으로 옮긴 프로젝트입니다.

- Rust + SQLite(`rusqlite` bundled) + WebView2(`wry`)
- `gagyebu/electron/icon.ico`를 Windows 실행파일 아이콘으로 임베드
- Node.js, Next.js, Electron 런타임 불필요
- Web UI의 화면별 HTML `<template>`과 ES module은 모두 EXE에 임베드됨
- 데이터베이스 기본 위치: 실행 파일 옆 `data\cashflow.sqlite`
- 환경설정에서 접속 비밀번호를 설정하면 다음 실행부터 화면을 열기 전에 비밀번호를 확인합니다. 이 기능은 간단한 화면 잠금이며 데이터베이스나 백업을 암호화하지 않습니다.
- 종료할 때 확인하며, 실행 시작과 정상 종료 시 실행 파일 옆 `backup` 폴더의 `cashflow-YYYYMMDD.sqlite`를 최신 상태로 갱신합니다.
- 예전 가계부를 가져오기 직전 백업은 날짜별로 `cashflow-import-YYYYMMDD.sqlite`에 별도 보관하며, 같은 날 다시 가져오면 갱신합니다. 일자별 백업과 가져오기 직전 백업, 기존 이름의 자동 백업을 합쳐 최대 15개를 보관하고 오래된 것부터 삭제합니다.
- 새 데이터베이스가 없으면 기존 `%APPDATA%\CashFlowRust\cashflow.sqlite`를 복사합니다. 기존 파일은 그대로 유지됩니다.
- `CASHFLOW_DB_PATH`를 지정하면 해당 파일을 사용하며 기존 데이터 자동 복사는 건너뜁니다. 백업 위치는 실행 파일 옆 `backup`으로 동일합니다.
- 계정코드가 `0`으로 시작하면 수입, 그 외에는 지출로 저장합니다.
- 새 카드 거래에서 `가계부에도 저장`을 선택하면 거래일에 사용금액과 수수료 합계를 지출 한 건으로 기록합니다. 계정코드는 지출 계정 중에서 선택할 수 있습니다. 할부도 한 건으로 기록하며, 이후 카드 거래를 수정하거나 삭제해도 가계부 기록은 변경되지 않습니다.
- `파일 > 예전 가계부 가져오기`에서 `mdb.sh`와 `*.mdb`가 함께 있는 폴더를
  선택하면 기존 데이터를 백업한 뒤 MDB 자료로 교체합니다. 가져오기는
  `jetdb` 순수 Rust reader가 MDB를 실행 파일 내부에서 직접 해석하므로
  mdbtools나 별도 실행 파일이 필요하지 않습니다. 가져오기 실패 시 SQLite
  transaction은 자동으로 rollback됩니다. MDB 행을 읽지 못한 경우에도
  일부만 가져오지 않고 오류를 표시합니다.

## Windows 빌드

Rust stable, Visual Studio Build Tools의 Desktop C++ workload, WebView2 Runtime이 필요합니다.

```powershell
.\build-windows.ps1
```

결과물은 `target\x86_64-pc-windows-msvc\release\cash-flow-rust.exe`이며, WebView2 Runtime이 설치된 Windows x64에서 단일 실행파일로 실행됩니다. 실행 파일이 있는 폴더에 쓰기 권한이 필요합니다. 첫 실행 시 `data`와 `backup` 폴더를 자동 생성합니다.

## VS Code에서 빌드 및 실행

Microsoft C/C++ 확장과 rust-analyzer 확장을 설치합니다. 폴더를 VS Code에서 연 후:

- `Ctrl+Shift+B`: 디버그 빌드 (`Tasks: Run Build Task`에서 릴리스 빌드도 선택 가능)
- `F5`: 빌드 후 디버깅 시작
- `Ctrl+F5`: 빌드 후 디버거 없이 실행

`example` 폴더의 MDB 파일을 이용한 가져오기 검증은 다음과 같이 실행할 수 있습니다.

```powershell
cargo test --target x86_64-pc-windows-msvc imports_example_databases -- --ignored
```
