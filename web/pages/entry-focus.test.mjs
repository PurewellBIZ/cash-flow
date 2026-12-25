import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

async function setup(screen, { openFocus = false, changeFocus = false, isCurrent = true } = {}) {
    let displayed;
    let action;
    let saveGate = Promise.resolve();
    const ledgerGates = new Map();
    let current = isCurrent;
    const originalFocus = {};
    const otherFocus = {};
    const document = { activeElement: originalFocus };
    const context = createContext({
        document,
        window: { scrollX: 0, scrollY: 0, scrollTo() {} },
        Option: class {},
        URLSearchParams,
        FormData: class {
            constructor(form) { this.form = form; }
            get(name) { return this.form.fields[name]?.value ?? ''; }
        },
    });
    const element = () => ({
        value: '', hidden: false, disabled: false, isConnected: true,
        dataset: {}, classList: { toggle() {} },
        setAttribute() {},
        append() {}, replaceChildren() {}, checkValidity() { return true; },
    });
    const makePage = () => {
        const fields = Object.fromEntries(
            ['id', 'date', 'used_date', 'pay_date', 'installments', 'title', 'memo', 'category_code', 'amount']
                .map((name) => [name, element()]),
        );
        fields.amount.value = '100';
        fields.save_to_ledger = Object.assign(element(), { checked: true });
        const controls = new Map();
        const form = {
            fields, isConnected: false, elements: { namedItem: (name) => fields[name] },
            querySelector(selector) {
                if (!controls.has(selector)) controls.set(selector, element());
                return controls.get(selector);
            },
            reset() {},
        };
        const nodes = new Map([
            ['#ledger-form', form], ['#account-entry-form', form], ['#card-charge-form', form],
        ]);
        return {
            form,
            querySelector(selector) {
                if (!nodes.has(selector)) nodes.set(selector, element());
                return nodes.get(selector);
            },
        };
    };
    const api = async (url, options) => {
        if (options) {
            await saveGate;
            return { count: 1 };
        }
        if (ledgerGates.has(url)) await ledgerGates.get(url);
        if (changeFocus) document.activeElement = otherFocus;
        if (url === '/api/items') return { items: [] };
        if (url === '/api/categories') return [];
        if (url === '/api/accounts') return [{ id: 1, balance: '0' }];
        if (url.startsWith('/api/accounts/1?')) return { rows: [] };
        if (url === '/api/cards') return [{ id: 1, pay_day: '' }];
        if (url.startsWith('/api/cards/1/charges?')) return { rows: [], payment: null, undatedCount: 0 };
        return { rows: [], period: { start: '2026-01-01', last: '2026-01-31' }, income: '0', expense: '0', balance: '0' };
    };
    const modules = {
        '../lib.js': {
            api, cloneTemplate: makePage, loadTemplates: async () => ({}), money: String, monthShortcutTitle: () => '',
            runAction(fn) { action = fn(); return action; },
            shell(_, page) {
                if (!current) return false;
                if (displayed) displayed.form.isConnected = false;
                displayed = page;
                page.form.isConnected = true;
                return true;
            },
            shortDate: String, showError(error) { throw error; }, showAlert: async () => {},
            attachEnterNavigation() {}, attachSelectWheel() {}, setNavigationGuard() {},
            state: { from: '2026-01-01', edit: null },
        },
        '../components/amount-input.js': {
            attachAmountInput: () => ({ setValue() {}, setLabel() {} }),
        },
        '../components/category-picker.js': {
            attachCategoryPicker: () => ({ setValue() {} }), requireCategory: () => '11',
        },
        '../components/item-autocomplete.js': {
            attachItemAutocomplete(page) {
                const input = { focus() { document.activeElement = input; } };
                page.itemInput = input;
                return { input, setTemplates() {}, setValue() {} };
            },
        },
        '../components/date-picker.js': { attachDatePicker(page, _, { onChange }) { page.changeDate = onChange; } },
        '../components/row-selection.js': { attachRowSelection() {} },
        '../components/modal.js': { createModal() {} },
        '../lib/card-charges.js': {
            daysUntilPayment: () => null, nextCardPayDate: () => '', shiftMonth: (month) => month,
        },
    };
    const cardCharges = new SourceTextModule(
        await readFile(new URL('../lib/card-charges.js', import.meta.url), 'utf8'),
        { context },
    );
    await cardCharges.link(() => {});
    await cardCharges.evaluate();
    modules['../lib/card-charges.js'] = cardCharges.namespace;
    const source = await readFile(new URL(`./${screen}.js`, import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link((specifier) => new SyntheticModule(Object.keys(modules[specifier]), function () {
        for (const [name, value] of Object.entries(modules[specifier])) this.setExport(name, value);
    }, { context }));
    await module.evaluate();
    const focus = openFocus ? { active: originalFocus } : null;
    const args = screen === 'ledger' ? [1, null, focus]
        : screen === 'accounts' ? [1, '', focus] : [1, '', true, focus];
    await module.namespace[screen](...args);
    return {
        get page() { return displayed; },
        get action() { return action; },
        document,
        originalFocus,
        otherFocus,
        set saveGate(value) { saveGate = value; },
        set current(value) { current = value; },
        ledgerGates,
        save(shortcut = true) {
            displayed.form.onsubmit({
                preventDefault() {},
                submitter: { dataset: shortcut ? { shortcutSave: 'true' } : {} },
            });
            return action;
        },
    };
}

test('ledger ignores older responses after rapid date changes', async () => {
    const app = await setup('ledger');
    let finishOlder;
    let finishNewer;
    app.ledgerGates.set('/api/ledger?from=2026-02-01', new Promise((resolve) => { finishOlder = resolve; }));
    app.ledgerGates.set('/api/ledger?from=2026-03-01', new Promise((resolve) => { finishNewer = resolve; }));
    app.page.changeDate('2026-02-01');
    const older = app.action;
    app.page.changeDate('2026-03-01');
    const newer = app.action;
    finishNewer();
    await newer;
    const newestPage = app.page;
    finishOlder();
    await older;
    assert.equal(app.page, newestPage);
});

test('card year buttons change the payment month and respect date limits', async () => {
    const app = await setup('cards');
    const setMonth = async (month) => {
        const input = app.page.querySelector('#pay-month');
        input.value = month;
        input.onchange();
        await app.action;
    };
    await setMonth('2026-02');
    app.page.querySelector('#pay-year-previous').onclick();
    await app.action;
    assert.equal(app.page.querySelector('#pay-month').value, '2025-02');
    app.page.querySelector('#pay-year-next').onclick();
    await app.action;
    assert.equal(app.page.querySelector('#pay-month').value, '2026-02');
    await setMonth('0001-02');
    assert.equal(app.page.querySelector('#pay-year-previous').disabled, true);
    assert.equal(app.page.querySelector('#pay-month-previous').disabled, false);
    await setMonth('9999-11');
    assert.equal(app.page.querySelector('#pay-year-next').disabled, true);
    assert.equal(app.page.querySelector('#pay-month-next').disabled, false);
});

for (const screen of ['ledger', 'accounts', 'cards']) {
    test(`${screen} focuses item on navigation only if focus and page remain current`, async () => {
        const app = await setup(screen, { openFocus: true });
        assert.equal(app.document.activeElement, app.page.itemInput);

        const moved = await setup(screen, { openFocus: true, changeFocus: true });
        assert.equal(moved.document.activeElement, moved.otherFocus);

        const stale = await setup(screen, { openFocus: true, isCurrent: false });
        assert.equal(stale.page, undefined);
        assert.equal(stale.document.activeElement, stale.originalFocus);
    });

    test(`${screen} focuses item after F12 save without stealing later focus`, async () => {
        const app = await setup(screen);
        const oldForm = app.page.form;
        app.document.activeElement = oldForm.fields.memo;
        await app.save();
        assert.notEqual(app.page.form, oldForm);
        assert.equal(app.document.activeElement, app.page.itemInput);

        app.document.activeElement = app.page.form.fields.memo;
        const prior = app.document.activeElement;
        await app.save(false);
        assert.equal(app.document.activeElement, prior);

        let finish;
        app.saveGate = new Promise((resolve) => { finish = resolve; });
        app.document.activeElement = app.page.form.fields.memo;
        const pending = app.save();
        const other = {};
        app.document.activeElement = other;
        finish();
        await pending;
        assert.equal(app.document.activeElement, other);

        app.saveGate = Promise.reject(Error('save failed'));
        await assert.rejects(app.save(), /save failed/);
        assert.equal(app.document.activeElement, other);

        app.saveGate = Promise.resolve();
        app.document.activeElement = app.page.form.fields.memo;
        const previousFocus = app.document.activeElement;
        app.current = false;
        await app.save();
        assert.equal(app.document.activeElement, previousFocus);
    });
}
