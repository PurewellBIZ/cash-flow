import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

test('schedule shows the selected range, totals and errors without applying stale responses', async () => {
    const node = () => ({
        children: [], textContent: '', hidden: false, value: '', checked: false,
        append(...children) { this.children.push(...children); },
        replaceChildren() { this.children = []; },
        classList: { add() {} },
    });
    const months = node();
    months.value = '6';
    const installments = node();
    const error = node();
    const head = node();
    const body = node();
    const foot = node();
    const content = {
        querySelector(selector) {
            return {
                '#card-schedule-months': months, '#card-schedule-installments': installments,
                '#card-schedule-error': error, thead: head, tbody: body, tfoot: foot,
            }[selector];
        },
    };
    const container = node();
    const trigger = { closest: () => container };
    const page = { querySelector: () => trigger };
    const component = { querySelector: (selector) => selector === '#card-schedule-title' ? node() : content };
    const pending = [];
    const context = createContext({ URLSearchParams, document: { createElement: node } });
    const source = await readFile(new URL('./cards.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(`${source}\nexport { attachCardSchedule };`, { context });
    const dependencies = {
        '../lib.js': {
            api: (url) => new Promise((resolve, reject) => pending.push({ url, resolve, reject })),
            cloneTemplate: () => component,
            money: (value) => BigInt(value).toLocaleString('ko-KR'),
        },
        '../components/amount-input.js': { attachAmountInput() {} },
        '../components/category-picker.js': { attachCategoryPicker() {}, requireCategory() {} },
        '../components/row-selection.js': { attachRowSelection() {} },
        '../components/item-autocomplete.js': { attachItemAutocomplete() {} },
        '../components/modal.js': {
            createModal: () => ({ element: { isConnected: true }, dialog: node(), open() {} }),
        },
        '../lib/card-charges.js': { daysUntilPayment() {}, nextCardPayDate() {}, shiftMonth() {} },
    };
    const lib = dependencies['../lib.js'];
    for (const name of ['attachEnterNavigation', 'attachSelectWheel', 'loadTemplates', 'monthShortcutTitle', 'runAction', 'setNavigationGuard', 'shell', 'shortDate', 'showAlert', 'showError']) lib[name] = () => {};
    await module.link((specifier) => new SyntheticModule(Object.keys(dependencies[specifier]), function () {
        for (const [name, value] of Object.entries(dependencies[specifier])) this.setExport(name, value);
    }, { context }));
    await module.evaluate();
    module.namespace.attachCardSchedule(page, {}, {});
    trigger.onclick();
    assert.equal(container.children.length, 1);
    assert.match(pending[0].url, /months=6&installments_only=false/);

    months.value = '3';
    installments.checked = true;
    const latest = months.onchange();
    assert.match(pending[1].url, /months=3&installments_only=true/);
    const amounts = { before: '1', months: ['1000', '2', '3'], after: '4', undated: '5', invalid_date: '6', total: '1021' };
    pending[1].resolve({ months: ['2026-01', '2026-02', '2026-03'], cards: [{ id: '1', name: '카드 A', amounts }], total: amounts });
    await latest;
    assert.equal(head.children[0].children[2].textContent, '2026-01');
    assert.equal(body.children[0].children[2].textContent, '1,000');
    assert.equal(foot.children[0].children.at(-1).textContent, '1,021');
    pending[0].reject(Error('오래된 오류'));
    await new Promise(setImmediate);
    assert.equal(error.hidden, true);

    const failing = installments.onchange();
    pending[2].reject(Error('조회 실패'));
    await failing;
    assert.equal(error.hidden, false);
    assert.equal(error.textContent, '조회 실패');
    assert.equal(body.children.length, 0);
});
