import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

async function loadSelection(globals = {}, dependencies = {}) {
    const context = createContext(globals);
    const source = await readFile(new URL('./row-selection.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link((specifier) => new SyntheticModule(
        specifier === '../lib.js' ? ['api', 'money', 'primaryModifier', 'runAction'] :
            specifier === './category-picker.js' ? ['openCategoryPicker'] :
                specifier === './item-autocomplete.js' ? ['attachItemAutocomplete'] : ['createModal'],
        function () {
            for (const [name, value] of Object.entries(dependencies[specifier] || {})) this.setExport(name, value);
        },
        { context },
    ));
    await module.evaluate();
    return module.namespace;
}

test('row selection supports modifier toggles and inclusive shift ranges', async () => {
    const { nextSelection } = await loadSelection();
    const selected = new Set([1]);

    assert.deepEqual([...nextSelection(selected, 3, 1, { shift: true })], [1, 2, 3]);
    assert.deepEqual([...nextSelection(selected, 1, 1, { control: true })], []);
    assert.deepEqual([...nextSelection(selected, 4, 1, { shift: true })], [1, 2, 3, 4]);
    assert.deepEqual([...nextSelection(new Set([4]), 1, 4, { shift: true })], [1, 2, 3, 4]);
    assert.deepEqual([...selected], [1]);
});

test('card context menu runs bulk actions for the selected rows', async () => {
    class Element {
        constructor() {
            this.children = [];
            this.dataset = {};
            this.style = {};
            this.classList = { contains: () => false, toggle() {} };
        }
        append(...children) { this.children.push(...children); }
        setAttribute() {}
        addEventListener(type, handler) { this[type] = handler; }
        closest(selector) { return selector === 'tr.ledger-row' ? this : null; }
        getBoundingClientRect() { return { width: 100, height: 100 }; }
        focus() {}
    }
    const rows = ['10', '11'].map((id) => {
        const row = new Element();
        row.dataset.id = id;
        return row;
    });
    const wrap = new Element();
    const body = new Element();
    body.querySelectorAll = () => rows;
    body.closest = () => wrap;
    body.contains = (target) => rows.includes(target);
    let actionCall;
    const document = {
        createElement: () => new Element(),
        querySelector: () => new Element(),
        addEventListener() {},
        removeEventListener() {},
    };
    const { attachRowSelection } = await loadSelection(
        { document, Element, window: { innerWidth: 1000, innerHeight: 1000 } },
        {
            '../lib.js': {
                primaryModifier: (event) => event.ctrlKey && !event.metaKey,
                runAction: (action) => action(),
            },
        },
    );
    attachRowSelection(body, {
        kind: 'card_charge',
        rowsById: new Map(rows.map((row) => [row.dataset.id, { paid: false }])),
        contextActions: [{
            label: '결제일 일괄보정',
            enabled: (ids) => ids.length > 0,
            run: (ids, trigger) => { actionCall = { ids, trigger }; },
        }],
    });
    body.click({ target: rows[0], ctrlKey: true });
    body.click({ target: rows[1], ctrlKey: true });
    body.contextmenu({ target: rows[0], preventDefault() {}, clientX: 0, clientY: 0 });

    const menu = wrap.children[0];
    const action = menu.children.find((item) => item.textContent === '결제일 일괄보정');
    assert.equal(action.hidden, false);
    assert.equal(menu.children.some((item) => item.textContent === '메모에 결제 카드 이름 추가'), false);
    await action.onclick();
    assert.deepEqual(Array.from(actionCall.ids), ['10', '11']);
    assert.equal(actionCall.trigger, rows[0]);
    assert.equal(menu.hidden, true);
});

test('ledger context menu appends the selected card name to selected memo rows', async () => {
    class Element {
        constructor() {
            this.children = [];
            this.dataset = {};
            this.style = {};
            this.classList = { contains: () => false, toggle() {} };
            this.value = '';
        }
        append(...children) { this.children.push(...children); }
        setAttribute() {}
        addEventListener(type, handler) { this[type] = handler; }
        closest(selector) { return selector === 'tr.ledger-row' ? this : null; }
        getBoundingClientRect() { return { width: 100, height: 100 }; }
        focus() {}
        remove() {}
        reportValidity() {}
    }
    const row = new Element();
    row.dataset.id = '21';
    const rowWithoutTransactionDate = new Element();
    rowWithoutTransactionDate.dataset.id = '22';
    const wrap = new Element();
    const body = new Element();
    body.querySelectorAll = () => [row, rowWithoutTransactionDate];
    body.closest = () => wrap;
    body.contains = (target) => target === row || target === rowWithoutTransactionDate;
    const app = new Element();
    let modalOptions;
    let actionPromise;
    let updated = false;
    const calls = [];
    const document = {
        createElement: () => new Element(),
        querySelector: () => app,
        addEventListener() {},
        removeEventListener() {},
    };
    const { attachRowSelection } = await loadSelection(
        { document, Element, window: { innerWidth: 1000, innerHeight: 1000 } },
        {
            '../lib.js': {
                api: async (url, options) => {
                    if (!options) return [{ id: 8, company: 'Company', name: 'Card A' }];
                    calls.push({ url, body: JSON.parse(options.body) });
                },
                primaryModifier: () => false,
                runAction: (action) => { actionPromise = action(); return actionPromise; },
            },
            './modal.js': {
                createModal: (_, options) => {
                    modalOptions = options;
                    return { element: new Element(), open() {}, close() { options.onClose(); } };
                },
            },
        },
    );
    attachRowSelection(body, {
        kind: 'ledger',
        rowsById: new Map([
            ['21', { transaction_date: '2026-01-01' }],
            ['22', { transaction_date: null }],
        ]),
        onUpdated: () => { updated = true; },
    });
    body.contextmenu({ target: row, preventDefault() {}, clientX: 0, clientY: 0 });
    const menu = wrap.children[0];
    const action = menu.children.find((item) => item.textContent === '메모에 결제 카드 이름 추가');
    assert.ok(action);
    assert.equal(action.hidden, false);
    action.onclick();
    await new Promise(setImmediate);
    const select = modalOptions.content.children[0].children[0];
    select.value = '8';
    modalOptions.content.onsubmit({ preventDefault() {} });
    await actionPromise;
    assert.deepEqual(calls, [{
        url: '/api/transactions/add-card-memo',
        body: { kind: 'ledger', owner_id: null, ids: ['21'], card_id: 8 },
    }]);
    assert.equal(updated, true);

    body.contextmenu({
        target: rowWithoutTransactionDate,
        preventDefault() {},
        clientX: 0,
        clientY: 0,
    });
    assert.equal(action.hidden, true);
});

test('bulk ledger memo replacement warns that tags may be lost', async () => {
    class Element {
        constructor() {
            this.children = [];
            this.dataset = {};
            this.style = {};
            this.classList = { contains: () => false, toggle() {} };
        }
        append(...children) { this.children.push(...children); }
        setAttribute() {}
        addEventListener(type, handler) { this[type] = handler; }
        closest(selector) { return selector === 'tr.ledger-row' ? this : null; }
        getBoundingClientRect() { return { width: 100, height: 100 }; }
        focus() {}
        remove() {}
    }
    const row = new Element();
    row.dataset.id = '1';
    const body = new Element();
    const wrap = new Element();
    body.querySelectorAll = () => [row];
    body.closest = () => wrap;
    body.contains = (target) => target === row;
    let modalOptions;
    let confirmation;
    const document = {
        createElement: () => new Element(),
        querySelector: () => new Element(),
        addEventListener() {},
        removeEventListener() {},
    };
    const { attachRowSelection } = await loadSelection(
        { document, Element, window: { innerWidth: 1000, innerHeight: 1000 },
            confirm(message) { confirmation = message; return false; } },
        {
            '../lib.js': { primaryModifier: () => false, runAction: (action) => action() },
            './modal.js': { createModal: (_, options) => {
                modalOptions = options;
                return { element: new Element(), open() {}, close() { options.onClose(); } };
            } },
        },
    );
    attachRowSelection(body, { kind: 'ledger', rowsById: new Map([['1', {}]]) });
    body.contextmenu({ target: row, preventDefault() {}, clientX: 0, clientY: 0 });
    wrap.children[0].children.find((item) => item.textContent === '메모 한 번에 바꾸기').onclick();
    const form = modalOptions.content;
    assert.equal(form.children[0].children[0].title, '메모에 #해시태그를 쓸 수 있습니다. 예: #여행');
    form.children[0].children[0].value = '새 메모';
    form.onsubmit({ preventDefault() {} });
    await new Promise(setImmediate);
    assert.match(confirmation, /기존 #태그가 삭제될 수 있습니다/);
});

test('context menu totals the selected rows exactly and opens a modal', async () => {
    for (const [kind, data, expected] of [
        ['ledger', [
            { income: '9007199254740993', expense: '20' },
            { income: '10', expense: '30' },
            { income: '500', expense: '1' },
        ], [
            ['선택한 수입만 합산', '9,007,199,254,741,003'],
            ['선택한 지출만 합산', '50'],
            ['선택항목 합산', '9,007,199,254,740,953'],
        ]],
        ['account_entry', [
            { deposit: '5', withdrawal: '40' },
            { deposit: '10', withdrawal: '30' },
            { deposit: '500', withdrawal: '1' },
        ], [
            ['선택한 입금만 합산', '15'],
            ['선택한 출금만 합산', '70'],
            ['선택항목 합산', '-55'],
        ]],
        ['card_charge', [
            { amount: '9007199254740993', fee: '7' },
            { amount: '10', fee: '3' },
            { amount: '500', fee: '1' },
        ], [['선택항목 합산', '9,007,199,254,741,013']]],
    ]) {
        class Element {
            constructor() {
                this.children = [];
                this.dataset = {};
                this.style = {};
                this.classList = { contains: () => false, toggle() {} };
            }
            append(...children) { this.children.push(...children); }
            setAttribute() {}
            addEventListener(type, handler) { this[type] = handler; }
            closest(selector) { return selector === 'tr.ledger-row' ? this : null; }
            focus() {}
            getBoundingClientRect() { return { width: 100, height: 100 }; }
        }
        const rows = data.map((_, index) => {
            const row = new Element();
            row.dataset.id = String(index);
            return row;
        });
        const wrap = new Element();
        const body = new Element();
        body.querySelectorAll = () => rows;
        body.closest = () => wrap;
        body.contains = (row) => rows.includes(row);
        const app = new Element();
        let opened;
        let copied;
        let copyError;
        let duplicated;
        let selectedIds;
        const document = {
            createElement: () => new Element(),
            querySelector: () => app,
            addEventListener() {},
            removeEventListener() {},
        };
        const { attachRowSelection } = await loadSelection(
            { document, Element, window: { innerWidth: 1000, innerHeight: 1000 },
                navigator: { clipboard: { writeText: async (value) => {
                    if (copyError) throw Error('권한 거부');
                    copied = value;
                } } } },
            {
                '../lib.js': { money: (value) => value.toLocaleString('ko-KR'), primaryModifier: (event) => event.ctrlKey && !event.metaKey, runAction: (action) => action() },
                './modal.js': { createModal: (_, options) => {
                    opened = options;
                    return { element: new Element(), open() {} };
                } },
            },
        );
        attachRowSelection(body, {
            kind, rowsById: new Map(data.map((row, index) => [String(index), row])),
            onSingleSelect() {},
            onSelectionChange(ids) { selectedIds = ids; },
            onDuplicate(row) { duplicated = row; },
        });
        body.click({ target: rows[0], ctrlKey: true });
        body.click({ target: rows[1], ctrlKey: true });
        assert.deepEqual([...selectedIds], ['0', '1']);
        const menu = wrap.children[0];
        body.contextmenu({ target: rows[0], preventDefault() {}, clientX: 0, clientY: 0 });
        const duplicate = menu.children.find((item) => item.textContent === '새 거래로 복제');
        assert.equal(duplicate.hidden, true);
        duplicate.onclick();
        assert.equal(duplicated, undefined);
        for (const [label, amount] of expected) {
            body.contextmenu({ target: rows[0], preventDefault() {}, clientX: 0, clientY: 0 });
            const button = menu.children.find((item) => item.textContent === label);
            assert.ok(button, `${kind}: ${label}`);
            await button.onclick();
            assert.equal(opened.heading.textContent, label);
            const [count, result, message] = opened.content.children;
            const [input, copy] = result.children;
            assert.equal(count.textContent, '2개 항목');
            assert.equal(input.value, amount);
            assert.equal(input.readOnly, true);
            await copy.onclick();
            assert.equal(copied, amount);
            assert.equal(message.textContent, '복사했습니다.');
            copyError = true;
            await copy.onclick();
            assert.equal(message.textContent, '복사하지 못했습니다: 권한 거부');
            copyError = false;
            assert.equal(opened.trigger, rows[0]);
            assert.equal(menu.hidden, true);
        }
        const sumButtons = menu.children.filter((item) => item.textContent.includes('합산'));
        assert.equal(sumButtons.length, expected.length);
        body.contextmenu({ target: rows[2], preventDefault() {}, clientX: 0, clientY: 0 });
        assert.equal(duplicate.hidden, false);
        duplicate.onclick();
        assert.equal(duplicated, data[2]);
        body.contextmenu({ target: rows[2], preventDefault() {}, clientX: 0, clientY: 0 });
        await sumButtons.at(-1).onclick();
        assert.equal(opened.content.children[0].textContent, '1개 항목');
    }
});
