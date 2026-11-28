# cash-flow-rust

Windows에서 수입과 지출, 통장과 카드 거래를 관리하는 데스크톱 가계부 앱입니다.

## 주요 기능

- 가계부 거래 입력·검색과 계정과목 관리
- 통장 거래 및 통장 간 이체 관리
- 카드 거래, 할부와 결제 관리
- 월별·연간 결산 및 그래프 조회
- 품목·금융기관·카드사 템플릿과 환경설정 관리
- 데이터 자동 백업 및 예전 가계부 MDB 가져오기

가계부·통장·카드에서 여러 행을 선택한 뒤 오른쪽 클릭 메뉴로 합계를 볼 수
있습니다. 가계부와 통장의 전체 합계는 수입·입금에서 지출·출금을 빼고,
카드 합계는 사용금액과 수수료를 더합니다.
`설정 > 이것은`에서 버전, 빌드 날짜와 프로그램 정보를 확인할 수 있습니다.
화면 구성은 `web\components\about.html`에서 수정하며, 변경 후 다시 빌드해야 합니다.
오픈소스 사용 목록은 별도의 `THIRD_PARTY_NOTICES.txt`에 있습니다.
가계부·통장·카드에서 `Ctrl+,`/`Ctrl+.`은 한 달, `Ctrl+[`/`Ctrl+]`는
1년 이전/이후로 이동합니다.

데이터는 기본적으로 실행 파일 옆 `data\cashflow.sqlite`에 저장됩니다.
예전 가계부는 가계부를 종료한 뒤 같은 폴더의 `cash-flow-import.exe`를 실행해 가져옵니다.
두 프로그램은 `CASHFLOW_DB_PATH`를 포함해 동일한 데이터 경로 정책을 사용합니다.
가져오면 기존 거래 자료가 교체되며, 가져오기 전에 백업합니다.
기존 템플릿은 유지하고 앞뒤 공백을 제거한 뒤 중복을 정리합니다.
화면 잠금은 데이터 암호화 기능이 아닙니다. 카드 비밀번호와 CVC를 포함한
데이터베이스와 백업은 암호화되지 않으므로 파일 접근에 주의하세요.

## Windows 빌드

Rust stable, Visual Studio Build Tools의 Desktop C++ workload, WebView2 Runtime이 필요합니다.
표시 버전과 실행 파일 버전은 현재 커밋에서 도달 가능한 가장 가까운
`vX.Y.Z` Git 태그에서 가져옵니다. 각 숫자는 0~65535여야 하며, Git과
해당 태그가 없으면 빌드할 수 없습니다.

```powershell
.\build-windows.ps1
```

빌드 결과 `cash-flow.exe`, `cash-flow-import.exe`와 오픈소스 사용 목록이
프로젝트의 `dist` 폴더에 복사됩니다. 원본 실행 파일은
`target\x86_64-pc-windows-msvc\release`에도 남습니다.
두 실행 파일은 같은 폴더에 두며, 가계부는 WebView2 Runtime이
설치된 Windows x64에서 실행됩니다. 실행 파일이 있는 폴더에 쓰기 권한이 필요합니다.
첫 실행 시 실행 파일 옆에 `data`와 `backup` 폴더를 자동 생성하므로,
`dist`와 `target`에서 실행할 때 기본 데이터 위치는 서로 다릅니다.

## VS Code에서 빌드 및 실행

Microsoft C/C++ 확장과 rust-analyzer 확장을 설치합니다. 폴더를 VS Code에서 연 후:

- `Ctrl+Shift+B`: 디버그 빌드 (`Tasks: Run Build Task`에서 릴리스 빌드도 선택 가능)
- `F5`: 빌드 후 디버깅 시작
- `Ctrl+F5`: 빌드 후 디버거 없이 실행
