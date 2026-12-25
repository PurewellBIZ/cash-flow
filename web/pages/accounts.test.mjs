import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

async function setup(rows = [], fetchAccount = null) {
    let page;
    let displayed;
    let action;
    let selection;
    const calls = [];
    const context = createContext({
        Option: class { constructor(text, value) { this.text = text; this.value = value; } },
        FormData: class {
            constructor(form) { this.form = form; }
            get(name) { return this.form.fields[name].value; }
        },
        window: {},
    });
    const source = await readFile(new URL('./accounts.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link((specifier) => {
        const exports = {
            '../lib.js': {
                api: async (url, options) => {
                    if (options) {
                        calls.push({ url, method: options.method, body: JSON.parse(options.body) });
                        return {};
                    }
                    if (url === '/api/accounts') return [{ id: 1, balance: '0' }];
                    if (fetchAccount && url.startsWith('/api/accounts/')) return fetchAccount(url);
                    if (url.startsWith('/api/accounts/1?')) return { rows };
                    if (url === '/api/categories') return [];
                    if (url === '/api/items') return { items: [] };
                    return { period: { start: '2026-01-01', last: '2026-01-31' }, income: 0, expense: 0, balance: 0 };
                },
                cloneTemplate: (_, name) => {
                    if (name === 'row') {
                        const fields = new Map();
                        return { firstElementChild: {
                            dataset: {}, classList: { toggle() {} },
                            querySelector(selector) {
                                if (!fields.has(selector)) fields.set(selector, {});
                                return fields.get(selector);
                            },
                        } };
                    }
                    const fields = Object.fromEntries(['id', 'date', 'title', 'memo', 'category_code', 'amount'].map((name) => [name, { value: '' }]));
                    fields.save_to_ledger = { checked: true };
                    const controls = new Map([['#account-entry-ledger-option', { hidden: false }]]);
                    const form = {
                        fields, elements: { namedItem: (name) => fields[name] },
                        querySelector(selector) {
                            if (!controls.has(selector)) controls.set(selector, {});
                            return controls.get(selector);
                        },
                        reset() { for (const field of Object.values(fields)) if ('value' in field) field.value = ''; },
                    };
                    const elements = new Map([
                        ['#account-entry-form', form],
                        ['#account-select', { append() {} }],
                        ['tbody', { replaceChildren() {}, append() {} }],
                    ]);
                    page = {
                        form,
                        querySelector(selector) {
                            if (!elements.has(selector)) elements.set(selector, {});
                            return elements.get(selector);
                        },
                    };
                    return page;
                },
                attachEnterNavigation() {}, attachSelectWheel() {},
                loadTemplates: async () => ({}), money: String,
                runAction: (fn) => { action = fn(); return action; },
                shell(_, nextPage) { displayed = nextPage; }, shortDate: (date) => date || '', showError: (error) => { throw error; },
                state: { from: '2026-01-01' },
            },
            '../components/amount-input.js': {
                attachAmountInput: (_, __, options) => {
                    page.changeAmount = (value) => {
                        page.form.fields.amount.value = value;
                        options.onChange(value);
                    };
                    return {
                        setValue(value) { page.form.fields.amount.value = value; },
                        setLabel(value) { page.amountLabel = value; },
                    };
                },
            },
            '../components/category-picker.js': {
                requireCategory: (form) => {
                    const code = form.fields.category_code.value;
                    if (!code) throw Error('계정과목을 선택해야 합니다.');
                    return code;
                },
                attachCategoryPicker: (_, __, ___, ____, _____, onChange) => {
                    page.chooseCategory = (code) => {
                        page.form.fields.category_code.value = code;
                        onChange(code);
                    };
                    return { setValue: page.chooseCategory };
                },
            },
            '../components/item-autocomplete.js': {
                attachItemAutocomplete: () => ({
                    input: { focus() {} }, setTemplates() {},
                    setValue(value) { page.form.fields.title.value = value; },
                }),
            },
            '../components/date-picker.js': { attachDatePicker() {} },
            '../components/row-selection.js': { attachRowSelection: (_, options) => { selection = options; } },
            '../components/modal.js': { createModal() {} },
        }[specifier];
        return new SyntheticModule(Object.keys(exports), function () {
            for (const [name, value] of Object.entries(exports)) this.setExport(name, value);
        }, { context });
    });
    await module.evaluate();
    await module.namespace.accounts(1);
    return {
        get page() { return page; },
        get displayed() { return displayed; },
        calls,
        open(id, version = 1) { return module.namespace.accounts(version, id); },
        select(row) { selection.onSingleSelect({ dataset: { id: String(row.id) } }); },
        duplicate(row) { selection.onDuplicate(row); },
        async save() {
            page.form.onsubmit({ preventDefault() {} });
            await action;
            return calls.at(-1);
        },
    };
}

test('account empty message follows the selected account transactions', async () => {
    const empty = await setup();
    assert.equal(empty.page.querySelector('#account-empty').hidden, false);
    const populated = await setup([{ id: 1, deposit: '0', withdrawal: '1' }]);
    assert.equal(populated.page.querySelector('#account-empty').hidden, true);
});

test('older account responses and errors cannot replace the latest selection', async () => {
    const pending = new Map();
    const app = await setup([], (url) => {
        if (url.startsWith('/api/accounts/1?')) return { rows: [] };
        return new Promise((resolve, reject) => pending.set(url.split('/')[3].split('?')[0], { resolve, reject }));
    });
    const older = app.open('2');
    await new Promise((resolve) => setImmediate(resolve));
    const newer = app.open('3');
    await new Promise((resolve) => setImmediate(resolve));
    pending.get('3').resolve({ rows: [] });
    await newer;
    let latest = app.displayed;
    pending.get('2').resolve({ rows: [] });
    await older;
    assert.equal(app.displayed, latest);
    assert.equal(app.displayed.querySelector('#account-select').value, '3');

    const failing = app.open('4');
    await new Promise((resolve) => setImmediate(resolve));
    const final = app.open('5');
    await new Promise((resolve) => setImmediate(resolve));
    pending.get('5').resolve({ rows: [] });
    await final;
    latest = app.displayed;
    pending.get('4').reject(Error('obsolete request'));
    await failing;
    assert.equal(app.displayed, latest);
    assert.equal(app.displayed.querySelector('#account-select').value, '5');
});

test('category determines the deposit or withdrawal on new entries', async () => {
    for (const [code, deposit, withdrawal, label] of [
        ['01', '40180', '0', '입금액'],
        ['51', '0', '40180', '출금액'],
    ]) {
        const app = await setup();
        app.page.chooseCategory(code);
        assert.equal(app.page.amountLabel, label);
        app.page.form.fields.amount.value = '40,180';
        const call = await app.save();
        assert.equal(call.method, 'POST');
        assert.equal(call.body.deposit, deposit);
        assert.equal(call.body.withdrawal, withdrawal);
        assert.equal(call.body.category_code, code);
        assert.equal(call.body.save_to_ledger, true);
    }
});

test('new account entries can opt out of saving to the ledger', async () => {
    const app = await setup();
    app.page.chooseCategory('11');
    app.page.form.fields.save_to_ledger.checked = false;
    const call = await app.save();
    assert.equal(call.body.save_to_ledger, false);
});

test('new account entries keep their date after save and reset on navigation', async () => {
    const app = await setup();
    const date = '2020-03-14';
    app.page.form.fields.date.value = date;
    app.page.chooseCategory('11');
    await app.save();
    assert.equal(app.page.form.fields.date.value, date);

    await app.open('1', 1);
    assert.equal(app.page.form.fields.date.value, date);
    await app.open('1', 2);
    assert.notEqual(app.page.form.fields.date.value, date);
});

test('editing preserves mismatched legacy amounts until category or amount changes', async () => {
    const row = { id: 7, date: '2026-01-01', title: '기존', deposit: '100', withdrawal: '200', category_code: '01' };
    const app = await setup([row]);
    app.select(row);
    assert.equal(app.page.form.querySelector('#account-entry-ledger-option').hidden, true);
    assert.equal(app.page.form.fields.save_to_ledger.checked, false);
    assert.equal(app.page.form.fields.amount.value, '100');
    assert.equal(app.page.form.querySelector('#account-entry-warning').hidden, false);
    let call = await app.save();
    assert.equal(call.body.deposit, '100');
    assert.equal(call.body.withdrawal, '200');
    assert.notEqual(app.page.form.fields.date.value, row.date);

    app.select(row);
    app.page.chooseCategory('51');
    assert.equal(app.page.amountLabel, '출금액');
    call = await app.save();
    assert.equal(call.method, 'PUT');
    assert.equal(call.body.deposit, '0');
    assert.equal(call.body.withdrawal, '100');
});

test('editing a mismatched withdrawal displays it and applies the category when the amount changes', async () => {
    const row = { id: 8, date: '2026-01-01', title: '기존', deposit: '0', withdrawal: '200', category_code: '01' };
    const app = await setup([row]);
    app.select(row);
    assert.equal(app.page.form.fields.amount.value, '200');
    app.page.changeAmount('300');
    const call = await app.save();
    assert.equal(call.body.deposit, '300');
    assert.equal(call.body.withdrawal, '0');
});

test('uncategorized transfer entries can be edited without changing their direction', async () => {
    for (const [deposit, withdrawal] of [['0', '200'], ['200', '0']]) {
        const row = { id: 9, date: '2026-01-01', title: '이체', deposit, withdrawal };
        const app = await setup([row]);
        app.select(row);
        const unchanged = await app.save();
        assert.equal(unchanged.body.deposit, deposit);
        assert.equal(unchanged.body.withdrawal, withdrawal);
        assert.equal(unchanged.body.category_code, '');

        app.select(row);
        app.page.changeAmount('300');
        const changed = await app.save();
        assert.equal(changed.body.deposit, deposit === '0' ? '0' : '300');
        assert.equal(changed.body.withdrawal, withdrawal === '0' ? '0' : '300');
        assert.equal(changed.body.category_code, '');
    }
});

test('duplicate creates a new entry and preserves mismatched amounts unless changed', async () => {
    const row = { id: 8, date: '2020-01-01', title: '기존', deposit: '0', withdrawal: '200', category_code: '01', memo: '메모' };
    const app = await setup([row]);
    app.select(row);
    app.duplicate(row);
    assert.equal(app.calls.length, 0);
    assert.equal(app.page.form.fields.id.value, '');
    assert.notEqual(app.page.form.fields.date.value, row.date);
    assert.equal(app.page.form.fields.title.value, row.title);
    assert.equal(app.page.form.fields.memo.value, row.memo);
    assert.equal(app.page.form.querySelector('#account-entry-ledger-option').hidden, false);
    assert.equal(app.page.form.fields.save_to_ledger.checked, true);
    assert.equal(app.page.form.querySelector('#account-entry-warning').hidden, false);
    let call = await app.save();
    assert.equal(call.method, 'POST');
    assert.equal(call.url, '/api/accounts/1');
    assert.equal(call.body.deposit, '0');
    assert.equal(call.body.withdrawal, '200');

    app.duplicate(row);
    app.page.changeAmount('300');
    call = await app.save();
    assert.equal(call.body.deposit, '300');
    assert.equal(call.body.withdrawal, '0');
});
