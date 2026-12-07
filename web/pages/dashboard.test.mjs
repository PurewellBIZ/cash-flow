import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

test('dashboard renders exact amounts and distinguishes payment buckets', async () => {
    const nodes = new Map();
    const node = () => ({
        textContent: '', hidden: false, children: [],
        classList: { toggle(name, enabled) { this[name] = enabled; } },
        append(child) { this.children.push(child); },
    });
    const page = {
        querySelector(selector) {
            if (!nodes.has(selector)) nodes.set(selector, node());
            return nodes.get(selector);
        },
    };
    const cardNodes = new Map();
    const card = {
        querySelector(selector) {
            if (!cardNodes.has(selector)) cardNodes.set(selector, node());
            return cardNodes.get(selector);
        },
    };
    const data = {
        today: '2026-01-24', balance: '9007199254740993', unpaid: '50', remainder: '-42',
        settlement: { start: '2025-12-25', end: '2026-01-24', income: '100', expense: '120', net: '-20' },
        settlement_budget: { month: '2025-12', total: '100', remaining: '-20' },
        recurring: { count: 2, income: '5000000', expense: '12500' },
        cards: [{
            id: '1', name: '<card>', next: { date: '2026-01-24', amount: '22', count: 2 },
            overdue: { amount: '11', count: 1 }, undated: { amount: '0', count: 0 },
            invalid_date: { amount: '7', count: 1 },
        }],
    };
    let rendered;
    const navigation = [];
    const context = createContext({ window: { go: (page) => navigation.push(page) } });
    const source = await readFile(new URL('./dashboard.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link(() => new SyntheticModule(['api', 'cloneTemplate', 'loadTemplates', 'money', 'shell'], function () {
        this.setExport('api', async () => data);
        this.setExport('loadTemplates', async () => ({}));
        this.setExport('cloneTemplate', (_, id) => id === 'card-row' ? { firstElementChild: card } : page);
        this.setExport('money', (value) => BigInt(value).toLocaleString('ko-KR'));
        this.setExport('shell', (...args) => { rendered = args; });
    }, { context }));
    await module.evaluate();
    await module.namespace.dashboard(4);
    assert.equal(nodes.get('#dashboard-date').textContent, '기준일: 2026-01-24');
    assert.equal(nodes.get('#dashboard-weekday').textContent, '오늘은 4번째 토요일입니다.');
    assert.equal(nodes.get('#dashboard-weekday').hidden, false);
    assert.equal(nodes.get('#dashboard-balance').textContent, '9,007,199,254,740,993');
    assert.equal(nodes.get('#dashboard-remainder').classList.red, true);
    assert.equal(nodes.get('#dashboard-net').textContent, '-20');
    assert.equal(nodes.get('#dashboard-budget').textContent, '지출 예산: 100원 · 잔여 예산: -20원 (소진율 120.0%)');
    assert.equal(nodes.get('#dashboard-budget').classList.red, true);
    assert.equal(nodes.get('#dashboard-budget').hidden, false);
    assert.match(nodes.get('#dashboard-period').textContent, /2025-12-25 ~ 2026-01-24/);
    assert.equal(cardNodes.get('.name').textContent, '<card>');
    assert.equal(cardNodes.get('.next').textContent, '22 (2건)');
    assert.equal(cardNodes.get('.overdue').textContent, '11 (1건)');
    assert.equal(cardNodes.get('.invalid').textContent, '7 (1건)');
    assert.equal(nodes.get('#dashboard-empty').hidden, true);
    assert.equal(nodes.get('#dashboard-recurring-count').textContent, '2');
    assert.equal(nodes.get('#dashboard-recurring-income').textContent, '5,000,000');
    assert.equal(nodes.get('#dashboard-recurring-expense').textContent, '12,500');
    nodes.get('#dashboard-recurring-open').onclick();
    assert.deepEqual(navigation, ['recurring']);
    assert.equal(rendered[0], '요약');
    assert.equal(rendered[2], 4);
    assert.notEqual(rendered[3], true);
});

test('formatWeekdayNotice computes nth weekday and marks the last occurrence in the month', async () => {
    const source = await readFile(new URL('./dashboard.js', import.meta.url), 'utf8');
    const context = createContext();
    const module = new SourceTextModule(source, { context });
    await module.link(() => new SyntheticModule(['api', 'cloneTemplate', 'loadTemplates', 'money', 'shell'], function () {
        for (const name of ['api', 'cloneTemplate', 'loadTemplates', 'money', 'shell']) {
            this.setExport(name, () => {});
        }
    }, { context }));
    await module.evaluate();
    const { formatWeekdayNotice } = module.namespace;
    assert.equal(formatWeekdayNotice('2026-12-05'), '오늘은 1번째 토요일입니다.');
    assert.equal(formatWeekdayNotice('2025-02-24'), '오늘은 4번째 월요일입니다. (마지막)');
    assert.equal(formatWeekdayNotice('2026-01-31'), '오늘은 5번째 토요일입니다. (마지막)');
    assert.equal(formatWeekdayNotice('2024-02-29'), '오늘은 5번째 목요일입니다. (마지막)');
    assert.equal(formatWeekdayNotice('2024-02-22'), '오늘은 4번째 목요일입니다.');
});
