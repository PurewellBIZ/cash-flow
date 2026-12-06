#!/usr/bin/env node
// 공공데이터포털 '특일 정보' API로 대한민국 휴일을 받아 defaults/holidays/YYYY.json 으로 저장한다.
//
// - 개발자가 수동/CI에서 돌리는 도구다. 앱 본체는 이 스크립트를 실행하지도 import하지도 않는다.
// - 출력은 결정적(deterministic)이라 변경이 있을 때만 git diff가 생긴다.
// - 각 레코드의 필드는 holidays 테이블 컬럼과 같다. (id/created_at/updated_at 제외)
// - 기존 파일의 source === 'manual' 항목(수동 추가한 임시공휴일 등)은 보존한다.
//
// 사용법:
//   DATA_GO_KR_SERVICE_KEY=... node scripts/update-holiday-data.mjs
//   node --env-file=.env.holiday scripts/update-holiday-data.mjs --years=2026,2027
//   node scripts/update-holiday-data.mjs --from=2025 --to=2028 --anniversary --dry-run
//
// 요구사항: Node 20+ (내장 fetch, AbortSignal.timeout, parseArgs). 외부 의존성 없음.

import { readFile, writeFile, mkdir, rename } from 'node:fs/promises';
import { fileURLToPath, pathToFileURL } from 'node:url';
import path from 'node:path';
import { parseArgs } from 'node:util';

const BASE = 'https://apis.data.go.kr/B090041/openapi/service/SpcdeInfoService';
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const DEFAULT_OUT = path.join(ROOT, 'defaults', 'holidays');
const LUNAR_RE = /설날|추석|부처님\s*오신\s*날|석가탄신일/;

const HELP = `사용법: node scripts/update-holiday-data.mjs [옵션]

환경변수:
  DATA_GO_KR_SERVICE_KEY   공공데이터포털 인증키 (Encoding/Decoding 키 모두 가능)

옵션:
  --years=2026,2027   받을 연도 목록 (기본: 올해, 내년)
  --from=YYYY --to=YYYY   연도 범위
  --out=DIR           출력 폴더 (기본: defaults/holidays)
  --anniversary       기념일(어버이날 등, 휴일 아님)도 함께 저장
  --dry-run           파일을 쓰지 않고 변경 내용만 출력
  --help              도움말
`;

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ---------- 변환 로직 (테스트 가능하도록 export) ----------

export function classify(name) {
    if (name.includes('대체')) return 'substitute';
    if (name.includes('임시')) return 'temporary';
    return 'public';
}

export function toDate(locdate) {
    const s = String(locdate);
    if (!/^\d{8}$/.test(s)) throw new Error(`locdate 형식 이상: ${locdate}`);
    return `${s.slice(0, 4)}-${s.slice(4, 6)}-${s.slice(6, 8)}`;
}

export function toRecords(items, kind) {
    return items.map((item) => {
        const name = String(item.dateName).trim();
        const base = { holiday_date: toDate(item.locdate), name };
        if (kind === 'anniversary') {
            return { ...base, type: 'anniversary', is_holiday: 0, lunar: 0, source: 'api' };
        }
        return {
            ...base,
            type: classify(name),
            is_holiday: item.isHoliday === 'Y' ? 1 : 0,
            lunar: LUNAR_RE.test(name) ? 1 : 0,
            source: 'api',
        };
    });
}

export function extractItems(json) {
    const header = json?.response?.header;
    if (!header || header.resultCode !== '00') {
        const err = new Error(`API 오류: ${header?.resultCode ?? '?'} ${header?.resultMsg ?? ''}`.trim());
        err.fatal = true;
        throw err;
    }
    const body = json.response.body ?? {};
    const raw = body.items?.item; // 결과 없으면 items가 "" 로 옴
    const items = raw == null ? [] : Array.isArray(raw) ? raw : [raw]; // 1건이면 객체로 옴
    return { items, totalCount: Number(body.totalCount ?? items.length) };
}

const keyOf = (r) => `${r.holiday_date}|${r.name}`;

export function merge({ manual, api }) {
    const map = new Map();
    for (const r of manual) map.set(keyOf(r), r);
    for (const r of api) map.set(keyOf(r), r); // 같은 날짜+이름이면 API 값 우선
    return [...map.values()].sort(
        (a, b) => a.holiday_date.localeCompare(b.holiday_date) || a.name.localeCompare(b.name, 'ko'),
    );
}

export function format(records) {
    if (records.length === 0) return '[]\n';
    return '[\n' + records.map((r) => '  ' + JSON.stringify(r)).join(',\n') + '\n]\n';
}

// ---------- API 호출 ----------

async function callApi(op, params, key) {
    const url = new URL(`${BASE}/${op}`);
    url.searchParams.set('serviceKey', key);
    url.searchParams.set('_type', 'json');
    for (const [k, v] of Object.entries(params)) url.searchParams.set(k, String(v));

    let lastErr;
    for (let attempt = 1; attempt <= 3; attempt++) {
        try {
            const res = await fetch(url, { signal: AbortSignal.timeout(15000) });
            const text = await res.text();
            if (!res.ok) throw new Error(`HTTP ${res.status}: ${text.slice(0, 200)}`);
            let json;
            try {
                json = JSON.parse(text);
            } catch {
                // 인증키 오류 등은 JSON이 아니라 XML로 내려오기도 한다
                const err = new Error(`JSON이 아닌 응답: ${text.slice(0, 200)}`);
                err.fatal = true;
                throw err;
            }
            return extractItems(json);
        } catch (err) {
            lastErr = err;
            if (err.fatal || attempt === 3) break;
            await sleep(1000 * attempt);
        }
    }
    throw lastErr;
}

async function fetchAll(op, year, key) {
    const all = [];
    for (let pageNo = 1; ; pageNo++) {
        const { items, totalCount } = await callApi(op, { solYear: year, numOfRows: 100, pageNo }, key);
        all.push(...items);
        if (items.length === 0 || all.length >= totalCount) break;
    }
    return all;
}

// ---------- 파일 처리 ----------

async function readExisting(file) {
    try {
        const text = await readFile(file, 'utf8');
        const records = JSON.parse(text);
        if (!Array.isArray(records)) throw new Error('최상위가 배열이 아님');
        return { text, records };
    } catch (e) {
        if (e.code === 'ENOENT') return { text: '', records: [] };
        throw new Error(`${file} 읽기 실패: ${e.message}`);
    }
}

async function writeAtomic(file, text) {
    const tmp = `${file}.tmp`;
    await writeFile(tmp, text, 'utf8');
    await rename(tmp, file);
}

function resolveYears(values) {
    const valid = (y) => /^\d{4}$/.test(String(y));
    let years;
    if (values.years) {
        years = values.years.split(',').map((s) => s.trim()).filter(Boolean);
    } else if (values.from || values.to) {
        const from = Number(values.from ?? values.to);
        const to = Number(values.to ?? values.from);
        if (!(from <= to)) throw new Error('--from 은 --to 보다 클 수 없어');
        years = Array.from({ length: to - from + 1 }, (_, i) => String(from + i));
    } else {
        const y = new Date().getFullYear();
        years = [String(y), String(y + 1)];
    }
    const bad = years.find((y) => !valid(y));
    if (bad) throw new Error(`연도 형식 이상: ${bad}`);
    return [...new Set(years)].map(Number);
}

function describeChange(oldRecords, newRecords) {
    const oldKeys = new Map(oldRecords.map((r) => [keyOf(r), r]));
    const newKeys = new Map(newRecords.map((r) => [keyOf(r), r]));
    const lines = [];
    for (const [k, r] of newKeys) {
        const prev = oldKeys.get(k);
        if (!prev) lines.push(`    + ${r.holiday_date} ${r.name} (${r.type})`);
        else if (JSON.stringify(prev) !== JSON.stringify(r)) lines.push(`    ~ ${r.holiday_date} ${r.name} (${r.type})`);
    }
    for (const [k, r] of oldKeys) {
        if (!newKeys.has(k)) lines.push(`    - ${r.holiday_date} ${r.name} (${r.type})`);
    }
    return lines;
}

// ---------- main ----------

export async function main(argv = process.argv.slice(2)) {
    const { values } = parseArgs({
        args: argv,
        options: {
            years: { type: 'string' },
            from: { type: 'string' },
            to: { type: 'string' },
            out: { type: 'string' },
            anniversary: { type: 'boolean', default: false },
            'dry-run': { type: 'boolean', default: false },
            help: { type: 'boolean', default: false },
        },
    });
    if (values.help) {
        console.log(HELP);
        return;
    }

    const rawKey = process.env.DATA_GO_KR_SERVICE_KEY;
    if (!rawKey) throw new Error('환경변수 DATA_GO_KR_SERVICE_KEY 가 필요해');
    const key = rawKey.includes('%') ? decodeURIComponent(rawKey) : rawKey; // Encoding 키 대응

    const outDir = path.resolve(values.out ?? DEFAULT_OUT);
    const dryRun = values['dry-run'];
    const years = resolveYears(values);
    if (!dryRun) await mkdir(outDir, { recursive: true });

    for (const year of years) {
        try {
            const holidayRecords = toRecords(await fetchAll('getRestDeInfo', year, key), 'holiday');

            // 미래 연도는 아직 데이터가 없을 수 있다 → 기존 파일을 건드리지 않고 건너뜀
            if (holidayRecords.length === 0) {
                console.warn(`${year}: API에 공휴일 데이터가 없어서 건너뜀 (기존 파일 유지)`);
                continue;
            }

            let api = holidayRecords;
            if (values.anniversary) {
                const holidayKeys = new Set(holidayRecords.map(keyOf));
                const anniv = toRecords(await fetchAll('getAnniversaryInfo', year, key), 'anniversary').filter(
                    (r) => !holidayKeys.has(keyOf(r)), // 휴일과 같은 날짜+이름이면 휴일 쪽을 유지
                );
                api = [...holidayRecords, ...anniv];
            }

            const file = path.join(outDir, `${year}.json`);
            const existing = await readExisting(file);
            const manual = existing.records.filter((r) => r.source === 'manual');
            const merged = merge({ manual, api });
            const text = format(merged);

            const count = (t) => merged.filter((r) => r.type === t).length;
            const summary = `${merged.length}건 (공휴일 ${count('public')}, 대체 ${count('substitute')}, 임시 ${count('temporary')}, 기념일 ${count('anniversary')})`;

            if (text === existing.text) {
                console.log(`${year}: 변경 없음 — ${summary}`);
                continue;
            }
            console.log(`${year}: ${dryRun ? '변경 예정' : '갱신'} — ${summary}`);
            for (const line of describeChange(existing.records, merged)) console.log(line);
            if (!dryRun) await writeAtomic(file, text);
        } catch (err) {
            console.error(`${year}: 실패 — ${err.message}`);
            process.exitCode = 1;
        }
    }
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
    main().catch((err) => {
        console.error(err.message);
        process.exit(1);
    });
}