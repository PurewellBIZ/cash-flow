# Cash Flow

Windows에서 수입과 지출, 통장과 카드 거래를 관리하는 데스크톱 가계부 앱입니다.

## 주요 기능

- 가계부 거래 입력·검색과 계정과목 관리
- 통장 거래 및 통장 간 이체 관리
- 카드 거래, 할부와 결제 관리
- 월별·연간 결산 및 그래프 조회
- 품목·금융기관·카드사 템플릿과 환경설정 관리

## Windows 빌드

Windows x64에서 Rust stable, Git, Visual Studio Build Tools의 Desktop C++
workload, Windows SDK와 WebView2 Runtime이 필요합니다. 빌드에는
`vX.Y.Z` 형식의 Git 태그가 필요합니다.

```powershell
.\build-windows.ps1
```

실행 파일, MSIX 설치 패키지와 공개 인증서는 `dist`에 생성됩니다.
MSIX는 자체 서명되어 설치 전에 인증서를 신뢰해야 합니다.
기존 설치판 데이터 이전과 자세한 빌드·실행 방법은 [AGENTS.md](AGENTS.md)를
확인하세요.
