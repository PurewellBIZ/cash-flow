import { cloneTemplate, monthShortcutTitle } from '../lib.js';

function shiftDate(value, monthOffset) {
    const [year, month, day] = value.split('-').map(Number);
    const date = new Date(0);
    date.setUTCHours(0, 0, 0, 0);
    date.setUTCFullYear(year, month - 1 + monthOffset, 1);

    const lastDay = new Date(0);
    lastDay.setUTCHours(0, 0, 0, 0);
    lastDay.setUTCFullYear(date.getUTCFullYear(), date.getUTCMonth() + 1, 0);
    date.setUTCDate(Math.min(day, lastDay.getUTCDate()));

    const nextYear = date.getUTCFullYear();
    if (nextYear < 1 || nextYear > 9999) return value;
    const part = (number) => String(number).padStart(2, '0');
    return `${String(nextYear).padStart(4, '0')}-${part(date.getUTCMonth() + 1)}-${part(date.getUTCDate())}`;
}

export function attachDatePicker(page, templates, {
    value,
    onChange,
    container = page.querySelector('#date-picker'),
}) {
    const component = cloneTemplate(templates, 'date-picker').firstElementChild;
    const input = component.querySelector('input[type="date"]');
    let current = String(value ?? '');
    input.value = current;

    const setValue = (nextValue) => {
        current = nextValue;
        input.value = current;
        onChange(current);
    };

    input.onchange = () => {
        if (input.value) setValue(input.value);
        else input.value = current;
    };
    for (const button of component.querySelectorAll('[data-month-offset]')) {
        button.title = monthShortcutTitle(button.dataset.monthOffset);
        button.onclick = () => {
            const nextValue = shiftDate(input.value, Number(button.dataset.monthOffset));
            if (nextValue !== input.value) setValue(nextValue);
        };
    }

    container.replaceChildren(component);
}
