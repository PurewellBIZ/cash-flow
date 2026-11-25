# cash-flow-rust

Windows에서 수입과 지출, 통장과 카드 거래를 관리하는 데스크톱 가계부 앱입니다.

## 주요 기능

- 가계부 거래 입력·검색과 계정과목 관리
- 통장 거래 및 통장 간 이체 관리
- 카드 거래, 할부와 결제 관리
- 월별·연간 결산 및 그래프 조회
- 품목·금융기관·카드사 템플릿과 환경설정 관리
- 데이터 자동 백업 및 예전 가계부 MDB 가져오기

데이터는 기본적으로 실행 파일 옆 `data\cashflow.sqlite`에 저장됩니다.
예전 가계부를 가져오면 기존 거래 자료가 교체되며, 가져오기 전에 백업합니다.
기존 템플릿은 유지하고 앞뒤 공백을 제거한 뒤 중복을 정리합니다.
화면 잠금은 데이터 암호화 기능이 아닙니다. 카드 비밀번호와 CVC를 포함한
데이터베이스와 백업은 암호화되지 않으므로 파일 접근에 주의하세요.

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
