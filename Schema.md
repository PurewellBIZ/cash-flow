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

## `recurring_rules` — 고정 거래 규칙

주간·격주 및 월간 이상 반복 거래의 조건과 대상, 계정과목을 저장한다. `anchor_month`는 반복 주기의 기준이자 시작월이며, 종료월은 선택 사항이다. 일자 방식의 실행일이 해당 월의 말일보다 크면 말일로 보정한다. 요일 방식은 주차(1~4번째 또는 5=마지막)와 요일을 사용한다. 격주는 `anchor_date`에서 14일 간격으로 실행일을 계산한다.
영업일 조정은 현재 토요일·일요일만 휴일로 취급하며, 기준일과 다른 달로 이동할 수 있다.

| 컬럼 | 형식 | 제약·기본값 | 용도 |
|---|---|---|---|
| `id` | INTEGER | 기본 키, AUTOINCREMENT | 규칙 식별자 |
| `frequency` | TEXT | NOT NULL, 매주·격주·매월·격월·분기·매년 CHECK | 반복 주기 |
| `anchor_month` | TEXT | NOT NULL | 기준·시작월 (`YYYY-MM`) |
| `execution_type` | TEXT | NOT NULL, `day` 또는 `weekday` CHECK | 실행 기준 유형 |
| `execution_day` | INTEGER | NULL 허용, 1~31 CHECK | 일자 방식 실행일; 월말보다 크면 말일 |
| `execution_week` | INTEGER | NULL 허용, 1~5 CHECK | 요일 방식 주차 (1~4번째, 5=마지막) |
| `execution_weekday` | INTEGER | NULL 허용, 1~7 CHECK | 요일 (월=1, 일=7) |
| `anchor_date` | TEXT | NULL 허용 | 격주 기준일 (`YYYY-MM-DD`); 14일 간격 계산 기준 |
| `target_type` | TEXT | NOT NULL, 가계부·통장·카드 CHECK | 거래 생성 대상 |
| `target_id` | INTEGER | NULL 허용 | 통장 또는 카드 식별자 |
| `sync_ledger` | INTEGER | NOT NULL, 기본값 `0`, 0/1 CHECK | 통장 거래를 가계부에도 생성할지 여부 |
| `title` | TEXT | NOT NULL | 품목 |
| `amount` | INTEGER | NOT NULL, 0 이상 CHECK | 반복 금액 |
| `category_code` | TEXT | NOT NULL | 계정과목 코드 |
| `end_month` | TEXT | NULL 허용 | 선택 종료월 (`YYYY-MM`) |
| `memo` | TEXT | NULL 허용 | 메모 |
| `active` | INTEGER | NOT NULL, 기본값 `1`, 0/1 CHECK | 활성 여부 |
| `sort_order` | INTEGER | NOT NULL, 기본값 `0` | 목록 표시 순서 |
| `business_day_adjustment` | TEXT | NOT NULL, 기본값 `none`, `none`/`previous`/`next` CHECK | 휴일일 때 날짜 유지, 이전 영업일 또는 다음 영업일로 조정 |

인덱스: `recurring_rules_order(sort_order, id)`. 계정과목과 통장·카드 참조는 삭제 후에도 규칙을 보존하고, 적용 화면에서 경고한다.

## `recurring_runs` — 고정 거래 회차별 처리 이력

규칙별 예정 실행일의 반영 또는 건너뛰기 상태를 보존해 같은 회차를 중복 처리하지 않도록 한다. 이력 있는 규칙은 삭제할 수 없으며 비활성화할 수 있다. 반영된 거래를 나중에 수정·삭제해도 이력은 유지한다.

| 컬럼 | 형식 | 제약·기본값 | 용도 |
|---|---|---|---|
| `id` | INTEGER | 기본 키, AUTOINCREMENT | 처리 이력 식별자 |
| `rule_id` | INTEGER | NOT NULL, 규칙 참조, 삭제 제한 | 반복 규칙 식별자 |
| `occurrence_date` | TEXT | NOT NULL, `rule_id`와 UNIQUE | 원본 예정 실행일 (`YYYY-MM-DD`) |
| `status` | TEXT | NOT NULL, `applied` 또는 `skipped` CHECK | 처리 상태 |
| `recorded_at` | TEXT | NOT NULL, 기본값 `CURRENT_TIMESTAMP` | 처리 기록 시각 |
| `applied_at` | TEXT | NULL 허용 | 거래 반영 시각 |
| `applied_date` | TEXT | NULL 허용 | 실제 생성 거래일 |
| `applied_amount` | INTEGER | NULL 허용 | 실제 반영 금액 |
| `applied_memo` | TEXT | NULL 허용 | 실제 반영 메모 |
| `ledger_id` | INTEGER | NULL 허용 | 생성된 가계부 행 식별자 |
| `account_entry_id` | INTEGER | NULL 허용 | 생성된 통장 행 식별자 |
| `card_charge_id` | INTEGER | NULL 허용 | 생성된 카드 행 식별자 |

인덱스: `recurring_runs_period(occurrence_date, status)`.

## `category_budgets` — 계정과목별 월 예산

지출 계정과목(`categories.code`)별 기본 월 예산과 특정 월(`YYYY-MM`) 예외 예산을 저장한다. `month`가 빈 문자열(`''`)이면 모든 달에 적용되는 기본 예산이고, `YYYY-MM`이면 해당 결산 월에만 기본 예산을 덮어쓰는 월별 예산이다.

| 컬럼 | 형식 | 제약·기본값 | 용도 |
|---|---|---|---|
| `id` | INTEGER | 기본 키, AUTOINCREMENT | 예산 식별자 |
| `category_code` | TEXT | NOT NULL, `month`와 UNIQUE | 계정과목 코드 |
| `month` | TEXT | NOT NULL, 기본값 `''`, `category_code`와 UNIQUE | 적용 월 (`''`=기본 예산, `YYYY-MM`=월별 예외) |
| `amount` | INTEGER | NOT NULL, 0 이상 CHECK | 예산 금액 |
| `memo` | TEXT | NULL 허용 | 비고 |
| `updated_at` | TEXT | NOT NULL, 기본값 `CURRENT_TIMESTAMP` | 마지막 갱신 시각 |

인덱스: `category_budgets_month(month, category_code)`.

## `settings` — 애플리케이션 설정

애플리케이션 설정을 키와 값으로 저장한다.

| 컬럼 | 형식 | 제약·기본값 | 용도 |
|---|---|---|---|
| `setting_key` | TEXT | 기본 키, NOT NULL | 설정 이름 |
| `setting_value` | TEXT | NOT NULL | 설정값 |
| `updated_at` | TEXT | NOT NULL, 기본값 `CURRENT_TIMESTAMP` | 마지막 갱신 시각 |

초기 설정: `settle_day`(결산일, `25`), `start_page`(첫화면, `dashboard`), `last_page`(최근 사용한 페이지, `dashboard`; 요약·가계부·통장·카드 중 하나를 정상 종료 시 저장), `app_password`(앱 잠금 비밀번호, 빈 문자열), `calculator_mode`(계산기 모드, `system`), `font_family`(글꼴, `Malgun Gothic`), `font_size`(글꼴 크기, `14`), `confirm_exit`(종료 확인, `yes`), `backup_retention_days`(백업 보관 일수, `15`), `window_width`/`window_height`(일반 창의 기본 내부 크기, `1280`/`800`픽셀), `window_mode`(창 모드, `normal`). `start_page`는 `dashboard`, `ledger`, `accounts`, `cards`, `recent` 중 하나이며, `recent`는 마지막 정상 종료 시 요약·가계부·통장·카드 중 마지막 사용 화면을 다시 연다. `calculator_mode`는 `system` 또는 `component`이며, 기존 `windows`를 포함한 다른 값은 저장값을 변경하지 않고 `system`으로 처리한다. `font_family`에는 Windows 글꼴 이름 또는 `system-ui`를 저장할 수 있다. 개발 중인 macOS/Linux에서는 저장된 Windows 글꼴을 변경하지 않고 시스템 글꼴을 사용한다. 백업 보관 일수는 1~4294967295의 정수이며 일반 백업과 가져오기 전 백업에 적용한다. 일반 창 크기는 1280×800픽셀보다 작게 설정할 수 없으며, 마지막 일반 창 크기를 저장한다. 창 모드는 `normal`(일반 크기) 또는 `fullscreen`(전체 화면)이다.

## 스키마 버전

`schema.sql`은 `PRAGMA user_version`을 `2`로 설정한다.

`src/migrations.rs` 에 데이터베이스 버전별 마이그레이션 로직을 구현한다.

### 버전 2

`ledger`와 `account_entries`에 `transaction_date`가 없으면 추가하고 고정 거래 규칙과 회차별 처리 이력을 생성한다. 기존 거래의 실제 거래일은 추정하지 않고 NULL로 둔다. 버전 갱신과 스키마 초기화는 하나의 트랜잭션으로 처리하며, 현재 버전보다 높은 데이터베이스는 변경하지 않고 오류를 반환한다. 기존 버전 2 데이터베이스에서 `recurring_rules.business_day_adjustment`가 없으면 기본값 `none`으로 추가한다. 기존 데이터베이스 초기화 시 `src/storage.rs`는 `account_entries`의 `category_code`와 `accounts`, `cards`의 `sort_order`가 없으면 추가한다.
