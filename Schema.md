# SQLite 스키마

`schema.sql`이 새 데이터베이스에 적용되는 기준 스키마이다. 이 문서는 테이블과 컬럼의 용도, 제약 조건을 설명한다. 거래 금액은 원 단위 정수로 저장하고, 카드 한도는 TEXT로 저장한다.

## `category_groups` — 대분류

수입·지출 분류를 묶는 대분류 이름을 보관한다.

| 컬럼 | 형식 | 제약·기본값 | 용도 |
|---|---|---|---|
| `code` | TEXT | 기본 키, NOT NULL | 대분류 코드 |
| `name` | TEXT | NOT NULL | 대분류 이름 |

## `categories` — 분류

가계부 거래와 연결하는 분류 코드와 이름을 보관한다.

| 컬럼 | 형식 | 제약·기본값 | 용도 |
|---|---|---|---|
| `code` | TEXT | 기본 키, NOT NULL | 분류 코드 |
| `name` | TEXT | NOT NULL | 분류 이름 |

## `item_templates` — 항목 자동완성 템플릿

거래 입력 때 다시 사용할 항목 이름을 저장한다.

| 컬럼 | 형식 | 제약·기본값 | 용도 |
|---|---|---|---|
| `id` | INTEGER | 기본 키, AUTOINCREMENT | 템플릿 식별자 |
| `title` | TEXT | NOT NULL, UNIQUE | 자동완성에 사용할 항목 이름 |

## `bank_templates` — 금융기관 이름 템플릿

계좌 등록·수정 때 금융기관 이름을 자동완성할 수 있도록 자주 쓰는 이름을 저장한다.

| 컬럼 | 형식 | 제약·기본값 | 용도 |
|---|---|---|---|
| `id` | INTEGER | 기본 키, AUTOINCREMENT | 템플릿 식별자 |
| `title` | TEXT | NOT NULL, UNIQUE | 금융기관 이름 |

## `card_company_templates` — 카드사 이름 템플릿

카드 등록·수정 때 카드사 이름을 자동완성할 수 있도록 자주 쓰는 이름을 저장한다.

| 컬럼 | 형식 | 제약·기본값 | 용도 |
|---|---|---|---|
| `id` | INTEGER | 기본 키, AUTOINCREMENT | 템플릿 식별자 |
| `title` | TEXT | NOT NULL, UNIQUE | 카드사 이름 |

## `ledger` — 가계부 거래

수입·지출 내역을 저장하며, 날짜 및 분류별 조회에 인덱스를 사용한다.

| 컬럼 | 형식 | 제약·기본값 | 용도 |
|---|---|---|---|
| `id` | INTEGER | 기본 키, AUTOINCREMENT | 거래 식별자 |
| `date` | TEXT | NOT NULL | 거래 날짜 (`YYYY-MM-DD`) |
| `transaction_date` | TEXT | NULL 허용 | 실제 거래 날짜 (`YYYY-MM-DD`); 카드 결제로 생성 시 카드 사용일 |
| `title` | TEXT | NOT NULL | 거래 항목 |
| `income` | INTEGER | NOT NULL, 기본값 `0` | 수입 금액 |
| `expense` | INTEGER | NOT NULL, 기본값 `0` | 지출 금액 |
| `category_code` | TEXT | NULL 허용 | 연결된 분류 코드 |
| `memo` | TEXT | NULL 허용 | 메모 |

인덱스: `ledger_date(date)`, `ledger_category(category_code)`.

## `accounts` — 금융 계좌

은행 계좌 정보와 초기 잔액, 표시 순서를 저장한다.

| 컬럼 | 형식 | 제약·기본값 | 용도 |
|---|---|---|---|
| `id` | INTEGER | 기본 키 | 계좌 식별자 |
| `bank` | TEXT | NULL 허용 | 은행·금융기관 |
| `name` | TEXT | NULL 허용 | 계좌 이름 |
| `owner` | TEXT | NULL 허용 | 예금주 |
| `init_balance` | INTEGER | NOT NULL, 기본값 `0` | 초기 잔액 |
| `account_number` | TEXT | NULL 허용 | 계좌 번호 |
| `issued_date` | TEXT | NULL 허용 | 개설일 |
| `maturity_date` | TEXT | NULL 허용 | 만기일 |
| `memo` | TEXT | NULL 허용 | 메모 |
| `legacy_number` | INTEGER | NULL 허용 | 이전 가계부의 계좌 번호 |
| `s1` | TEXT | NULL 허용 | 이전 데이터 호환용 값 |
| `s2` | TEXT | NULL 허용 | 이전 데이터 호환용 값 |
| `is_active` | INTEGER | NULL 허용 | 사용 여부 (`1`: 사용, `0`: 미사용, NULL: 미상) |
| `sort_order` | INTEGER | NOT NULL, 기본값 `0` | 계좌 목록 표시 순서 |

## `account_entries` — 계좌 입출금 내역

계좌별 입금·출금 거래를 저장한다.

| 컬럼 | 형식 | 제약·기본값 | 용도 |
|---|---|---|---|
| `id` | INTEGER | 기본 키, AUTOINCREMENT | 내역 식별자 |
| `account_id` | INTEGER | NOT NULL | 대상 계좌 식별자 |
| `date` | TEXT | NOT NULL | 거래 날짜 (`YYYY-MM-DD`) |
| `transaction_date` | TEXT | NULL 허용 | 실제 거래 날짜 (`YYYY-MM-DD`); 카드 결제로 생성 시 카드 사용일 |
| `title` | TEXT | NULL 허용 | 거래 항목 |
| `deposit` | INTEGER | NOT NULL, 기본값 `0` | 입금액 |
| `withdrawal` | INTEGER | NOT NULL, 기본값 `0` | 출금액 |
| `category_code` | TEXT | NULL 허용 | 연결된 계정과목 코드 |
| `memo` | TEXT | NULL 허용 | 메모 |

인덱스: `account_entries_account_date(account_id, date)`, `account_entries_category(category_code)`.

## `cards` — 카드

카드 정보, 결제 조건, 연결 계좌와 표시 순서를 저장한다.
카드 관리에서 카드사·이름·카드번호·연결 계좌는 필수이며, 이전 데이터 가져오기는 누락된 값을 보존한다.
한도는 미입력 시 NULL이고, 카드 관리에서 입력한 값은 0 이상의 정수다.
청구기간은 네 항목을 모두 입력하거나 모두 비워야 하며 시작일이 종료일보다 늦을 수 없다.

| 컬럼 | 형식 | 제약·기본값 | 용도 |
|---|---|---|---|
| `id` | INTEGER | 기본 키 | 카드 식별자 |
| `company` | TEXT | NULL 허용 | 카드사 |
| `name` | TEXT | NULL 허용 | 카드 이름 |
| `pay_day` | TEXT | NULL 허용 | 결제일 |
| `card_number` | TEXT | NULL 허용 | 카드 번호 |
| `card_password` | TEXT | NULL 허용 | 카드 비밀번호 (평문) |
| `cvc` | TEXT | NULL 허용 | 카드 보안 코드 (평문) |
| `expiry_year` | INTEGER | NULL 허용 | 유효기간 연도 |
| `expiry_month` | INTEGER | NULL 허용 | 유효기간 월 |
| `cycle_number` | TEXT | NULL 허용 | 결제 주기 정보 |
| `account_number` | TEXT | NULL 허용 | 이전 MDB의 연결 통장 일련번호 원본 |
| `account_id` | INTEGER | NULL 허용 | 연결된 계좌 식별자 |
| `credit_limit` | INTEGER | NULL 허용 | 카드 사용 한도 |
| `cash_service_limit` | INTEGER | NULL 허용 | 현금 서비스 한도 |
| `loan_limit` | INTEGER | NULL 허용 | 대출 한도 |
| `issued_at` | TEXT | NULL 허용 | 발급일 |
| `memo` | TEXT | NULL 허용 | 메모 |
| `billing_start_month` | INTEGER | NULL 허용 | 청구 시작 월 (`-2`: 전전월, `-1`: 전월, `0`: 당월) |
| `billing_start_day` | INTEGER | NULL 허용 | 청구 시작일 (1~31) |
| `billing_end_month` | INTEGER | NULL 허용 | 청구 종료 월 (`-2`: 전전월, `-1`: 전월, `0`: 당월) |
| `billing_end_day` | INTEGER | NULL 허용 | 청구 종료일 (1~31) |
| `legacy_number` | INTEGER | NULL 허용 | 이전 가계부의 카드 번호 |
| `payment_period_1` | INTEGER | NULL 허용 | 결제 주기 설정 1 |
| `payment_period_2` | INTEGER | NULL 허용 | 결제 주기 설정 2 |
| `payment_period_3` | INTEGER | NULL 허용 | 결제 주기 설정 3 |
| `payment_period_4` | INTEGER | NULL 허용 | 결제 주기 설정 4 |
| `cash_period_1` | INTEGER | NULL 허용 | 현금 서비스 주기 설정 1 |
| `cash_period_2` | INTEGER | NULL 허용 | 현금 서비스 주기 설정 2 |
| `cash_period_3` | INTEGER | NULL 허용 | 현금 서비스 주기 설정 3 |
| `cash_period_4` | INTEGER | NULL 허용 | 현금 서비스 주기 설정 4 |
| `s1` | TEXT | NULL 허용 | 이전 데이터 호환용 값 |
| `s2` | TEXT | NULL 허용 | 이전 데이터 호환용 값 |
| `sort_order` | INTEGER | NOT NULL, 기본값 `0` | 카드 목록 표시 순서 |

인덱스: `cards_account(account_id)`.

이전 MDB 청구기간은 월 코드 `1`(전월)과 0부터 시작하는 일자만 확인되어 해당 범위만 변환한다. 다른 코드는 원본 `payment_period_*`에 보존한다.

## `card_charges` — 카드 사용 내역

카드별 사용액과 할부·결제 상태를 저장하고, 필요하면 가계부 거래와 동기화한다.

| 컬럼 | 형식 | 제약·기본값 | 용도 |
|---|---|---|---|
| `id` | INTEGER | 기본 키, AUTOINCREMENT | 사용 내역 식별자 |
| `card_id` | INTEGER | NOT NULL | 사용한 카드 식별자 |
| `used_date` | TEXT | NULL 허용 | 사용 날짜 |
| `title` | TEXT | NULL 허용 | 사용 항목 |
| `amount` | INTEGER | NOT NULL, 기본값 `0` | 사용 금액 |
| `fee` | INTEGER | NOT NULL, 기본값 `0` | 수수료 |
| `installments` | INTEGER | NOT NULL, 기본값 `0` | 할부 개월 수 |
| `paid` | INTEGER | NOT NULL, 기본값 `0` | 결제 완료 여부 |
| `pay_date` | TEXT | NULL 허용 | 결제 예정일 |
| `memo` | TEXT | NULL 허용 | 메모 |
| `installment_group_id` | INTEGER | NULL 허용 | 같은 할부 건을 묶는 식별자 |
| `installment_number` | INTEGER | NULL 허용 | 할부 회차 |
| `category_code` | TEXT | NULL 허용 | 연결된 분류 코드 |
| `sync_ledger` | INTEGER | NOT NULL, 기본값 `0` | 가계부 거래 동기화 설정 |
| `ledger_managed` | INTEGER | NOT NULL, 기본값 `0` | 가계부에서 관리하는 거래인지 여부 |

인덱스: `card_charges_card_date(card_id, used_date)`.

## `settings` — 애플리케이션 설정

애플리케이션 설정을 키와 값으로 저장한다.

| 컬럼 | 형식 | 제약·기본값 | 용도 |
|---|---|---|---|
| `setting_key` | TEXT | 기본 키, NOT NULL | 설정 이름 |
| `setting_value` | TEXT | NOT NULL | 설정값 |
| `updated_at` | TEXT | NOT NULL, 기본값 `CURRENT_TIMESTAMP` | 마지막 갱신 시각 |

초기 설정: `settle_day`(결산일, `25`), `start_page`(첫화면, `dashboard`), `last_page`(최근 사용한 페이지, `dashboard`; 대시보드·가계부·통장·카드 중 하나를 정상 종료 시 저장), `app_password`(앱 잠금 비밀번호, 빈 문자열), `calculator_mode`(계산기 모드, `system`), `font_family`(글꼴, `Malgun Gothic`), `font_size`(글꼴 크기, `14`), `confirm_exit`(종료 확인, `yes`), `backup_retention_days`(백업 보관 일수, `15`), `window_width`/`window_height`(일반 창의 기본 내부 크기, `1280`/`800`픽셀), `window_mode`(창 모드, `normal`). `start_page`는 `dashboard`, `ledger`, `accounts`, `cards`, `recent` 중 하나이며, `recent`는 마지막 정상 종료 시 대시보드·가계부·통장·카드 중 마지막 사용 화면을 다시 연다. `calculator_mode`는 `system` 또는 `component`이며, 기존 `windows`를 포함한 다른 값은 저장값을 변경하지 않고 `system`으로 처리한다. `font_family`에는 Windows 글꼴 이름 또는 `system-ui`를 저장할 수 있다. 개발 중인 macOS/Linux에서는 저장된 Windows 글꼴을 변경하지 않고 시스템 글꼴을 사용한다. 백업 보관 일수는 1~4294967295의 정수이며 일반 백업과 가져오기 전 백업에 적용한다. 일반 창 크기는 1280×800픽셀보다 작게 설정할 수 없으며, 마지막 일반 창 크기를 저장한다. 창 모드는 `normal`(일반 크기) 또는 `fullscreen`(전체 화면)이다.

## 스키마 버전

`schema.sql`은 `PRAGMA user_version`을 `1`로 설정한다. 기존 데이터베이스 초기화 시 `src/storage.rs`가 `accounts`와 `cards`에 `sort_order`, `ledger`와 `account_entries`에 `transaction_date`가 없으면 해당 컬럼을 추가한다. 기존 거래의 실제 거래일은 추정하지 않고 NULL로 둔다.
