function validDate(value) {
    if (!/^\d{4}-\d{2}-\d{2}$/.test(String(value || ''))) return false;
    const date = new Date(`${value}T00:00:00Z`);
    return !Number.isNaN(date.valueOf()) && date.toISOString().slice(0, 10) === value;
}

export function nextCardPayDate(usedDate, payDay) {
    if (!validDate(usedDate)) return '';
    const match = String(payDay || '').trim().match(/^(0?[1-9]|[12]\d|3[01])\s*일?$/);
    if (!match) return '';
    const day = Number(match[1]);
    const [year, month] = usedDate.split('-').map(Number);
    const dateForMonth = (targetYear, targetMonth) => {
        const lastDay = new Date(Date.UTC(targetYear, targetMonth, 0)).getUTCDate();
        return `${targetYear}-${String(targetMonth).padStart(2, '0')}-${String(Math.min(day, lastDay)).padStart(2, '0')}`;
    };
    const current = dateForMonth(year, month);
    if (current >= usedDate) return current;
    if (year === 9999 && month === 12) return '';
    return dateForMonth(month === 12 ? year + 1 : year, month === 12 ? 1 : month + 1);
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
