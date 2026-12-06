import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

async function setup(screen, row) {
    let page;
    let selection;
    let action;
    const calls = [];
    const context = createContext({
        document: { activeElement: null },
        window: { scrollX: 0, scrollY: 0, scrollTo() {} },
        URLSearchParams,
        Option: class {},
        FormData: class {
            constructor(form) { this.form = form; }
            get(name) { return this.form.fields[name]?.value ?? ''; }
        },
    });
    const element = () => ({
        value: '', hidden: false, disabled: false, dataset: {}, isConnected: true,
        classList: { toggle() {} },
        append() {}, replaceChildren() {}, checkValidity: () => true,
    });
    const makePage = () => {
        const fields = Object.fromEntries(
            ['id', 'date', 'used_date', 'pay_date', 'installments', 'title', 'memo', 'category_code', 'amount']
                .map((name) => [name, element()]),
        );
        const controls = new Map();
        const form = {
            fields, elements: { namedItem: (name) => fields[name] },
            querySelector(selector) {
                if (!controls.has(selector)) controls.set(selector, element());
                return controls.get(selector);
            },
            reset() {
                for (const field of Object.values(fields)) field.value = '';
                fields.installments.value = '0';
            },
        };
        const nodes = new Map([
            ['#ledger-form', form], ['#card-charge-form', form],
            ['tbody', element()], ['.grid', element()],
        ]);
        page = {
            form,
            querySelector(selector) {
                if (!nodes.has(selector)) nodes.set(selector, element());
                return nodes.get(selector);
            },
        };
        return page;
    };
    const api = async (url, options) => {
        if (options) {
            calls.push({ url, method: options.method, body: JSON.parse(options.body) });
            return { count: 1 };
        }
        if (url === '/api/items') return { items: [] };
        if (url === '/api/categories') return [];
        if (url === '/api/cards') return [{ id: 1, pay_day: '20' }];
        if (url.startsWith('/api/cards/1/charges?')) return { rows: row ? [row] : [], payment: null, undatedCount: 0 };
        return { rows: row ? [row] : [], period: { start: '2026-01-01', last: '2026-01-31' }, income: '0', expense: '0', balance: '0' };
    };
    const modules = {
        '../lib.js': {
            api, cloneTemplate: (_, name) => {
                if (name !== 'row') return makePage();
                const cells = new Map();
                return { firstElementChild: {
                    dataset: {}, classList: { toggle() {} },
                    querySelector(selector) {
                        if (!cells.has(selector)) cells.set(selector, element());
                        return cells.get(selector);
                    },
                } };
            },
            loadTemplates: async () => ({}), money: String, monthShortcutTitle: () => '',
            runAction(fn) { action = fn(); return action; },
            shell() { return true; }, shortDate: (date) => date || '', showError(error) { throw error; },
            showAlert: async () => {}, attachEnterNavigation() {}, attachSelectWheel() {}, setNavigationGuard() {},
            state: { from: '2026-01-01', edit: null },
        },
        '../components/amount-input.js': {
            attachAmountInput(_, __, options) {
                const field = options.label === '총 수수료' ? 'fee' : 'amount';
                return {
                    setValue(value) { page.form.fields[field] = { value }; },
                    setLabel() {},
                };
            },
        },
        '../components/category-picker.js': {
            attachCategoryPicker(_, __, ___, ____, initial, onChange) {
                page.form.fields.category_code.value = initial || '';
                page.chooseCategory = (code) => {
                    page.form.fields.category_code.value = code;
                    onChange(code);
                };
                return { setValue: page.chooseCategory };
            },
            requireCategory: (form) => form.fields.category_code.value,
        },
        '../components/item-autocomplete.js': {
            attachItemAutocomplete() {
                return {
                    input: { focus() {} }, setTemplates() {},
                    setValue(value) { page.form.fields.title.value = value; },
                };
            },
        },
        '../components/date-picker.js': { attachDatePicker() {} },
        '../components/row-selection.js': { attachRowSelection: (_, options) => { selection = options; } },
        '../components/modal.js': { createModal() {} },
        '../lib/card-charges.js': {
            daysUntilPayment: () => null, nextCardPayDate: (date) => `pay:${date}`, shiftMonth: (month) => month,
        },
    };
    const source = await readFile(new URL(`./${screen}.js`, import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link((specifier) => new SyntheticModule(Object.keys(modules[specifier]), function () {
        for (const [name, value] of Object.entries(modules[specifier])) this.setExport(name, value);
    }, { context }));
    await module.evaluate();
    await module.namespace[screen](1);
    return {
        get page() { return page; },
        calls,
        select() { selection.onSingleSelect({ dataset: { id: String(row.id) } }); },
        duplicate() { selection.onDuplicate(row); },
        async save() {
            page.form.onsubmit({ preventDefault() {} });
            await action;
            return calls.at(-1);
        },
    };
}

test('ledger displays the empty message only when there are no transactions', async () => {
    const empty = await setup('ledger');
    assert.equal(empty.page.querySelector('#ledger-empty').hidden, false);
    const populated = await setup('ledger', { id: '1', income: '0', expense: '1' });
    assert.equal(populated.page.querySelector('#ledger-empty').hidden, true);
});

test('ledger and account empty messages use the card grid placement', async () => {
    for (const screen of ['ledger', 'accounts', 'cards']) {
        const html = await readFile(new URL(`./${screen}.html`, import.meta.url), 'utf8');
        const id = { ledger: 'ledger', accounts: 'account', cards: 'card' }[screen];
        assert.match(html, new RegExp(`</table>\\s*<p class="search-empty" id="${id}-empty" hidden>[^<]+</p>\\s*</div>`));
    }
});

test('ledger duplicates into a new entry while preserving mismatched amounts until category changes', async () => {
    const row = { id: '1', date: '2020-01-01', title: '기존', income: '0', expense: '9007199254740993', category_code: '01', memo: '메모' };
    const app = await setup('ledger', row);
    app.duplicate();
    assert.equal(app.calls.length, 0);
    assert.equal(app.page.form.fields.id.value, '');
    assert.notEqual(app.page.form.fields.date.value, row.date);
    assert.equal(app.page.form.fields.title.value, row.title);
    assert.equal(app.page.form.querySelector('#amount-warning').hidden, false);
    let call = await app.save();
    assert.equal(call.method, 'POST');
    assert.equal(call.body.income, '0');
    assert.equal(call.body.expense, row.expense);

    app.duplicate();
    app.page.chooseCategory('02');
    call = await app.save();
    assert.equal(call.body.income, row.expense);
    assert.equal(call.body.expense, '0');
});

test('card duplicates a paid installment as one new unpaid charge with a recalculated date', async () => {
    const row = { id: '3', used_date: '2020-01-01', pay_date: '2020-02-20', title: '할부', amount: '100', fee: '7', installments: 12, paid: true, category_code: '11', memo: '메모' };
    const app = await setup('cards', row);
    app.select();
    app.duplicate();
    assert.equal(app.calls.length, 0);
    assert.equal(app.page.form.fields.id.value, '');
    assert.equal(app.page.form.fields.installments.value, '0');
    assert.equal(app.page.form.fields.pay_date.value, `pay:${app.page.form.fields.used_date.value}`);
    assert.equal(app.page.form.querySelector('#card-duplicate-note').hidden, false);
    const call = await app.save();
    assert.equal(call.method, 'POST');
    assert.equal(call.url, '/api/cards/1/charges');
    assert.equal(call.body.paid, false);
    assert.equal(call.body.installments, '0');
    assert.equal(call.body.amount, '100');
    assert.equal(call.body.fee, '7');
    assert.equal(call.body.memo, '메모');
    assert.equal(call.body.title, '할부');
    assert.equal(call.body.pay_date, `pay:${call.body.used_date}`);
    assert.equal('id' in call.body, false);
});
