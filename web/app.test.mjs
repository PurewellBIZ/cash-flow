import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

const exportsByModule = {
    './lib.js': ['api', 'beginNavigation', 'cloneTemplate', 'isCurrent', 'loadTemplates', 'platform', 'primaryModifier', 'setFontFamily', 'setFontSize', 'showAlert', 'showError', 'runAction'],
    './pages/ledger.js': ['ledger'], './pages/dashboard.js': ['dashboard'], './pages/calendar.js': ['calendar'], './pages/recurring.js': ['recurring'], './pages/accounts.js': ['accounts'],
    './pages/cards.js': ['cardPayment', 'cards'],
    './components/payment-method-manager.js': ['paymentMethodManager'],
    './pages/reports.js': ['monthlyReport', 'annualReport'],
    './pages/budgets.js': ['budgets'],
    './pages/settings.js': ['settings'], './pages/backups.js': ['backups'], './pages/categories.js': ['categories'],
    './pages/items.js': ['items'], './pages/search.js': ['search'],
    './components/calculator.js': ['openCalculator'],
    './components/modal.js': ['createModal'],
    './components/markdown-view.js': ['initMarkdownView'],
};

test('calendar update reports progress and completion', async () => {
    const calls = [];
    const status = {};
    const progress = {};
    const close = { focus() { calls.push('close-focus'); } };
    const dialog = { focus() { calls.push('dialog-focus'); } };
    const nodes = {
        '#calendar-update-status': status,
        '#calendar-update-progress': progress,
        '#calendar-update-close': close,
        '[role="dialog"]': dialog,
    };
    const overlay = { hidden: true, querySelector: (selector) => nodes[selector] };
    const trigger = { focus() { calls.push('restore-focus'); } };
    const document = {
        activeElement: trigger, addEventListener() {},
        querySelector: (selector) => selector === '#calendar-update' ? overlay : null,
    };
    const window = { ipc: { postMessage: (command) => calls.push(command) } };
    const context = createContext({ document, window });
    const module = new SourceTextModule(await readFile(new URL('./app.js', import.meta.url), 'utf8'), { context });
    await module.link((specifier) => new SyntheticModule(exportsByModule[specifier], function () {
        for (const name of exportsByModule[specifier]) {
            this.setExport(name, name === 'api' ? async (url) => url === '/api/unlock' ? { locked: false } : {}
                : name === 'beginNavigation' ? () => 1 : () => {});
        }
    }, { context }));
    await module.evaluate();
    await new Promise((resolve) => setImmediate(resolve));
    window.startCalendarUpdate();
    assert.ok(calls.includes('calendar-update'));
    window.calendarUpdateStarted();
    assert.equal(overlay.hidden, false);
    assert.equal(progress.hidden, false);
    assert.equal(close.hidden, true);
    window.calendarUpdateProgress(40, 100);
    assert.equal(progress.value, 40);
    assert.match(status.textContent, /40%/);
    window.calendarUpdateFinished({ inserted: 2, deleted: 3 });
    assert.equal(progress.hidden, true);
    assert.match(status.textContent, /기존 데이터 3건 삭제, 새 데이터 2건 추가/);
    close.onclick();
    assert.equal(overlay.hidden, true);
    assert.ok(calls.includes('restore-focus'));
    window.calendarUpdateStarted();
    window.calendarUpdateFinished({ error: '<오류>' });
    assert.match(status.textContent, /<오류>/);
});

test('startup and unlock both open the dashboard', async () => {
    for (const locked of [false, true]) {
        const calls = [];
        const password = { value: 'secret', focus() {}, select() {} };
        const message = {};
        const button = {};
        const form = {
            elements: { namedItem: () => password },
            querySelector: (selector) => selector === 'button' ? button : message,
        };
        const content = { querySelector: () => form };
        const app = { replaceChildren() {} };
        const document = {
            activeElement: {}, addEventListener() {},
            querySelector: (selector) => selector === '#app' ? app : { content: { cloneNode: () => content } },
        };
        const context = createContext({ document, window: {} });
        const source = await readFile(new URL('./app.js', import.meta.url), 'utf8');
        const module = new SourceTextModule(source, { context });
        await module.link((specifier) => new SyntheticModule(exportsByModule[specifier], function () {
            for (const name of exportsByModule[specifier]) {
                const value = name === 'api' ? async (url, options) => {
                    if (url === '/api/unlock') return options ? { ok: true } : { locked };
                    return {};
                } : name === 'beginNavigation' ? () => 1
                    : name === 'dashboard' ? () => { calls.push('dashboard'); }
                        : () => {};
                this.setExport(name, value);
            }
        }, { context }));
        await module.evaluate();
        await new Promise((resolve) => setImmediate(resolve));
        if (locked) {
            assert.deepEqual(calls, []);
            await form.onsubmit({ preventDefault() {} });
        }
        assert.deepEqual(calls, ['dashboard']);
    }
});

test('startup honors the selected first page and restores the recent page', async () => {
    for (const [settings, expected] of [
        [{ start_page: 'ledger' }, 'ledger'],
        [{ start_page: 'accounts' }, 'accounts'],
        [{ start_page: 'cards' }, 'cards'],
        [{ start_page: 'calendar' }, 'calendar'],
        [{ start_page: 'recent', last_page: 'cards' }, 'cards'],
        [{ start_page: 'recent', last_page: 'calendar' }, 'calendar'],
        [{ start_page: 'recent', last_page: 'report' }, 'dashboard'],
    ]) {
        const pages = [];
        const document = { activeElement: {}, addEventListener() {}, querySelector() { return {}; } };
        const context = createContext({ document, window: {} });
        const module = new SourceTextModule(await readFile(new URL('./app.js', import.meta.url), 'utf8'), { context });
        await module.link((specifier) => new SyntheticModule(exportsByModule[specifier], function () {
            for (const name of exportsByModule[specifier]) {
                const value = name === 'api' ? async (url) => url === '/api/unlock'
                    ? { locked: false } : settings
                    : name === 'beginNavigation' ? () => 1
                        : name === 'isCurrent' ? () => false
                            : name === (expected === 'report' ? 'monthlyReport' : expected)
                                ? (...args) => { pages.push(expected); }
                                : () => {};
                this.setExport(name, value);
            }
        }, { context }));
        await module.evaluate();
        await new Promise((resolve) => setImmediate(resolve));
        assert.deepEqual(pages, [expected]);
    }
});

test('recurring navigation does not replace the last restorable page', async () => {
    const calls = [];
    const messages = [];
    let version = 0;
    const document = { activeElement: {}, addEventListener() {}, querySelector() { return {}; } };
    const context = createContext({
        document,
        window: { ipc: { postMessage: (message) => messages.push(message) } },
    });
    const module = new SourceTextModule(
        await readFile(new URL('./app.js', import.meta.url), 'utf8'),
        { context },
    );
    await module.link((specifier) => new SyntheticModule(exportsByModule[specifier], function () {
        for (const name of exportsByModule[specifier]) {
            const value = name === 'api' ? async (url) => url === '/api/unlock'
                ? { locked: false } : { start_page: 'dashboard' }
                : name === 'beginNavigation' ? () => ++version
                    : name === 'isCurrent' ? () => true
                        : name === 'recurring' ? (...args) => { calls.push(args); }
                            : () => {};
            this.setExport(name, value);
        }
    }, { context }));
    await module.evaluate();
    await new Promise((resolve) => setImmediate(resolve));
    calls.length = 0;
    messages.length = 0;
    await context.window.go('recurring');
    await context.window.go('recurring-manage', '', '2026-09');
    assert.deepEqual(calls, [[2, '', false], [3, '2026-09', true]]);
    assert.deepEqual(messages, []);
});

test('accounts and card management redirect to account management when no accounts exist', async () => {
    let accountRows = [];
    let version = 0;
    const alerts = [];
    const pages = [];
    const messages = [];
    const document = { activeElement: {}, addEventListener() {}, querySelector() { return {}; } };
    const context = createContext({ document, window: { ipc: { postMessage: (message) => messages.push(message) } } });
    const source = await readFile(new URL('./app.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link((specifier) => new SyntheticModule(exportsByModule[specifier], function () {
        for (const name of exportsByModule[specifier]) {
            const value = name === 'api' ? async (url) => {
                if (url === '/api/unlock') return { locked: false };
                if (url === '/api/accounts') return accountRows;
                if (url === '/api/settings') return {};
                return {};
            } : name === 'beginNavigation' ? () => ++version
                : name === 'isCurrent' ? () => true
                : name === 'showAlert' ? async (message) => { alerts.push(message); }
                    : name === 'accounts' ? (...args) => { pages.push(['accounts', ...args]); }
                        : name === 'paymentMethodManager' ? (...args) => { pages.push(['manager', ...args]); }
                            : () => {};
            this.setExport(name, value);
        }
    }, { context }));
    await module.evaluate();
    await new Promise((resolve) => setImmediate(resolve));
    pages.length = 0;
    messages.length = 0;

    await context.window.go('accounts');
    await context.window.go('cards-manage');

    assert.deepEqual(alerts, [
        '등록된 통장이 없습니다. 통장을 먼저 추가해야 합니다.',
        '등록된 통장이 없습니다. 통장을 먼저 추가해야 합니다.',
    ]);
    assert.deepEqual(pages.map(([page, , type]) => [page, type]), [
        ['manager', 'accounts'],
        ['manager', 'accounts'],
    ]);
    assert.deepEqual(messages, ['current-page:accounts', 'current-page:accounts']);

    accountRows = [{ id: 1 }];
    await context.window.go('accounts', '1');
    await context.window.go('cards-manage', '2');
    assert.deepEqual(pages.slice(2).map(([page, , type]) => [page, type]), [
        ['accounts', '1'],
        ['manager', 'cards'],
    ]);
    assert.deepEqual(messages.slice(2), ['current-page:accounts', 'current-page:cards']);
    await context.window.go('search');
    assert.deepEqual(messages.slice(2), ['current-page:accounts', 'current-page:cards']);
    assert.equal(alerts.length, 2);
});

test('F12 marks only its synchronous submit, including button and row shortcuts', async () => {
    let keydown;
    let entryForm;
    const body = {};
    const document = {
        body,
        activeElement: null,
        addEventListener(_, handler) { keydown = handler; },
        querySelector(selector) { return selector === '#app' ? {} : entryForm; },
    };
    class Button {
        constructor() { this.dataset = {}; this.textContent = '저장하기'; }
        getClientRects() { return [1]; }
        closest() { return null; }
        click() { observed.push(this.dataset.shortcutSave); }
    }
    const observed = [];
    const button = new Button();
    const form = {
        querySelector() { return button; },
        requestSubmit(submitter) { observed.push(submitter.dataset.shortcutSave); },
    };
    button.form = form;
    entryForm = form;
    const context = createContext({ document, window: {}, HTMLButtonElement: Button });
    const source = await readFile(new URL('./app.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link((specifier) => {
        const names = exportsByModule[specifier];
        return new SyntheticModule(names, function () {
            for (const name of names) this.setExport(name, name === 'api' ? () => new Promise(() => {}) :
                name === 'platform' ? () => 'windows' :
                    name === 'primaryModifier' ? (event) => event.ctrlKey && !event.metaKey : () => {});
        }, { context });
    });
    await module.evaluate();
    const press = () => keydown({ key: 'F12', target: { closest() { return null; } }, preventDefault() {} });
    document.activeElement = { form, closest() { return null; } };
    press();
    assert.equal(observed.pop(), 'true');
    assert.equal(button.dataset.shortcutSave, undefined);
    context.window.saveActiveInput();
    assert.equal(observed.pop(), undefined);
    document.activeElement = button;
    press();
    assert.equal(observed.pop(), 'true');
    assert.equal(button.dataset.shortcutSave, undefined);
    document.activeElement = { closest(selector) { return selector === '.ledger-row' ? {} : null; } };
    press();
    assert.equal(observed.pop(), 'true');
    assert.equal(button.dataset.shortcutSave, undefined);
});

test('F8 opens the account transfer only outside a modal', async () => {
    let keydown;
    let clicks = 0;
    let trigger = { click() { clicks++; } };
    const document = {
        addEventListener(_, handler) { keydown = handler; },
        querySelector(selector) { return selector === '#account-transfer-trigger' ? trigger : {}; },
    };
    const context = createContext({ document, window: {} });
    const source = await readFile(new URL('./app.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link((specifier) => new SyntheticModule(exportsByModule[specifier], function () {
        for (const name of exportsByModule[specifier]) {
            this.setExport(name, name === 'api' ? () => new Promise(() => {}) :
                name === 'platform' ? () => 'windows' :
                    name === 'primaryModifier' ? (event) => event.ctrlKey && !event.metaKey : () => {});
        }
    }, { context }));
    await module.evaluate();
    const press = (modal = false) => {
        const event = {
            key: 'F8', target: { closest() { return modal; } },
            preventDefault() { this.defaultPrevented = true; },
        };
        keydown(event);
        return event.defaultPrevented;
    };
    assert.equal(press(), true);
    assert.equal(clicks, 1);
    assert.equal(press(true), undefined);
    trigger = null;
    assert.equal(press(), undefined);
    assert.equal(clicks, 1);
});

test('non-Windows F5 and F11 honor IME and request the native window toggle', async () => {
    let keydown;
    const messages = [];
    let system = 'linux';
    const document = { addEventListener(_, handler) { keydown = handler; }, querySelector() { return {}; } };
    const context = createContext({ document, window: { ipc: { postMessage: (value) => messages.push(value) } } });
    const source = await readFile(new URL('./app.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link((specifier) => new SyntheticModule(exportsByModule[specifier], function () {
        for (const name of exportsByModule[specifier]) {
            this.setExport(name, name === 'api' ? () => new Promise(() => {}) :
                name === 'platform' ? () => system :
                    name === 'runAction' ? (action) => action() : () => {});
        }
    }, { context }));
    await module.evaluate();
    const press = (key, extra = {}) => {
        const event = { key, target: { closest() { return false; } },
            preventDefault() { this.prevented = true; }, ...extra };
        keydown(event);
        return event.prevented;
    };
    for (system of ['linux', 'macos']) {
        assert.equal(press('F5'), true);
        assert.equal(press('F11'), true);
        assert.equal(press('F11', { isComposing: true }), undefined);
        assert.equal(press('F11', { ctrlKey: true }), undefined);
    }
    assert.deepEqual(messages, ['window-mode:toggle', 'window-mode:toggle']);
});

test('date shortcuts use the current transaction screen buttons and respect modal and key state', async () => {
    let keydown;
    let screen = 'ledger';
    let system = 'windows';
    let modal = false;
    const clicked = [];
    const buttons = new Map([-12, -1, 1, 12].map((offset) => [offset, { click: () => clicked.push(offset) }]));
    const document = {
        addEventListener(_, handler) { keydown = handler; },
        querySelector(selector) {
            if (selector === '.modal-backdrop:not([hidden])') return modal ? {} : null;
            if (!selector.startsWith('#app .transaction-wrap')) return {};
            if (screen === 'other') return null;
            const type = screen === 'cards' ? '.card-month-tools' : '.date-picker';
            const match = selector.match(/data-month-offset="(-?\d+)"/);
            return selector.includes(type) && match ? buttons.get(Number(match[1])) : null;
        },
    };
    const context = createContext({ document, window: {} });
    const source = await readFile(new URL('./app.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link((specifier) => new SyntheticModule(exportsByModule[specifier], function () {
        for (const name of exportsByModule[specifier]) {
            this.setExport(name, name === 'api' ? () => new Promise(() => {}) :
                name === 'platform' ? () => system :
                    name === 'primaryModifier' ? (event) => system === 'macos'
                        ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey : () => {});
        }
    }, { context }));
    await module.evaluate();
    const press = (key, options = {}) => {
        const event = {
            key, ctrlKey: true, target: { closest() { return false; } },
            preventDefault() { this.prevented = true; }, ...options,
        };
        keydown(event);
        return event.prevented;
    };
    for (screen of ['ledger', 'accounts', 'cards']) {
        for (const [key, options, offset] of [
            [',', { code: 'Comma' }, -1], ['.', { code: 'Period' }, 1],
            ['[', {}, -12], [']', {}, 12],
            [',', {}, -1], ['.', {}, 1],
        ]) {
            assert.equal(press(key, options), true);
            assert.equal(clicked.pop(), offset);
        }
    }
    buttons.get(-12).disabled = true;
    assert.equal(press('['), true);
    assert.equal(clicked.length, 0);
    for (const options of [{ isComposing: true }, { keyCode: 229 }, { altKey: true }, { metaKey: true }, { shiftKey: true }, { defaultPrevented: true }]) {
        assert.equal(press('[', options), undefined);
    }
    assert.equal(press('<', { shiftKey: true, code: 'Comma' }), undefined);
    assert.equal(press('>', { shiftKey: true, code: 'Period' }), undefined);
    modal = true;
    assert.equal(press(']'), undefined);
    modal = false;
    assert.equal(press(']', { target: { closest: () => true } }), undefined);
    screen = 'other';
    assert.equal(press(']'), undefined);
    assert.equal(clicked.length, 0);
    screen = 'ledger';
    system = 'macos';
    assert.equal(press(',', { ctrlKey: false, metaKey: true }), true);
    assert.equal(clicked.pop(), -1);
    assert.equal(press(','), undefined);
    system = 'linux';
    assert.equal(press(',', { ctrlKey: false, metaKey: true }), undefined);
    assert.equal(press(','), true);
    assert.equal(clicked.pop(), -1);
});

test('opening transaction pages requests focus for the current navigation', async () => {
    const active = {};
    const calls = [];
    const document = { activeElement: active, addEventListener() {}, querySelector() { return {}; } };
    const context = createContext({ document, window: {} });
    const source = await readFile(new URL('./app.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link((specifier) => new SyntheticModule(exportsByModule[specifier], function () {
        for (const name of exportsByModule[specifier]) {
            const value = name === 'api' ? async (url) => url === '/api/unlock' ? { locked: false } : {}
                : name === 'beginNavigation' ? () => 1
                : ['ledger', 'accounts', 'cards'].includes(name) ? (...args) => { calls.push([name, args]); }
                : () => {};
            this.setExport(name, value);
        }
    }, { context }));
    await module.evaluate();
    await new Promise((resolve) => setImmediate(resolve));
    calls.length = 0;
    await context.window.go('ledger');
    await context.window.go('accounts', '7');
    await context.window.go('cards', '8');
    assert.deepEqual(calls.map(([name]) => name), ['ledger', 'accounts', 'cards']);
    assert.equal(calls[0][1][2].active, active);
    assert.equal(calls[1][1][2].active, active);
    assert.equal(calls[2][1][3].active, active);
});

test('about menu opens one modal with build details without navigating', async () => {
    let opened;
    let apiCalls = 0;
    let navigationCalls = 0;
    let noticeClick;
    let defaultPrevented = false;
    const messages = [];
    const templateNames = [];
    const fields = Object.fromEntries(['name', 'version', 'build-date', 'author', 'copyright', 'license', 'notice'].map((name) => [`#about-${name}`, {}]));
    const noticeView = {};
    fields['#about-notice'].querySelector = () => noticeView;
    let scrollOptions;
    let stopped = false;
    const content = {};
    const heading = {};
    const noticeLink = { addEventListener: (type, handler) => { assert.equal(type, 'click'); noticeClick = handler; } };
    const about = {
        querySelector: (selector) => selector === '.about-heading' ? heading
            : selector === '.about-content' ? content
                : selector === '#about-open-source-notices' ? noticeLink : fields[selector],
    };
    const app = { isConnected: true, append(element) { this.modal = element; } };
    const trigger = { isConnected: true, focus() {} };
    const document = {
        activeElement: trigger,
        addEventListener() {},
        querySelector(selector) { return selector === '#app' ? app : null; },
    };
    const context = createContext({
        document,
        window: { ipc: { postMessage: (message) => messages.push(message) } },
    });
    const source = await readFile(new URL('./app.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link((specifier) => new SyntheticModule(exportsByModule[specifier], function () {
        for (const name of exportsByModule[specifier]) {
            const value = name === 'api' ? async (url) => {
                if (url === '/api/unlock') return { locked: false };
                if (url === '/api/about') {
                    apiCalls++;
                    return { name: 'Cash Flow', version: '0.1.0', build_timestamp: '1704067200', license: 'MIT', author: 'NeoGenius', copyright: '권리자', notice: '테스트 주의사항' };
                }
                return {};
            } : name === 'beginNavigation' ? () => { navigationCalls++; return 1; }
                : name === 'loadTemplates' ? async (name) => { templateNames.push(name); return {}; }
                    : name === 'cloneTemplate' ? (_, id) => { assert.equal(id, 'about'); return about; }
                    : name === 'initMarkdownView' ? (view, options) => {
                        assert.equal(view, noticeView);
                        scrollOptions = options;
                        return () => { stopped = true; };
                    }
                    : name === 'runAction' ? (action) => action()
                        : name === 'createModal' ? (_, options) => {
                            opened = options;
                            return { element: { remove() {} }, dialog: { classList: { add() {} } }, open() {} };
                        }
                            : () => {};
            this.setExport(name, value);
        }
    }, { context }));
    await module.evaluate();
    await new Promise((resolve) => setImmediate(resolve));
    navigationCalls = 0;
    context.window.openAbout();
    context.window.openAbout();
    await new Promise((resolve) => setImmediate(resolve));
    assert.equal(apiCalls, 1);
    assert.equal(navigationCalls, 0);
    assert.equal(opened.heading, heading);
    assert.equal(opened.trigger, trigger);
    assert.ok(templateNames.includes('components/about'));
    assert.equal(opened.content, content);
    assert.equal(fields['#about-name'].textContent, 'Cash Flow');
    assert.equal(fields['#about-version'].textContent, '0.1.0');
    assert.match(fields['#about-build-date'].textContent, /.+/);
    assert.equal(fields['#about-author'].textContent, 'NeoGenius');
    assert.equal(fields['#about-copyright'].textContent, '권리자');
    assert.equal(fields['#about-license'].textContent, 'MIT');
    assert.equal(fields['#about-notice'].innerHTML, '테스트 주의사항');
    assert.equal(scrollOptions.initialDelayMs, 5000);
    assert.equal(scrollOptions.linesPerSecond, 0.5);
    noticeClick({ preventDefault() { defaultPrevented = true; } });
    await new Promise((resolve) => setImmediate(resolve));
    assert.equal(defaultPrevented, true);
    assert.deepEqual(messages, ['open-third-party-notices']);
    opened.onClose();
    assert.equal(stopped, true);
});
