import { api, cloneTemplate, loadTemplates, money, shell } from '../lib.js';

const weekdays = ['일요일', '월요일', '화요일', '수요일', '목요일', '금요일', '토요일'];

export function formatWeekdayNotice(today) {
    if (!/^\d{4}-\d{2}-\d{2}$/.test(today || '')) return '';
    const [year, month, day] = today.split('-').map(Number);
    const date = new Date(Date.UTC(year, month - 1, day));
    if (date.getUTCFullYear() !== year || date.getUTCMonth() + 1 !== month || date.getUTCDate() !== day) {
        return '';
    }
    const nth = Math.floor((day - 1) / 7) + 1;
    const daysInMonth = new Date(Date.UTC(year, month, 0)).getUTCDate();
    const lastSuffix = day + 7 > daysInMonth ? ' (마지막)' : '';
    return `오늘은 ${nth}번째 ${weekdays[date.getUTCDay()]}입니다.${lastSuffix}`;
}

export async function dashboard(version) {
    const [templates, data] = await Promise.all([loadTemplates('dashboard'), api('/api/dashboard')]);
    const page = cloneTemplate(templates);
    page.querySelector('#dashboard-date').textContent = `기준일: ${data.today}`;
    const weekday = page.querySelector('#dashboard-weekday');
    const notice = formatWeekdayNotice(data.today);
    weekday.textContent = notice;
    weekday.hidden = !notice;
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
    const budgetNode = page.querySelector('#dashboard-budget');
    if (data.settlement_budget) {
        const total = BigInt(data.settlement_budget.total);
        const remaining = BigInt(data.settlement_budget.remaining);
        const expense = BigInt(data.settlement.expense);
        let rate;
        if (total === 0n) {
            rate = expense > 0n ? '초과' : '0.0%';
        } else {
            const sign = expense < 0n ? -1n : 1n;
            const absExpense = expense < 0n ? -expense : expense;
            const tenths = sign * ((absExpense * 1000n + total / 2n) / total);
            const frac = tenths < 0n ? -(tenths % 10n) : (tenths % 10n);
            rate = `${tenths / 10n}.${frac}%`;
        }
        budgetNode.textContent = `지출 예산: ${money(total)}원 · 잔여 예산: ${money(remaining)}원 (소진율 ${rate})`;
        budgetNode.classList.toggle('red', remaining < 0n);
        budgetNode.hidden = false;
    } else {
        budgetNode.textContent = '';
        budgetNode.classList.toggle('red', false);
        budgetNode.hidden = true;
    }
    page.querySelector('#dashboard-recurring-count').textContent = money(data.recurring.count);
    page.querySelector('#dashboard-recurring-income').textContent = money(data.recurring.income);
    page.querySelector('#dashboard-recurring-expense').textContent = money(data.recurring.expense);
    page.querySelector('#dashboard-recurring-open').onclick = () => window.go('recurring');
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
    shell('요약', page, version, true);
}
