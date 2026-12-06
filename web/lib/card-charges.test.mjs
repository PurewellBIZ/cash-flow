import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { SourceTextModule } from 'node:vm';

test('card month navigation crosses years and stays within the supported range', async () => {
    const source = await readFile(new URL('./card-charges.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source);
    await module.link(() => {});
    await module.evaluate();
    const { shiftMonth } = module.namespace;

    assert.equal(shiftMonth('2026-01', -1), '2025-12');
    assert.equal(shiftMonth('2026-12', 1), '2027-01');
    assert.equal(shiftMonth('0001-01', -1), '0001-01');
    assert.equal(shiftMonth('9999-12', 1), '9999-12');
    assert.equal(shiftMonth('2026-02', -12), '2025-02');
    assert.equal(shiftMonth('2026-02', 12), '2027-02');
    assert.equal(shiftMonth('0001-02', -12), '0001-02');
    assert.equal(shiftMonth('9999-11', 12), '9999-11');
});

test('first card payment date follows the configured billing period', async () => {
    const source = await readFile(new URL('./card-charges.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source);
    await module.link(() => {});
    await module.evaluate();
    const { nextCardPayDate } = module.namespace;
    const card = {
        pay_day: '13',
        billing_start_month: -1,
        billing_start_day: 1,
        billing_end_month: -1,
        billing_end_day: 31,
    };

    assert.equal(nextCardPayDate('2026-12-01', card), '2027-01-13');
    assert.equal(nextCardPayDate('2026-12-03', card), '2027-01-13');
    assert.equal(nextCardPayDate('2026-11-30', card), '2026-12-13');
    assert.equal(nextCardPayDate('2026-12-20', card), '2027-01-13');
    assert.equal(nextCardPayDate('2026-12-03', { pay_day: '13' }), '2026-12-13');
});

test('only active accounts with valid maturity dates within 30 days or overdue are flagged', async () => {
    const source = await readFile(new URL('./card-charges.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source);
    await module.link(() => {});
    await module.evaluate();
    const { maturityStatus } = module.namespace;
    const today = '2026-01-31';

    assert.equal(maturityStatus('2026-03-02', 1, today).text, '2026-03-02 (30일 후 만기)');
    assert.equal(maturityStatus('2026-03-03', 1, today).alert, false);
    assert.equal(maturityStatus(today, 1, today).text, '2026-01-31 (오늘 만기)');
    assert.equal(maturityStatus('2026-01-30', 1, today).text, '2026-01-30 (만기 경과 1일)');
    assert.equal(maturityStatus('2026-01-30', 0, today).alert, false);
    assert.equal(maturityStatus('2026-01-30', null, today).alert, false);
    assert.equal(maturityStatus('2026-02-30', 1, today).alert, false);
    assert.equal(maturityStatus(null, 1, today).text, '—');
});
