import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

const exportsByModule = {
    './lib.js': ['api', 'beginNavigation', 'setFontFamily', 'setFontSize', 'showError', 'runAction'],
    './pages/ledger.js': ['ledger'], './pages/accounts.js': ['accounts'],
    './pages/cards.js': ['cardPayment', 'cards'],
    './components/payment-method-manager.js': ['paymentMethodManager'],
    './pages/reports.js': ['monthlyReport', 'annualReport'],
    './pages/settings.js': ['settings'], './pages/categories.js': ['categories'],
    './pages/items.js': ['items'], './pages/search.js': ['search'],
    './components/calculator.js': ['openCalculator'],
};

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
            for (const name of names) this.setExport(name, name === 'api' ? () => new Promise(() => {}) : () => {});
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
            this.setExport(name, name === 'api' ? () => new Promise(() => {}) : () => {});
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
