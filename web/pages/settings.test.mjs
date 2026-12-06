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

test('backup retention and folder buttons exist only in backup management', async () => {
    const html = await readFile(new URL('./settings.html', import.meta.url), 'utf8');
    const backups = await readFile(new URL('./backups.html', import.meta.url), 'utf8');
    assert.doesNotMatch(html, /backup-retention-days|data-path|backup-path|open-data-path|open-backup-path/);
    assert.match(backups, /id="backup-retention-days"/);
    assert.match(backups, /<button type="button" id="open-data-path">데이터 저장 경로 열기<\/button>/);
    assert.match(backups, /<button type="button" id="open-backup-path">백업 경로 열기<\/button>/);
    assert.doesNotMatch(backups, /id="(?:data-path|backup-path)"/);
    assert.ok(html.indexOf('id="settle-day"') < html.indexOf('id="start-page"'));
    assert.match(html, /id="start-page"><option value="dashboard">요약 \(기본값\)<\/option><option value="ledger">가계부<\/option><option value="accounts">통장<\/option><option value="cards">카드<\/option><option value="calendar">달력<\/option><option value="recent">최근 사용한 페이지 \(종료할 때 저장\)<\/option>/);
    assert.match(html, /<option value="system">시스템 계산기<\/option><option value="component">내장 계산기<\/option>/);
    assert.match(html, /id="calendar-update-button" type="button">휴일 JSON 가져오기<\/button>/);
    assert.doesNotMatch(html, /id="save-/);
    assert.doesNotMatch(html, /id="(?:manual-backup|backup-selection|refresh-backups|validate-backup|prepare-restore|backup-validation-status|backup-validation-error)"/);
});

test('settings use system for unknown calculator values without rewriting them', async () => {
    const cases = ['windows', 'macos', 'linux'].flatMap((os) =>
        ['windows', 'invalid', '', null, undefined, 'system', 'component'].map((mode) => [os, mode]));
    for (const [os, mode] of cases) {
        const ids = [
            'settle-day',
            'start-page', 'app-password', 'calculator-mode', 'font-family', 'font-size', 'confirm-exit',
            'window-mode', 'password-status', 'clear-password', 'font-platform-note', 'calendar-update-button',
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
            ['api', 'calculatorMode', 'cloneTemplate', 'loadTemplates', 'platform', 'runAction', 'setFontFamily', 'setFontSize', 'shell'],
            function () {
                this.setExport('calculatorMode', calculatorMode);
                this.setExport('api', async (url, options) => {
                    calls.push([url, options]);
                    return { calculator_mode: mode, font_family: 'Gulim' };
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

async function setupAutoSave({ put = async () => {}, hasPassword = true } = {}) {
    const ids = [
        'settle-day',
        'start-page', 'app-password', 'calculator-mode', 'font-family', 'font-size', 'confirm-exit',
        'window-mode', 'password-status', 'clear-password', 'calendar-update-button',
    ];
    const elements = Object.fromEntries(ids.map((id) => [id, { value: '' }]));
    const calls = [];
    const messages = [];
    const fonts = [];
    let shells = 0;
    const context = createContext({ window: { ipc: { postMessage: (value) => messages.push(value) } } });
    const calculatorMode = await loadCalculatorMode(context);
    const module = new SourceTextModule(await readFile(new URL('./settings.js', import.meta.url), 'utf8'), { context });
    await module.link(() => new SyntheticModule(
        ['api', 'calculatorMode', 'cloneTemplate', 'loadTemplates', 'platform', 'runAction', 'setFontFamily', 'setFontSize', 'shell'],
        function () {
            this.setExport('api', async (url, options) => {
                if (options?.method === 'PUT') {
                    const input = JSON.parse(options.body);
                    calls.push(input);
                    await put(input);
                    return {};
                }
                return {
                    settle_day: '25', start_page: 'dashboard', app_password: hasPassword ? '(설정됨)' : '',
                    calculator_mode: 'system', font_family: 'Gulim', font_size: '14',
                    confirm_exit: 'yes', window_mode: 'normal',
                };
            });
            this.setExport('calculatorMode', calculatorMode);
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

test('each setting saves on change without rebuilding the screen', async () => {
    const { elements, calls, messages, fonts, shellCount } = await setupAutoSave();
    const changes = [
        ['settle-day', 'settle_day', '12'],
        ['start-page', 'start_page', 'recent'],
        ['calculator-mode', 'calculator_mode', 'component'],
        ['font-family', 'font_family', 'Dotum'],
        ['font-size', 'font_size', '16'],
        ['confirm-exit', 'confirm_exit', 'no'],
        ['window-mode', 'window_mode', 'fullscreen'],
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

test('calendar update button starts the file selection flow', async () => {
    const { elements, context, calls } = await setupAutoSave();
    let started = 0;
    context.window.startCalendarUpdate = () => { started++; };
    elements['calendar-update-button'].onclick();
    assert.equal(started, 1);
    assert.equal(calls.length, 0);
});

test('input Enter commits without interrupting IME composition', async () => {
    const { elements } = await setupAutoSave();
    for (const id of ['settle-day', 'app-password']) {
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
