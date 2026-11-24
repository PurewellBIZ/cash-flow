import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

async function setup(rows = []) {
    let page;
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
                    const controls = new Map();
                    const form = {
                        fields, elements: { namedItem: (name) => fields[name] },
                        querySelector(selector) {
                            if (!controls.has(selector)) controls.set(selector, {});
                            return controls.get(selector);
                        },
                        reset() { for (const field of Object.values(fields)) field.value = ''; },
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
                attachEnterNavigation() {},
                loadTemplates: async () => ({}), money: String,
                runAction: (fn) => { action = fn(); return action; },
                shell() {}, shortDate: (date) => date || '', showError: (error) => { throw error; },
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
                    if (!code) throw Error('계정과목을 선택해 주세요.');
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
                attachItemAutocomplete: () => ({ setTemplates() {}, setValue() {} }),
            },
            '../components/date-picker.js': { attachDatePicker() {} },
            '../components/row-selection.js': { attachRowSelection: (_, options) => { selection = options; } },
        }[specifier];
        return new SyntheticModule(Object.keys(exports), function () {
            for (const [name, value] of Object.entries(exports)) this.setExport(name, value);
        }, { context });
    });
    await module.evaluate();
    await module.namespace.accounts(1);
    return {
        get page() { return page; },
        calls,
        select(row) { selection.onSingleSelect({ dataset: { id: String(row.id) } }); },
        async save() {
            page.form.onsubmit({ preventDefault() {} });
            await action;
            return calls.at(-1);
        },
    };
}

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
    }
});

test('editing preserves mismatched legacy amounts until category or amount changes', async () => {
    const row = { id: 7, date: '2026-01-01', title: '기존', deposit: '100', withdrawal: '200', category_code: '01' };
    const app = await setup([row]);
    app.select(row);
    assert.equal(app.page.form.fields.amount.value, '100');
    assert.equal(app.page.form.querySelector('#account-entry-warning').hidden, false);
    let call = await app.save();
    assert.equal(call.body.deposit, '100');
    assert.equal(call.body.withdrawal, '200');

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
