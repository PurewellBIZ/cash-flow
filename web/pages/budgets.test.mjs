import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

test('auto fills each default budget with the rounded three-month average', async () => {
    const template = await readFile(new URL('./budgets.html', import.meta.url), 'utf8');
    assert.match(template, /<input class="budgets-amount-input[^>]*>\s*<button[^>]*class="budgets-auto"/);
    class Element {
        constructor() {
            this.value = '';
            this.textContent = '';
            this.children = [];
            this.style = {};
            this.validity = { valid: true };
            this.classList = { add() {}, remove() {}, toggle() {} };
        }
        get selectionStart() { return this.value.length; }
        get options() { return this.children; }
        append(...children) { this.children.push(...children); }
        replaceChildren(...children) { this.children = children; }
        setAttribute(name, value) { this[name] = value; }
        setSelectionRange() {}
        addEventListener() {}
        dispatchEvent(event) { this[`on${event.type}`]?.(event); }
        querySelector() { return null; }
        remove() {}
    }

    const nodes = new Map();
    const page = {
        querySelector(selector) {
            if (!nodes.has(selector)) nodes.set(selector, new Element());
            return nodes.get(selector);
        },
    };
    const rows = [
        ['101', '1,100', '1100'],
        ['102', '정확한 천 원', '2000'],
        ['103', '0', '0'],
        ['104', '큰 금액', '9007199254740993'],
        ['105', '범위 초과', '9223372036854775807'],
        ['106', '음수', '-1100'],
    ].map(([code, name, avg3_expense]) => ({
        code, name, avg3_expense, prev_expense: '0',
        default_amount: '123', default_memo: '유지', month_amount: null, month_memo: null,
    }));
    const data = {
        month: '2026-01', groups: [{ code: '1', name: '지출', rows, prev_expense: '0', avg3_expense: '0' }],
        totals: { default_total: '738', prev_expense: '0', avg3_expense: '0' },
        prev_period: null, avg3_period: null,
    };
    let action;
    let saved;
    let shortcutsEnabled = false;
    const context = createContext({
        document: { createElement: () => new Element() },
        Option: class { constructor(text, value) { this.text = text; this.value = value; } },
        Event: class { constructor(type) { this.type = type; } },
        window: {},
    });
    const source = await readFile(new URL('./budgets.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link((specifier) => {
        const exports = specifier === '../lib.js' ? {
            api: async (_, options) => {
                if (options) saved = JSON.parse(options.body);
                return data;
            },
            cloneTemplate: (_, id) => {
                if (id !== 'budget-row') return page;
                const fields = new Map();
                return { firstElementChild: {
                    querySelector(selector) {
                        if (!fields.has(selector)) fields.set(selector, new Element());
                        return fields.get(selector);
                    },
                } };
            },
            loadTemplates: async () => ({}),
            money: (value) => BigInt(value).toLocaleString('ko-KR'),
            runAction: (fn) => { action = fn(); return action; },
            setNavigationGuard() {},
            shell: (_title, _page, _version, shortcuts) => {
                shortcutsEnabled = shortcuts;
                return true;
            },
        } : { shiftMonth: () => '2025-12' };
        return new SyntheticModule(Object.keys(exports), function () {
            for (const [name, value] of Object.entries(exports)) this.setExport(name, value);
        }, { context });
    });
    await module.evaluate();
    await module.namespace.budgets(1);
    assert.equal(shortcutsEnabled, true);

    const tbody = nodes.get('.budgets-table tbody');
    const field = (index, selector) => tbody.children[index].querySelector(selector);
    for (let index = 0; index < 4; index++) field(index, '.budgets-auto').onclick();
    assert.deepEqual(
        [0, 1, 2, 3].map((index) => field(index, '.budgets-amount-input').value),
        ['2,000', '2,000', '0', '9,007,199,254,741,000'],
    );
    assert.match(nodes.get('.budgets-total-budget').textContent, /9,007,199,254,745,246/);
    assert.match(nodes.get('.budgets-status').textContent, /변경사항/);
    for (const index of [4, 5]) {
        field(index, '.budgets-auto').onclick();
        assert.equal(field(index, '.budgets-amount-input').value, '123');
        assert.match(nodes.get('.budgets-error').textContent, /예산 금액으로 입력할 수 없습니다/);
    }

    nodes.get('#budgets-form').onsubmit({ preventDefault() {} });
    await action;
    assert.equal(saved.mode, 'default');
    assert.deepEqual(saved.items.slice(0, 4).map((item) => item.amount),
        ['2000', '2000', '0', '9007199254741000']);
    assert.equal(saved.items[0].memo, '유지');

    nodes.get('.budgets-mode').value = 'month';
    nodes.get('.budgets-mode').onchange();
    assert.equal(field(0, '.budgets-auto').hidden, true);
});
