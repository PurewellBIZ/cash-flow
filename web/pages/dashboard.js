import { api, cloneTemplate, loadTemplates, money, shell } from '../lib.js';

export async function dashboard(version) {
    const [templates, data] = await Promise.all([loadTemplates('dashboard'), api('/api/dashboard')]);
    const page = cloneTemplate(templates);
    page.querySelector('#dashboard-date').textContent = `기준일: ${data.today}`;
    page.querySelector('#dashboard-period').textContent =
        `${data.settlement.start} ~ ${data.settlement.end} (오늘까지 누적)`;
    for (const [selector, value] of [
        ['balance', data.balance], ['unpaid', data.unpaid], ['remainder', data.remainder],
        ['income', data.settlement.income], ['expense', data.settlement.expense], ['net', data.settlement.net],
    ]) {
        const element = page.querySelector(`#dashboard-${selector}`);
        element.textContent = money(value);
        element.classList.toggle('red', BigInt(value) < 0n);
    }
    const body = page.querySelector('tbody');
    const bucket = (value) => `${money(value.amount)} (${money(value.count)}건)`;
    for (const card of data.cards) {
        const row = cloneTemplate(templates, 'card-row').firstElementChild;
        row.querySelector('.name').textContent = card.name || `카드 ${card.id}`;
        row.querySelector('.date').textContent = card.next?.date || '-';
        row.querySelector('.next').textContent = card.next ? bucket(card.next) : '-';
        row.querySelector('.overdue').textContent = bucket(card.overdue);
        row.querySelector('.undated').textContent = bucket(card.undated);
        row.querySelector('.invalid').textContent = bucket(card.invalid_date);
        body.append(row);
    }
    page.querySelector('#dashboard-empty').hidden = data.cards.length !== 0;
    shell('대시보드', page, version, true);
}
