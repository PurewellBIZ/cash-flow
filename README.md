# Cash Flow

Windows에서 수입과 지출, 통장과 카드 거래를 관리하는 데스크톱 가계부 앱입니다.

## 주요 기능

- 가계부 거래 입력·검색과 계정과목 관리
- 통장 거래 및 통장 간 이체 관리
- 카드 거래, 할부와 결제 관리
- 월별·연간 결산 및 그래프 조회
- 품목·금융기관·카드사 템플릿과 환경설정 관리

카드 화면의 청구 예정표는 현재 월부터 3·6·12개월의 미결제 원금과
수수료를 카드별로 보여줍니다. 기간 밖의 미결제와 결제일 미지정·오류
내역도 별도로 표시하며, 할부만 조회할 수 있습니다. 통장 관리에서는
사용 중인 통장의 만기 30일 전부터 만기 상태를 표시하며, 만기일이 지난
계좌도 안내합니다.

가계부·통장·카드 목록에서 한 거래를 우클릭하고 `새 거래로 복제`를
선택하면 오늘 날짜의 새 입력 폼에 채워집니다. 카드 할부는 선택한
회차 금액을 일시불로 채우며, 저장하기 전에는 거래가 생성되지 않습니다.

시작 화면과 `자산관리 > 대시보드`에서 오늘까지의 활성 통장 잔액과
진행 중 결산, 전체 미결제 카드 대금 및 카드별 결제 일정을 확인합니다.
통장 잔액에서 미래 할부를 포함한 전체 카드 대금을 뺀 값은 가용 현금이 아닙니다.

검색 화면의 CSV 저장은 마지막으로 실행한 조건에 맞는 전체 결과를 내보냅니다.
기본 파일명은 로컬 날짜와 시각을 사용한 `cashflow-YYYYMMDD-HH.csv`입니다.
검색 화면의 태그 집계는 가계부 메모에서 시작 또는 공백 뒤의 `#태그`를 찾습니다.
태그는 문자·숫자·밑줄로 구성되며 대소문자와 유니코드를 그대로 구분합니다.
여러 태그가 있는 거래는 각 태그에 포함됩니다. 메모를 일괄 변경하면 기존 태그도 바뀔 수 있습니다.
수식 실행을 막기 위해 수식처럼 보이는 텍스트 앞에는 작은따옴표를 붙입니다.
스프레드시트에서 긴 숫자나 앞자리 0이 자동 변환될 수 있으므로 가져올 때
해당 열을 텍스트로 지정하세요.
CSV는 저장 대화상자를 열기 전에 전체 결과를 메모리에 생성하므로 결과가
매우 많으면 메모리 사용량이 증가할 수 있습니다.

환경설정은 선택 즉시 저장되며, 숫자와 비밀번호는 입력 후 Enter를 누르거나
다른 곳으로 이동하면 저장됩니다. 설정된 비밀번호는 해제 버튼으로 지울 수 있습니다.

## Windows 빌드

Windows x64에서 Rust stable, Git, Visual Studio Build Tools의 Desktop C++
workload, Windows SDK와 WebView2 Runtime이 필요합니다. 빌드에는
`vX.Y.Z` 형식의 Git 태그가 필요합니다.

```powershell
.\build-windows.ps1
```

실행 파일, MSIX 설치 패키지와 공개 인증서는 `dist`에 생성됩니다.
직접 Cargo로 가져오기 도구까지 빌드하려면 `--features legacy-import`가 필요합니다.
MSIX는 자체 서명되어 설치 전에 인증서를 신뢰해야 합니다.
기존 설치판 데이터 이전과 자세한 빌드·실행 방법은 [AGENTS.md](AGENTS.md)를
확인하세요.

## macOS/Linux 빌드 (개발 중)

두 스크립트는 해당 OS에서 Rust의 호스트 아키텍처로 메인 실행 파일만
릴리스 빌드하며, 가져오기 도구와 설치 패키지는 만들지 않습니다. Git과
`vX.Y.Z` 형식의 태그가 필요합니다. macOS는 Xcode Command Line Tools,
Linux는 C 컴파일러와 `pkg-config`, GTK 3 및 WebKitGTK 4.1 개발 패키지가
필요합니다. Linux 실행 환경에도 해당 GTK/WebKitGTK 라이브러리가 필요합니다.

```sh
sh ./build-macos.sh   # macOS: dist/macos/cash-flow
sh ./build-linux.sh   # Linux: dist/linux/cash-flow
```

`THIRD_PARTY_NOTICES.txt`는 Windows 기준이므로 다른 플랫폼 배포 전에
해당 플랫폼의 의존성 및 라이선스를 별도로 확인해야 합니다.

macOS와 Linux 지원은 아직 개발 중입니다. 예정된 데이터 경로는 macOS의
`~/Library/Application Support/cash-flow/data`, Linux의
`$XDG_DATA_HOME/cash-flow/data`이며, 백업은 같은 `cash-flow` 폴더의
`backup`에 저장합니다. Linux에서 `XDG_DATA_HOME`이 없거나 절대 경로가
아니면 `~/.local/share`를 사용합니다. `CASHFLOW_DB_PATH`는 데이터베이스
파일만 변경하며, 기존 데이터는 자동으로 이전하지 않습니다.

개발 중인 macOS 버전은 Windows의 Ctrl 단축키를 Command로 바꾸고, Linux는
Windows와 동일하게 사용합니다. 계산기 설정은 시스템 계산기(`system`)가
기본이며 내장 계산기(`component`)도 선택할 수 있습니다. 기존 `windows` 등
인식할 수 없는 계산기 설정은 저장값을 바꾸지 않고 시스템 계산기로 처리합니다.
macOS/Linux 데스크톱 이식에서 시스템 계산기 연결은 아직 완료되지 않았습니다.
Linux는 GNOME, KDE, MATE, Galculator, XCalc 순으로 설치된 계산기를 찾고,
없으면 오류를 표시할 예정입니다. macOS/Linux에서는 시스템 글꼴을 사용하며
기존 Windows 글꼴 설정을 자동으로 변경하지 않습니다.
