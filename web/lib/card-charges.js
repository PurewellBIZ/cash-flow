function validDate(value) {
    if (!/^\d{4}-\d{2}-\d{2}$/.test(String(value || ''))) return false;
    const date = new Date(`${value}T00:00:00Z`);
    return !Number.isNaN(date.valueOf()) && date.toISOString().slice(0, 10) === value;
}

const daysInMonth = (year, month) => {
    if (month === 2) return year % 400 === 0 || (year % 4 === 0 && year % 100 !== 0) ? 29 : 28;
    return [4, 6, 9, 11].includes(month) ? 30 : 31;
};

const monthAt = (year, month, offset) => {
    const index = year * 12 + month - 1 + offset;
    const targetYear = Math.floor(index / 12);
    if (targetYear < 1 || targetYear > 9999) return null;
    return { year: targetYear, month: index % 12 + 1 };
};

const dateInMonth = (year, month, day) => (
    `${String(year).padStart(4, '0')}-${String(month).padStart(2, '0')}-${String(Math.min(day, daysInMonth(year, month))).padStart(2, '0')}`
);

export function nextCardPayDate(usedDate, card) {
    if (!validDate(usedDate)) return '';
    const match = String(card?.pay_day || '').trim().match(/^(0?[1-9]|[12]\d|3[01])\s*일?$/);
    if (!match) return '';
    const day = Number(match[1]);
    const [year, month] = usedDate.split('-').map(Number);
    const billing = [
        card.billing_start_month, card.billing_start_day,
        card.billing_end_month, card.billing_end_day,
    ];
    const billingValues = billing.map((value) => value == null || value === '' ? NaN : Number(value));
    const [startMonth, startDay, endMonth, endDay] = billingValues;
    if (billingValues.every(Number.isInteger)
        && startMonth >= -2 && startMonth <= 0
        && endMonth >= -2 && endMonth <= 0
        && startDay >= 1 && startDay <= 31
        && endDay >= 1 && endDay <= 31
        && (startMonth < endMonth || (startMonth === endMonth && startDay <= endDay))) {
        for (let offset = 0; offset <= 2; offset++) {
            const paymentMonth = monthAt(year, month, offset);
            if (!paymentMonth) return '';
            const periodStartMonth = monthAt(paymentMonth.year, paymentMonth.month, startMonth);
            const periodEndMonth = monthAt(paymentMonth.year, paymentMonth.month, endMonth);
            if (!periodStartMonth || !periodEndMonth) return '';
            const periodStart = dateInMonth(periodStartMonth.year, periodStartMonth.month, startDay);
            const periodEnd = dateInMonth(periodEndMonth.year, periodEndMonth.month, endDay);
            const paymentDate = dateInMonth(paymentMonth.year, paymentMonth.month, day);
            if (usedDate >= periodStart && usedDate <= periodEnd && paymentDate >= usedDate) {
                return paymentDate;
            }
        }
        return '';
    }

    const current = dateInMonth(year, month, day);
    if (current >= usedDate) return current;
    const nextMonth = monthAt(year, month, 1);
    return nextMonth ? dateInMonth(nextMonth.year, nextMonth.month, day) : '';
}

export function daysUntilPayment(payDate, currentDate) {
    if (!validDate(payDate) || !validDate(currentDate)) return null;
    return (Date.parse(`${payDate}T00:00:00Z`) - Date.parse(`${currentDate}T00:00:00Z`)) / 86400000;
}

export function maturityStatus(date, active, today) {
    const days = daysUntilPayment(date, today);
    const alert = active === 1 && days !== null && days <= 30;
    let text = date || '—';
    if (alert) text += days < 0 ? ` (만기 경과 ${-days}일)` : days === 0 ? ' (오늘 만기)' : ` (${days}일 후 만기)`;
    return { text, alert };
}

export function shiftMonth(value, offset) {
    const [year, month] = value.split('-').map(Number);
    const index = (year - 1) * 12 + month - 1 + offset;
    const nextYear = Math.floor(index / 12) + 1;
    if (nextYear < 1 || nextYear > 9999) return value;
    return `${String(nextYear).padStart(4, '0')}-${String(index % 12 + 1).padStart(2, '0')}`;
}
