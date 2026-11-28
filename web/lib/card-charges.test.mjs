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
