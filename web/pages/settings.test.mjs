import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

async function loadCalculatorMode(context) {
    const lib = new SourceTextModule(await readFile(new URL('../lib.js', import.meta.url), 'utf8'), { context });
    await lib.link(() => new SyntheticModule(['openCalculator'], function () {
        this.setExport('openCalculator', () => {});
    }, { context }));
    await lib.evaluate();
    return lib.namespace.calculatorMode;
}

test('path rows are read-only and appear below editable settings with a gap', async () => {
    const html = await readFile(new URL('./settings.html', import.meta.url), 'utf8');
    assert.match(html, /id="data-path"[^>]*readonly/);
    assert.match(html, /id="backup-path"[^>]*readonly/);
    assert.ok(html.indexOf('id="data-path"') < html.indexOf('id="backup-path"'));
    assert.ok(html.indexOf('id="backup-retention-days"') < html.indexOf('id="data-path"'));
    assert.match(html, /class="settings-spacer"[^>]*aria-hidden="true"/);
    assert.match(html, /<option value="system">시스템 계산기<\/option><option value="component">내장 계산기<\/option>/);
    assert.doesNotMatch(html, /id="save-/);
    assert.match(html, /id="data-path"[^>]*readonly><button id="open-data-path"/);
    assert.match(html, /id="backup-path"[^>]*readonly><button id="open-backup-path"/);
    for (const row of html.matchAll(/<tr(?: [^>]*)?>([\s\S]*?)<\/tr>/g)) {
        assert.ok((row[1].match(/<td(?:\s|>)/g) || []).length <= 2);
    }
});

test('settings displays both paths and opens only the selected directory', async () => {
    const ids = [
        'data-path', 'backup-path', 'open-data-path', 'open-backup-path',
        'settle-day', 'app-password', 'calculator-mode', 'font-family', 'font-size',
        'confirm-exit', 'window-mode', 'backup-retention-days', 'password-status', 'clear-password',
        'manual-backup', 'manual-backup-status', 'manual-backup-error',
        'backup-selection', 'refresh-backups', 'validate-backup', 'prepare-restore', 'backup-validation-status', 'backup-validation-error',
    ];
    const elements = Object.fromEntries(ids.map((id) => [id, { value: '' }]));
    const page = { querySelector: (selector) => elements[selector.slice(1)] };
    const messages = [];
    const calls = [];
    let action;
    const context = createContext({ window: { ipc: { postMessage: (message) => messages.push(message) } } });
    const calculatorMode = await loadCalculatorMode(context);
    const source = await readFile(new URL('./settings.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link(() => new SyntheticModule(
        ['api', 'calculatorMode', 'cloneTemplate', 'loadTemplates', 'money', 'platform', 'runAction', 'setFontFamily', 'setFontSize', 'shell'],
        function () {
            this.setExport('calculatorMode', calculatorMode);
            this.setExport('money', String);
            this.setExport('api', async (url, options) => {
                calls.push([url, options]);
                return url === '/api/storage-paths'
                    ? { data: 'C:\\custom data', backup: 'D:\\backup' }
                    : { backup_retention_days: '15' };
            });

            this.setExport('cloneTemplate', () => page);
            this.setExport('loadTemplates', async () => ({}));
            this.setExport('platform', () => 'windows');
            this.setExport('runAction', (fn) => { action = fn(); return action; });
            this.setExport('setFontFamily', () => {});
            this.setExport('setFontSize', () => {});
            this.setExport('shell', () => {});
        }, { context },
    ));
    await module.evaluate();
    await module.namespace.settings(1);
    assert.equal(elements['data-path'].value, 'C:\\custom data');
    assert.equal(elements['backup-path'].value, 'D:\\backup');
    assert.equal(elements['backup-retention-days'].value, '15');
    for (const kind of ['data', 'backup']) {
        elements[`open-${kind}-path`].onclick();
        await action;
    }
    assert.deepEqual(messages, ['open-data-directory', 'open-backup-directory']);
    assert.equal(calls.filter(([, options]) => options?.method).length, 0);
    elements['backup-retention-days'].value = '30';
    await elements['backup-retention-days'].onchange();
    const saved = calls.find(([url, options]) => url === '/api/settings' && options?.method === 'PUT');
    assert.equal(saved[1].body, JSON.stringify({ key: 'backup_retention_days', value: '30' }));
    elements['calculator-mode'].value = 'component';
    await elements['calculator-mode'].onchange();
    const savedCalculator = calls.filter(([, options]) => options?.method === 'PUT').at(-1);
    assert.equal(savedCalculator[1].body, JSON.stringify({ key: 'calculator_mode', value: 'component' }));
    context.window.ipc = null;
    elements['open-data-path'].onclick();
    await assert.rejects(action, /폴더를 열 수 없습니다/);
});

test('settings use system for unknown calculator values without rewriting them', async () => {
    const cases = ['windows', 'macos', 'linux'].flatMap((os) =>
        ['windows', 'invalid', '', null, undefined, 'system', 'component'].map((mode) => [os, mode]));
    for (const [os, mode] of cases) {
        const ids = [
            'data-path', 'backup-path', 'open-data-path', 'open-backup-path', 'settle-day',
            'app-password', 'calculator-mode', 'font-family', 'font-size', 'confirm-exit',
            'window-mode', 'backup-retention-days', 'password-status', 'clear-password', 'font-platform-note',
            'manual-backup', 'manual-backup-status', 'manual-backup-error',
            'backup-selection', 'refresh-backups', 'validate-backup', 'prepare-restore', 'backup-validation-status', 'backup-validation-error',
        ];
        const elements = Object.fromEntries(ids.map((id) => [id, { value: '' }]));
        let windowsFontsRemoved = 0;
        elements['font-family'].options = [
            { value: 'Malgun Gothic', remove() { windowsFontsRemoved++; } },
            { value: 'system-ui', remove() { throw Error('시스템 글꼴 제거'); } },
        ];
        const page = { querySelector: (selector) => elements[selector.slice(1)] };
        const calls = [];
        let displayedFont;
        const context = createContext({ window: {} });
        const calculatorMode = await loadCalculatorMode(context);
        const source = await readFile(new URL('./settings.js', import.meta.url), 'utf8');
        const module = new SourceTextModule(source, { context });
        await module.link(() => new SyntheticModule(
            ['api', 'calculatorMode', 'cloneTemplate', 'loadTemplates', 'money', 'platform', 'runAction', 'setFontFamily', 'setFontSize', 'shell'],
            function () {
                this.setExport('calculatorMode', calculatorMode);
                this.setExport('money', String);
                this.setExport('api', async (url, options) => {
                    calls.push([url, options]);
                    return url === '/api/storage-paths' ? { data: '/data', backup: '/backup' }
                        : { calculator_mode: mode, font_family: 'Gulim', backup_retention_days: '15' };
                });
                this.setExport('cloneTemplate', () => page);
                this.setExport('loadTemplates', async () => ({}));
                this.setExport('platform', () => os);
                this.setExport('runAction', () => {});
                this.setExport('setFontFamily', (font) => { displayedFont = font; });
                this.setExport('setFontSize', () => {});
                this.setExport('shell', () => {});
            }, { context },
        ));
        await module.evaluate();
        await module.namespace.settings(1);
        assert.equal(windowsFontsRemoved, os === 'windows' ? 0 : 1);
        assert.equal(elements['calculator-mode'].value, mode === 'component' ? 'component' : 'system');
        assert.equal(elements['font-family'].value, os === 'windows' ? 'Gulim' : 'system-ui');
        if (os !== 'windows') assert.equal(elements['font-platform-note'].hidden, false);
        assert.equal(displayedFont, 'Gulim');
        assert.equal(calls.filter(([, options]) => options?.method === 'PUT').length, 0);
    }
});

async function setupAutoSave({ put = async () => {}, post = async () => ({}), backups = async () => [], target = async () => ({ database: 'C:\\data\\cashflow.sqlite' }), confirm = () => true, hasPassword = true } = {}) {
    const ids = [
        'data-path', 'backup-path', 'open-data-path', 'open-backup-path', 'settle-day',
        'app-password', 'calculator-mode', 'font-family', 'font-size', 'confirm-exit',
        'window-mode', 'backup-retention-days', 'password-status', 'clear-password',
        'manual-backup', 'manual-backup-status', 'manual-backup-error',
        'backup-selection', 'refresh-backups', 'validate-backup', 'prepare-restore', 'backup-validation-status', 'backup-validation-error',
    ];
    const elements = Object.fromEntries(ids.map((id) => [id, { value: '' }]));
    elements['backup-selection'].children = [];
    elements['backup-selection'].append = (element) => elements['backup-selection'].children.push(element);
    elements['backup-selection'].replaceChildren = () => { elements['backup-selection'].children = []; };
    const calls = [];
    const messages = [];
    const fonts = [];
    let shells = 0;
    const context = createContext({
        document: { createElement: () => ({}) },
        window: { ipc: { postMessage: (value) => messages.push(value) }, confirm },
    });
    const calculatorMode = await loadCalculatorMode(context);
    const module = new SourceTextModule(await readFile(new URL('./settings.js', import.meta.url), 'utf8'), { context });
    await module.link(() => new SyntheticModule(
        ['api', 'calculatorMode', 'cloneTemplate', 'loadTemplates', 'money', 'platform', 'runAction', 'setFontFamily', 'setFontSize', 'shell'],
        function () {
            this.setExport('api', async (url, options) => {
                if (options?.method === 'POST') return post(url, options);
                if (url === '/api/backups') return backups();
                if (url === '/api/backups/restore-target') return target();
                if (options?.method === 'PUT') {
                    const input = JSON.parse(options.body);
                    calls.push(input);
                    await put(input);
                    return {};
                }
                return url === '/api/storage-paths' ? { data: '/data', backup: '/backup' } : {
                    settle_day: '25', app_password: hasPassword ? '(설정됨)' : '',
                    calculator_mode: 'system', font_family: 'Gulim', font_size: '14',
                    confirm_exit: 'yes', window_mode: 'normal', backup_retention_days: '15',
                };
            });
            this.setExport('calculatorMode', calculatorMode);
            this.setExport('money', String);
            this.setExport('cloneTemplate', () => ({ querySelector: (selector) => elements[selector.slice(1)] }));
            this.setExport('loadTemplates', async () => ({}));
            this.setExport('platform', () => 'windows');
            this.setExport('runAction', (fn) => fn());
            this.setExport('setFontFamily', (value) => fonts.push(['family', value]));
            this.setExport('setFontSize', (value) => fonts.push(['size', value]));
            this.setExport('shell', () => { shells++; });
        }, { context },
    ));
    await module.evaluate();
    await module.namespace.settings(1);
    return { elements, calls, messages, fonts, context, shellCount: () => shells };
}

test('backup selection lists files and shows validation results without restoring', async () => {
    let response;
    const requests = [];
    const { elements } = await setupAutoSave({
        backups: async () => [{ name: 'cashflow-20261204.sqlite', modified: '2026-12-04T10:00:00Z', size: 1234 }],
        post: (url, options) => {
            requests.push([url, JSON.parse(options.body)]);
            return new Promise((resolve, reject) => { response = { resolve, reject }; });
        },
    });
    await elements['refresh-backups'].onclick();
    assert.match(elements['backup-selection'].children[1].textContent, /cashflow-20261204\.sqlite.*1234 bytes/);
    elements['backup-selection'].value = 'cashflow-20261204.sqlite';
    elements['backup-selection'].onchange();
    const validation = elements['validate-backup'].onclick();
    assert.equal(elements['backup-selection'].disabled, true);
    assert.deepEqual(requests, [['/api/backups/validate', { name: 'cashflow-20261204.sqlite' }]]);
    response.resolve({ ok: true });
    await validation;
    assert.match(elements['backup-validation-status'].textContent, /사전 검증 통과/);
    const invalid = elements['validate-backup'].onclick();
    response.reject(Error('손상된 파일'));
    await invalid;
    assert.match(elements['backup-validation-error'].textContent, /손상된 파일/);
    assert.equal(elements['backup-validation-error'].hidden, false);
    assert.equal(elements['backup-selection'].disabled, false);
});

test('restore preparation confirms the exact target before creating a snapshot', async () => {
    let accepted = false;
    let fail = false;
    let prompt;
    const calls = [];
    const { elements } = await setupAutoSave({
        backups: async () => [{ name: 'cashflow-20261204.sqlite', modified: '2026-12-04T10:00:00Z', size: 12 }],
        confirm: (message) => { prompt = message; return accepted; },
        post: async (url, options) => {
            calls.push([url, JSON.parse(options.body)]);
            if (url === '/api/backups/prepare-restore' && fail) throw Error('백업 생성 실패');
            return url === '/api/backups/validate' ? { ok: true } : { snapshot: 'D:\\backup\\safety.sqlite' };
        },
    });
    await elements['refresh-backups'].onclick();
    elements['backup-selection'].value = 'cashflow-20261204.sqlite';
    elements['backup-selection'].onchange();
    assert.equal(elements['prepare-restore'].disabled, true);
    await elements['validate-backup'].onclick();
    assert.equal(elements['prepare-restore'].disabled, false);
    await elements['prepare-restore'].onclick();
    assert.match(prompt, /C:\\data\\cashflow\.sqlite/);
    assert.match(prompt, /기존 데이터 전체가 교체/);
    assert.match(prompt, /설정과 화면 잠금 비밀번호/);
    assert.match(prompt, /지금은 복원하지 않고/);
    assert.equal(calls.length, 1);
    assert.equal(elements['prepare-restore'].disabled, false);
    accepted = true;
    await elements['prepare-restore'].onclick();
    assert.deepEqual(calls[1], ['/api/backups/prepare-restore', {
        name: 'cashflow-20261204.sqlite', database: 'C:\\data\\cashflow.sqlite',
    }]);
    assert.match(elements['backup-validation-status'].textContent, /안전 스냅샷 생성/);
    assert.match(elements['backup-validation-status'].textContent, /실제 복원 전 다시 확인/);
    assert.equal(elements['prepare-restore'].disabled, true);
    await elements['validate-backup'].onclick();
    fail = true;
    await elements['prepare-restore'].onclick();
    assert.match(elements['backup-validation-error'].textContent, /백업 생성 실패/);
    assert.equal(elements['backup-validation-error'].hidden, false);
    assert.equal(elements['prepare-restore'].disabled, true);
});

test('backup listing errors are visible and keep selection disabled', async () => {
    const { elements } = await setupAutoSave({ backups: async () => { throw Error('폴더 접근 실패'); } });
    await elements['refresh-backups'].onclick();
    assert.match(elements['backup-validation-error'].textContent, /폴더 접근 실패/);
    assert.equal(elements['backup-validation-error'].hidden, false);
    assert.equal(elements['backup-selection'].disabled, true);
    assert.equal(elements['validate-backup'].disabled, true);
    assert.equal(elements['refresh-backups'].disabled, false);
});

test('manual backup displays the path and failures without duplicate requests', async () => {
    let finish;
    let calls = 0;
    const { elements } = await setupAutoSave({
        post: (url) => {
            assert.equal(url, '/api/backups/manual');
            calls++;
            return new Promise((resolve, reject) => { finish = { resolve, reject }; });
        },
    });
    elements['app-password'].value = 'draft';
    const first = elements['manual-backup'].onclick();
    assert.equal(elements['manual-backup'].disabled, true);
    await elements['manual-backup'].onclick();
    assert.equal(calls, 1);
    finish.resolve({ path: 'D:\\backup\\cashflow-manual.sqlite' });
    await first;
    assert.equal(elements['manual-backup-status'].textContent, '백업 완료: D:\\backup\\cashflow-manual.sqlite');
    assert.equal(elements['manual-backup'].disabled, false);
    assert.equal(elements['app-password'].value, 'draft');
    const second = elements['manual-backup'].onclick();
    finish.reject(Error('권한 없음'));
    await second;
    assert.equal(elements['manual-backup-status'].textContent, '');
    assert.equal(elements['manual-backup-error'].textContent, '백업 실패: 권한 없음');
    assert.equal(elements['manual-backup-error'].hidden, false);
    assert.equal(elements['manual-backup'].disabled, false);
});

test('each setting saves on change without rebuilding the screen', async () => {
    const { elements, calls, messages, fonts, shellCount } = await setupAutoSave();
    const changes = [
        ['settle-day', 'settle_day', '12'],
        ['calculator-mode', 'calculator_mode', 'component'],
        ['font-family', 'font_family', 'Dotum'],
        ['font-size', 'font_size', '16'],
        ['confirm-exit', 'confirm_exit', 'no'],
        ['window-mode', 'window_mode', 'fullscreen'],
        ['backup-retention-days', 'backup_retention_days', '30'],
    ];
    elements['app-password'].value = 'draft';
    for (const [id, key, value] of changes) {
        elements[id].value = value;
        await elements[id].onchange();
        assert.deepEqual(calls.at(-1), { key, value });
    }
    assert.equal(elements['app-password'].value, 'draft');
    assert.equal(shellCount(), 1);
    assert.deepEqual(fonts.slice(-2), [['family', 'Dotum'], ['size', '16']]);
    assert.deepEqual(messages, ['window-mode:fullscreen']);
    await elements['app-password'].onchange();
    assert.deepEqual(calls.at(-1), { key: 'app_password', value: 'draft' });
    assert.equal(elements['app-password'].value, '');
    assert.equal(elements['clear-password'].hidden, false);
    await elements['clear-password'].onclick();
    assert.deepEqual(calls.at(-1), { key: 'app_password', value: '' });
    assert.equal(elements['clear-password'].hidden, true);
    assert.match(elements['password-status'].textContent, /설정되지 않았습니다/);
});

test('input Enter commits without interrupting IME composition', async () => {
    const { elements } = await setupAutoSave();
    for (const id of ['settle-day', 'app-password', 'backup-retention-days']) {
        let blurred = 0;
        let prevented = 0;
        elements[id].blur = () => { blurred++; };
        const event = { key: 'Enter', preventDefault() { prevented++; } };
        elements[id].onkeydown({ ...event, isComposing: true });
        elements[id].onkeydown({ ...event, keyCode: 229 });
        assert.equal(blurred, 0);
        elements[id].onkeydown(event);
        assert.equal(blurred, 1);
        assert.equal(prevented, 1);
    }
});

test('failed saves restore the last saved value and report the error', async () => {
    const { elements, calls, context } = await setupAutoSave({ put: async () => { throw Error('저장 실패'); } });
    elements['settle-day'].value = '29';
    await assert.rejects(elements['settle-day'].onchange(), /저장 실패/);
    assert.equal(elements['settle-day'].value, '25');
    elements['app-password'].value = 'new';
    await assert.rejects(elements['app-password'].onchange(), /저장 실패/);
    assert.equal(elements['app-password'].value, '');
    assert.equal(elements['clear-password'].hidden, false);
    context.window.ipc = null;
    elements['window-mode'].value = 'fullscreen';
    await assert.rejects(elements['window-mode'].onchange(), /창 모드/);
    assert.equal(elements['window-mode'].value, 'normal');
    assert.equal(calls.length, 2);
});

test('rapid changes save in order and older failures do not erase newer input', async () => {
    let release;
    const blocked = new Promise((resolve) => { release = resolve; });
    const { elements, calls } = await setupAutoSave({
        put: async ({ value }) => {
            if (value === '12') {
                await blocked;
                throw Error('첫 저장 실패');
            }
        },
    });
    elements['settle-day'].value = '12';
    const first = elements['settle-day'].onchange();
    elements['settle-day'].value = '13';
    const second = elements['settle-day'].onchange();
    await Promise.resolve();
    assert.equal(calls.length, 1);
    release();
    await assert.rejects(first, /첫 저장 실패/);
    await second;
    assert.deepEqual(calls.map(({ value }) => value), ['12', '13']);
    assert.equal(elements['settle-day'].value, '13');
});
