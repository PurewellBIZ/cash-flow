import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

const installmentTooltip = '일시불은 0, 할부는 2~120개월이며 총 금액과 수수료가 분할됩니다.';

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
        children: [], attributes: {},
        classList: {
            values: new Set(),
            toggle(name, enabled) { if (enabled) this.values.add(name); else this.values.delete(name); },
            contains(name) { return this.values.has(name); },
        },
        setAttribute(name, value) { this.attributes[name] = value; },
        append(...children) { this.children.push(...children); }, replaceChildren() {}, checkValidity: () => true,
    });
    const makePage = () => {
        const fields = Object.fromEntries(
            ['id', 'date', 'used_date', 'pay_date', 'installments', 'title', 'memo', 'category_code', 'amount']
                .map((name) => [name, element()]),
        );
        fields.installments.title = installmentTooltip;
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
                if (options.value !== undefined) page.form.fields[field].value = options.value;
                page.amountChanges ??= {};
                page.amountChanges[field] = (value) => {
                    page.form.fields[field].value = value;
                    options.onChange(value);
                };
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
        select() {
            selection.onSingleSelect({ dataset: { id: String(row.id) } });
            return action;
        },
        duplicate() { selection.onDuplicate(row); },
        async save() {
            page.form.onsubmit({ preventDefault() {} });
            await action;
            return calls.at(-1);
        },
        async refresh() {
            page.querySelector('#paid-filter').onchange();
            await action;
        },
        async open(version) {
            await module.namespace[screen](version);
        },
    };
}

test('ledger displays the empty message only when there are no transactions', async () => {
    const empty = await setup('ledger');
    assert.equal(empty.page.querySelector('#ledger-empty').hidden, false);
    const populated = await setup('ledger', { id: '1', income: '0', expense: '1' });
    assert.equal(populated.page.querySelector('#ledger-empty').hidden, true);
});

test('new ledger and card entries keep their date until navigation', async () => {
    for (const screen of ['ledger', 'cards']) {
        const app = await setup(screen);
        const field = screen === 'ledger' ? 'date' : 'used_date';
        const date = '2020-03-14';
        app.page.form.fields[field].value = date;
        app.page.form.fields.title.value = '과거 거래';
        app.page.chooseCategory('11');
        if (screen === 'ledger') app.page.form.fields.amount.value = '100';
        else app.page.amountChanges.amount('100');

        await app.save();
        assert.equal(app.page.form.fields[field].value, date);

        await app.open(1);
        assert.equal(app.page.form.fields[field].value, date);
        await app.open(2);
        assert.notEqual(app.page.form.fields[field].value, date);
    }
});

test('saving ledger and card edits resets the next-entry date', async () => {
    const cases = [
        ['ledger', { id: '1', date: '2020-03-14', title: '기존', income: '0', expense: '100', category_code: '11' }],
        ['cards', { id: '1', used_date: '2020-03-14', pay_date: '2020-04-20', title: '기존', amount: '100', fee: '0', installments: 0, paid: false, category_code: '11' }],
    ];
    for (const [screen, row] of cases) {
        const app = await setup(screen, row);
        await app.select();
        const field = screen === 'ledger' ? 'date' : 'used_date';
        assert.equal(app.page.form.fields[field].value, row[field]);
        await app.save();
        assert.notEqual(app.page.form.fields[field].value, row[field]);
    }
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
    assert.match(app.page.form.fields.pay_date.title, /자동 입력된 날짜는/);
    assert.match(app.page.form.fields.installments.title, /선택한 할부 회차의 금액과 수수료를 일시불로 복제합니다/);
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

test('card installment details start hidden and survive list refreshes', async () => {
    const app = await setup('cards', {
        id: '1', title: '<품목>', amount: '100', fee: '0',
        installments: 6, installment_number: 2,
    });
    const row = app.page.querySelector('tbody').children[0];
    assert.equal(row.querySelector('.title').textContent, '<품목>');
    assert.equal(row.querySelector('.card-installment-badge').textContent, '할부 2/6');
    assert.equal(row.querySelector('.card-installment-badge').hidden, false);
    let toggle = app.page.querySelector('#card-installment-toggle');
    assert.equal(toggle.attributes['aria-expanded'], 'false');
    assert.equal(app.page.querySelector('#card-charges-table').classList.contains('show-installments'), false);
    toggle.onclick();
    assert.equal(toggle.attributes['aria-expanded'], 'true');
    assert.equal(toggle.textContent, '할부 상세 접기');
    assert.equal(app.page.querySelector('#card-charges-table').classList.contains('show-installments'), true);
    await app.refresh();
    toggle = app.page.querySelector('#card-installment-toggle');
    assert.equal(toggle.attributes['aria-expanded'], 'true');
    assert.equal(app.page.querySelector('#card-charges-table').classList.contains('show-installments'), true);
    toggle.onclick();
    assert.equal(toggle.attributes['aria-expanded'], 'false');
    assert.equal(toggle.textContent, '할부 상세 보기');
    assert.equal(app.page.querySelector('#card-charges-table').classList.contains('show-installments'), false);
    assert.equal(app.calls.length, 0);
    toggle.onclick();
    await app.open(2);
    assert.equal(app.page.querySelector('#card-installment-toggle').attributes['aria-expanded'], 'false');
    assert.equal(app.page.querySelector('#card-charges-table').classList.contains('show-installments'), false);

    const legacy = await setup('cards', { id: '2', amount: '100', fee: '0', installments: 6, installment_number: null });
    assert.equal(legacy.page.querySelector('tbody').children[0]
        .querySelector('.card-installment-badge').textContent, '할부 -/6');
    const single = await setup('cards', { id: '3', amount: '100', fee: '0', installments: 0 });
    assert.equal(single.page.querySelector('tbody').children[0]
        .querySelector('.card-installment-badge').hidden, true);
});

test('card correction updates only selected rows and displays their new dates', async () => {
    const records = [
        { id: '1', used_date: '2026-12-03', pay_date: '2026-12-12', amount: '100', fee: '0', paid: false, installments: 0 },
        { id: '2', used_date: '2026-12-03', pay_date: '2026-12-12', amount: '200', fee: '0', paid: false, installments: 0 },
    ];
    let displayed;
    let selection;
    let failCorrection = false;
    const calls = [];
    const dialogs = [];
    const node = () => ({
        value: '', hidden: false, disabled: false, isConnected: false, dataset: {}, children: [],
        classList: {
            values: new Set(),
            toggle(name, force) {
                if (force === undefined) force = !this.values.has(name);
                if (force) this.values.add(name); else this.values.delete(name);
            },
            contains(name) { return this.values.has(name); },
        },
        setAttribute() {},
        append(...children) { this.children.push(...children); },
        remove() {},
        focus() {},
        checkValidity: () => true,
    });
    const document = { activeElement: null, createElement: node };
    const context = createContext({
        document, console: { error() {} }, URLSearchParams, Option: class {},
        FormData: class {
            constructor(form) { this.form = form; }
            *[Symbol.iterator]() {
                for (const [name, field] of Object.entries(this.form.fields)) {
                    if (!field.disabled) yield [name, field.value];
                }
            }
        },
    });
    const makePage = () => {
        const fields = Object.fromEntries(
            ['id', 'used_date', 'pay_date', 'installments', 'title', 'memo', 'category_code']
                .map((name) => [name, node()]),
        );
            fields.installments.title = installmentTooltip;
        const formNodes = new Map();
        const form = {
            fields, isConnected: false, elements: { namedItem: (name) => fields[name] },
            querySelector(selector) {
                if (!formNodes.has(selector)) formNodes.set(selector, node());
                return formNodes.get(selector);
            },
            reset() { fields.installments.value = '0'; },
        };
        const container = node();
        const body = node();
        const nodes = new Map([['#card-charge-form', form], ['.transaction-wrap', container], ['tbody', body]]);
        const page = {
            form, container, body, consumed: false,
            querySelector(selector) {
                if (this.consumed) return null;
                if (!nodes.has(selector)) nodes.set(selector, node());
                return nodes.get(selector);
            },
        };
        return page;
    };
    const modules = {
        '../lib.js': {
            api: async (url, options) => {
                if (options) {
                    const ids = JSON.parse(options.body).ids;
                    calls.push({ url, ids: Array.from(ids) });
                    if (failCorrection) throw Error('저장 실패');
                    const updated = records.filter((row) => ids.includes(row.id)).map((row) => {
                        row.pay_date = '2027-01-13';
                        return { id: row.id, pay_date: row.pay_date };
                    });
                    return { count: updated.length, updated };
                }
                if (url === '/api/items') return { items: [] };
                if (url === '/api/categories') return [];
                if (url === '/api/cards') return [{ id: 1, pay_day: '13' }];
                const month = new URLSearchParams(url.split('?')[1]).get('pay_through');
                return { rows: records.filter((row) => row.pay_date.slice(0, 7) <= month), payment: null, undatedCount: 0 };
            },
            cloneTemplate: (_, name) => {
                if (name !== 'row') return makePage();
                const cells = new Map();
                const row = node();
                row.querySelector = (selector) => {
                    if (!cells.has(selector)) cells.set(selector, node());
                    return cells.get(selector);
                };
                return { firstElementChild: row };
            },
            loadTemplates: async () => ({}), money: String, monthShortcutTitle: () => '',
            runAction: (fn) => fn(),
            shell(_, page) {
                if (displayed) {
                    displayed.container.isConnected = false;
                    displayed.form.isConnected = false;
                }
                displayed = page;
                page.container.isConnected = true;
                page.form.isConnected = true;
                page.consumed = true;
                return true;
            },
            shortDate: (date) => date?.slice(2) || '', showError(error) { throw error; },
            showAlert: async () => {}, attachEnterNavigation() {}, attachSelectWheel() {}, setNavigationGuard() {},
        },
        '../components/amount-input.js': { attachAmountInput: () => ({ setValue() {} }) },
        '../components/category-picker.js': { attachCategoryPicker: () => ({ setValue() {} }), requireCategory() {} },
        '../components/item-autocomplete.js': {
            attachItemAutocomplete: () => ({ input: node(), setTemplates() {}, setValue() {} }),
        },
        '../components/row-selection.js': { attachRowSelection: (_, options) => { selection = options; } },
        '../components/modal.js': {
            createModal(_, options) {
                const modal = {
                    element: node(),
                    open() {
                        dialogs.push(options.content.children[0].textContent);
                        options.content.children.at(-1).onclick();
                    },
                    close() { options.onClose(); },
                };
                return modal;
            },
        },
        '../lib/card-charges.js': {
            daysUntilPayment: () => null, nextCardPayDate: () => '2026-12-13', shiftMonth: (month) => month,
        },
    };
    const source = await readFile(new URL('./cards.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link((specifier) => new SyntheticModule(Object.keys(modules[specifier]), function () {
        for (const [name, value] of Object.entries(modules[specifier])) this.setExport(name, value);
    }, { context }));
    await module.evaluate();
    await module.namespace.cards(1);

    assert.equal(displayed.body.children.length, 2);
    assert.ok(displayed.body.children.every((row) => !row.classList.contains('selected')));
    const action = selection.contextActions.find((item) => item.label === '결제일 일괄보정');
    selection.onSingleSelect(displayed.body.children[0]);
    displayed.form.fields.memo.value = '수정 중';
    await action.run(['1'], displayed.body.children[0]);

    assert.deepEqual(calls, [{ url: '/api/cards/1/charges/pay-date', ids: ['1'] }]);
    assert.match(dialogs[0], /선택한 1건/);
    assert.match(dialogs[1], /1건을 보정했습니다/);
    assert.equal(displayed.body.children.length, 2);
    assert.equal(displayed.body.children[0].querySelector('.pay-date').textContent, '27-01-13');
    assert.equal(displayed.body.children[1].querySelector('.pay-date').textContent, '26-12-12');
    assert.equal(displayed.body.children[0].classList.contains('selected'), true);
    assert.equal(displayed.body.children[1].classList.contains('selected'), false);
    assert.equal(displayed.form.fields.pay_date.value, '2027-01-13');
    assert.equal(displayed.form.fields.memo.value, '수정 중');

    failCorrection = true;
    const nextAction = selection.contextActions.find((item) => item.label === '결제일 일괄보정');
    await nextAction.run(['2'], displayed.body.children[1]);
    assert.match(dialogs.at(-1), /결제일을 보정하지 못했습니다: 저장 실패/);
    assert.equal(displayed.body.children[1].querySelector('.pay-date').textContent, '26-12-12');
    assert.equal(displayed.form.inert, false);
});
