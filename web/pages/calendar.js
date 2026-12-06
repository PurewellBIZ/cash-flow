import { api, cloneTemplate, loadTemplates, money, monthShortcutTitle, shell, showError } from '../lib.js';

const weekdays = ['일요일', '월요일', '화요일', '수요일', '목요일', '금요일', '토요일'];
const eventCategories = [['ledger', '가계부'], ['account', '통장'], ['card', '카드']];

export function monthGridDates(month) {
    const first = new Date(`${month}-01T00:00:00Z`);
    if (!Number.isFinite(first.getTime()) || first.toISOString().slice(0, 7) !== month) {
        throw Error('조회 월이 올바르지 않습니다.');
    }
    const cursor = new Date(first);
    cursor.setUTCDate(1 - cursor.getUTCDay());
    const dates = [];
    do {
        dates.push(cursor.toISOString().slice(0, 10));
        cursor.setUTCDate(cursor.getUTCDate() + 1);
    } while (cursor.getUTCMonth() === first.getUTCMonth() || cursor.getUTCDay() !== 0);
    return dates;
}

function localDate() {
    const now = new Date();
    return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
}

function localMonth() {
    const now = new Date();
    return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}`;
}

function addEvent(events, date, event) {
    if (!date) return;
    if (!events.has(date)) events.set(date, []);
    events.get(date).push(event);
}

function makeEvent(group, kind, title, amount, description = '', status = '') {
    return { group, kind, title, amount, description, status };
}

export function createEvents(data, recurring) {
    const events = new Map();
    for (const row of data.ledger) {
        const amounts = [];
        if (BigInt(row.income) !== 0n) amounts.push(`수입 ${money(row.income)}원`);
        if (BigInt(row.expense) !== 0n) amounts.push(`지출 ${money(row.expense)}원`);
        const dates = row.date !== row.recorded_date ? `입력일 ${row.recorded_date} · ` : '';
        addEvent(events, row.date, makeEvent('ledger', '가계부', row.title, amounts.join(' · '), `${dates}${row.category}${row.memo ? ` · ${row.memo}` : ''}`));
    }
    for (const row of data.accounts) {
        const amounts = [];
        if (BigInt(row.deposit) !== 0n) amounts.push(`입금 ${money(row.deposit)}원`);
        if (BigInt(row.withdrawal) !== 0n) amounts.push(`출금 ${money(row.withdrawal)}원`);
        const dates = row.date !== row.recorded_date ? `입력일 ${row.recorded_date} · ` : '';
        addEvent(events, row.date, makeEvent('account', '통장', row.title, amounts.join(' · '), `${row.account} · ${dates}${row.category}${row.memo ? ` · ${row.memo}` : ''}`));
    }
    for (const row of data.card_charges) {
        addEvent(events, row.date, makeEvent('card', '카드 사용', row.title, `${money(row.amount)}원${BigInt(row.fee) ? ` · 수수료 ${money(row.fee)}원` : ''}`, `${row.card}${row.category ? ` · ${row.category}` : ''}${row.memo ? ` · ${row.memo}` : ''}`, row.paid ? '결제 완료' : '미결제'));
    }
    for (const row of data.card_payments) {
        addEvent(events, row.date, makeEvent('card', '카드 결제 예정', row.title, `${money(row.amount)}원${BigInt(row.fee) ? ` · 수수료 ${money(row.fee)}원` : ''}`, `${row.card}${row.memo ? ` · ${row.memo}` : ''}`, row.paid ? '결제 완료' : '미결제'));
    }
    for (const rule of recurring.rules) {
        for (const occurrence of rule.occurrences) {
            if (occurrence.status === 'inactive') continue;
            const amount = occurrence.applied_amount || rule.amount;
            const direction = rule.category_code.startsWith('0')
                ? (rule.target_type === 'account' ? '입금' : '수입')
                : (rule.target_type === 'account' ? '출금' : '지출');
            const kind = rule.target_type === 'account' ? '예약 통장'
                : rule.target_type === 'card' ? '예약 카드' : '예약 가계부';
            const group = rule.target_type === 'account' ? 'account'
                : rule.target_type === 'card' ? 'card' : 'ledger';
            const status = { pending: '예정', applied: '반영됨', skipped: '건너뜀' }[occurrence.status] || occurrence.status;
            addEvent(events, occurrence.scheduled_date, makeEvent(
                group,
                kind,
                rule.title,
                `${direction} ${money(amount)}원`,
                `${rule.target_name}${rule.category_name ? ` · ${rule.category_name}` : ''}${occurrence.warning ? ` · ${occurrence.warning}` : ''}`,
                status,
            ));
        }
    }
    return events;
}

export function formatSelectedDate(date) {
    const value = new Date(`${date}T00:00:00Z`);
    const nextWeekday = new Date(value);
    nextWeekday.setUTCDate(value.getUTCDate() + 7);
    const lastOccurrence = nextWeekday.getUTCMonth() !== value.getUTCMonth();
    return `${date.slice(5)} (${Math.ceil(value.getUTCDate() / 7)}번째 ${weekdays[value.getUTCDay()]}${lastOccurrence ? ', 마지막' : ''})`;
}

export async function calendar(version, initialMonth = '') {
    let month = initialMonth || localMonth();
    try {
        const templates = await loadTemplates('calendar');
        const page = cloneTemplate(templates);
        const monthInput = page.querySelector('.calendar-month');
        const grid = page.querySelector('.calendar-grid');
        const selectedTitle = page.querySelector('.calendar-selected-date');
        const holidaysNode = page.querySelector('.calendar-holidays');
        const eventGroups = page.querySelector('.calendar-event-groups');
        const categoryButtons = [...page.querySelectorAll('[data-calendar-category]')];
        const eventScroll = page.querySelector('.calendar-event-scroll');
        const empty = page.querySelector('.calendar-empty');
        let selectedDate = '';
        let requestId = 0;

        const renderDetails = (data, events, date) => {
            selectedDate = date;
            selectedTitle.textContent = formatSelectedDate(date);
            const holidays = data.holidays.filter((holiday) => holiday.date === date);
            holidaysNode.textContent = holidays.map((holiday) => holiday.name).join(' · ');
            holidaysNode.hidden = holidays.length === 0;
            const rows = events.get(date) || [];
            const grouped = new Map(eventCategories.map(([group]) => [group, []]));
            for (const event of rows) grouped.get(event.group)?.push(event);
            eventGroups.replaceChildren();
            for (const [group, label] of eventCategories) {
                const entries = grouped.get(group);
                if (!entries.length) continue;
                const section = document.createElement('section');
                const heading = document.createElement('strong');
                const list = document.createElement('ul');
                section.id = `calendar-group-${group}`;
                section.className = 'calendar-event-group';
                heading.textContent = label;
                list.className = 'calendar-event-list';
                for (const event of entries) {
                    const item = document.createElement('li');
                    const title = document.createElement('strong');
                    const amount = document.createElement('span');
                    const description = document.createElement('small');
                    title.textContent = `${event.kind} · ${event.title}`;
                    amount.textContent = event.amount;
                    description.textContent = [event.description, event.status].filter(Boolean).join(' · ');
                    item.append(title, amount);
                    if (description.textContent) item.append(description);
                    list.append(item);
                }
                section.append(heading, list);
                eventGroups.append(section);
            }
            empty.hidden = rows.length > 0;
            for (const button of categoryButtons) {
                button.disabled = !grouped.get(button.dataset.calendarCategory).length;
            }
            eventScroll.scrollTop = 0;
            for (const button of grid.querySelectorAll('button[data-date]')) {
                button.classList.toggle('selected', button.dataset.date === selectedDate);
                button.setAttribute('aria-pressed', String(button.dataset.date === selectedDate));
            }
        };

        const loadMonth = async () => {
            const currentRequest = ++requestId;
            const [data, recurring] = await Promise.all([
                api(`/api/calendar?month=${encodeURIComponent(month)}`),
                api(`/api/recurring?month=${encodeURIComponent(month)}`),
            ]);
            if (currentRequest !== requestId) return;
            const events = createEvents(data, recurring);
            const holidaysByDate = new Map();
            for (const holiday of data.holidays) {
                if (!holidaysByDate.has(holiday.date)) holidaysByDate.set(holiday.date, []);
                holidaysByDate.get(holiday.date).push(holiday);
            }
            grid.replaceChildren();
            for (const date of monthGridDates(month)) {
                const button = document.createElement('button');
                const heading = document.createElement('span');
                const day = document.createElement('span');
                const dateEvents = events.get(date) || [];
                const dayNames = holidaysByDate.get(date) || [];
                const holidayNames = dayNames.filter((holiday) => holiday.is_holiday);
                const sunday = new Date(`${date}T00:00:00Z`).getUTCDay() === 0;
                button.type = 'button';
                button.dataset.date = date;
                button.className = 'calendar-day';
                button.classList.toggle('outside-month', date.slice(0, 7) !== month);
                button.classList.toggle('holiday', sunday || holidayNames.length > 0);
                button.title = dayNames.map((holiday) => holiday.name).join(' · ');
                button.setAttribute('role', 'gridcell');
                const countByGroup = Object.fromEntries(eventCategories.map(([group]) => [
                    group,
                    dateEvents.filter((event) => event.group === group).length,
                ]));
                button.setAttribute('aria-label', `${formatSelectedDate(date)}${button.title ? ` · ${button.title}` : ''}${dateEvents.length ? ` · 가계부 ${countByGroup.ledger}건 · 통장 ${countByGroup.account}건 · 카드 ${countByGroup.card}건` : ''}`);
                heading.className = 'calendar-day-heading';
                day.textContent = String(Number(date.slice(8)));
                heading.append(day);
                if (dayNames.length) {
                    const holiday = document.createElement('small');
                    holiday.className = 'calendar-day-holiday';
                    holiday.textContent = dayNames.map((item) => item.name).join(' · ');
                    heading.append(holiday);
                }
                button.append(heading);
                if (dateEvents.length) {
                    const counts = document.createElement('small');
                    counts.className = 'calendar-day-counts';
                    for (const [group, label] of eventCategories) {
                        const count = document.createElement('span');
                        count.textContent = `${label}:${countByGroup[group]}`;
                        counts.append(count);
                    }
                    button.append(counts);
                }
                button.onclick = () => {
                    if (date.slice(0, 7) !== month) {
                        month = date.slice(0, 7);
                        monthInput.value = month;
                        runLoad();
                    } else {
                        renderDetails(data, events, date);
                    }
                };
                grid.append(button);
            }
            const today = localMonth() === month ? localDate() : `${month}-01`;
            renderDetails(data, events, today);
        };

        monthInput.value = month;
        const shiftMonth = (offset) => {
            const date = new Date(`${month}-01T00:00:00Z`);
            date.setUTCMonth(date.getUTCMonth() + offset);
            const year = date.getUTCFullYear();
            if (year < 1 || year > 9999) return;
            month = `${String(year).padStart(4, '0')}-${String(date.getUTCMonth() + 1).padStart(2, '0')}`;
            monthInput.value = month;
            runLoad();
        };
        const runLoad = () => loadMonth().catch((error) => showError(error, version, '달력'));
        monthInput.onchange = () => {
            if (!/^\d{4}-(0[1-9]|1[0-2])$/.test(monthInput.value)) {
                showError(Error('조회 월이 올바르지 않습니다.'), version, '달력');
                return;
            }
            month = monthInput.value;
            runLoad();
        };
        for (const button of page.querySelectorAll('[data-month-offset]')) {
            const offset = Number(button.dataset.monthOffset);
            button.title = monthShortcutTitle(offset);
            button.onclick = () => shiftMonth(offset);
        }
        page.querySelector('.calendar-today').onclick = () => {
            month = localMonth();
            monthInput.value = month;
            runLoad();
        };
        for (const button of categoryButtons) {
            button.onclick = () => page.querySelector(`#calendar-group-${button.dataset.calendarCategory}`)
                ?.scrollIntoView({ behavior: 'smooth', block: 'start' });
        }
        await loadMonth();
        shell('달력', page, version, true);
    } catch (error) {
        showError(error, version, '달력');
    }
}
