import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

test('calendar dates show weekday occurrence and month grid starts on Sunday', async () => {
    const source = await readFile(new URL('./calendar.js', import.meta.url), 'utf8');
    const context = createContext();
    const module = new SourceTextModule(source, { context });
    await module.link(() => new SyntheticModule(
        ['api', 'cloneTemplate', 'loadTemplates', 'money', 'monthShortcutTitle', 'shell', 'showError'],
        function () { for (const name of ['api', 'cloneTemplate', 'loadTemplates', 'money', 'monthShortcutTitle', 'shell', 'showError']) this.setExport(name, () => {}); },
        { context },
    ));
    await module.evaluate();
    const dates = module.namespace.monthGridDates('2024-02');
    assert.equal(dates.length % 7, 0);
    assert.equal(new Date(`${dates[0]}T00:00:00Z`).getUTCDay(), 0);
    assert.equal(dates.filter((date) => date.startsWith('2024-02-')).length, 29);
    assert.equal(module.namespace.monthGridDates('2026-08').length, 42);
    assert.throws(() => module.namespace.monthGridDates('2026-13'));
    assert.equal(module.namespace.formatSelectedDate('2026-05-31'), '05-31 (5번째 일요일, 마지막)');
    assert.equal(module.namespace.formatSelectedDate('2026-05-24'), '05-24 (4번째 일요일)');
});

test('createEvents groups ledger, account, card, and recurring details by displayed day', async () => {
    const source = await readFile(new URL('./calendar.js', import.meta.url), 'utf8');
    const context = createContext();
    const module = new SourceTextModule(source, { context });
    await module.link(() => new SyntheticModule(
        ['api', 'cloneTemplate', 'loadTemplates', 'money', 'monthShortcutTitle', 'shell', 'showError'],
        function () {
            for (const name of ['api', 'cloneTemplate', 'loadTemplates', 'monthShortcutTitle', 'shell', 'showError']) this.setExport(name, () => {});
            this.setExport('money', String);
        },
        { context },
    ));
    await module.evaluate();
    const events = module.namespace.createEvents({
        ledger: [{ date: '2024-02-10', recorded_date: '2024-02-12', title: '점심', income: '0', expense: '1000', category: '식비', memo: '' }],
        accounts: [{ date: '2024-02-10', recorded_date: '2024-02-10', account: '은행 생활비', title: '급여', deposit: '2000', withdrawal: '0', category: '', memo: '' }],
        card_charges: [{ date: '2024-02-10', card: '카드사 카드', title: '물건', amount: '3000', fee: '100', paid: false, category: '쇼핑', memo: '' }],
        card_payments: [{ date: '2024-02-20', card: '카드사 카드', title: '물건', amount: '3000', fee: '100', paid: false, memo: '' }],
    }, {
        rules: [{
            target_type: 'account', target_name: '은행 생활비', category_code: '11', category_name: '급여', title: '월급', amount: '5000',
            occurrences: [{ scheduled_date: '2024-02-25', status: 'pending' }],
        }],
    });
    assert.equal(events.get('2024-02-10').map((event) => event.kind).join(','), '가계부,통장,카드 사용');
    assert.equal(events.get('2024-02-10').map((event) => event.group).join(','), 'ledger,account,card');
    assert.equal(events.get('2024-02-10')[0].description, '입력일 2024-02-12 · 식비');
    assert.equal(events.get('2024-02-20')[0].kind, '카드 결제 예정');
    assert.match(events.get('2024-02-25')[0].amount, /출금/);
    assert.equal(events.get('2024-02-25')[0].group, 'account');
});
