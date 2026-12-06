import { cloneTemplate } from '../lib.js';

const MAX = 9223372036854775807n;

const format = (value) => {
    const text = String(value ?? '');
    if (!text || text === '-') return text;
    const negative = text.startsWith('-');
    const digits = negative ? text.slice(1) : text;
    return `${negative ? '-' : ''}${digits.replace(/\B(?=(\d{3})+(?!\d))/g, ',')}`;
};

const parse = (value, allowNegative) => {
    const text = String(value ?? '').replace(/,/g, '').trim();
    const pattern = allowNegative ? /^-?\d+$/ : /^\d+$/;
    return pattern.test(text) ? text : null;
};

export function attachAmountInput(page, templates, {
    label,
    value = '',
    onChange,
    disabled = false,
    required = false,
    allowNegative = false,
    showActions = false,
    container = page.querySelector('#amount-input'),
}) {
    const component = cloneTemplate(templates, 'amount-input').firstElementChild;
    const labelElement = component.querySelector('.amount-input-label');
    const input = component.querySelector('.amount-input-field');
    component.querySelector('.amount-input-actions').hidden = !showActions;
    const error = component.querySelector('.search-error');
    let current = String(value ?? '');
    let cursor = null;

    const setError = (message) => {
        error.textContent = message;
        error.hidden = !message;
        input.setCustomValidity(message);
    };
    const setLabel = (nextLabel) => {
        labelElement.textContent = nextLabel;
    };
    const setValue = (nextValue) => {
        current = String(nextValue ?? '');
        input.value = format(current);
        setError('');
    };
    const increment = (amount) => {
        if (current === '-') {
            setError('정수 금액을 입력해야 합니다.');
            return;
        }
        const next = BigInt(current || 0) + BigInt(amount);
        if (next > MAX || (allowNegative && next < -MAX)) {
            setError('금액이 저장 가능한 범위를 벗어났습니다.');
            return;
        }
        setError('');
        current = next.toString();
        input.value = format(current);
        onChange(current);
    };

    setLabel(label);
    setValue(current);
    input.inputMode = allowNegative ? 'text' : 'numeric';
    input.disabled = disabled;
    input.required = required;
    input.pattern = allowNegative ? '-?[0-9][0-9,]*' : '[0-9][0-9,]*';
    input.oninput = (event) => {
        const text = event.target.value;
        if (!text && !required) {
            current = '';
            setError('');
            onChange(current);
            return;
        }
        const next = parse(text, allowNegative);
        if (next === null) {
            setError(allowNegative ? '정수 금액을 입력해야 합니다.' : '0 이상의 정수 금액을 입력해야 합니다.');
            return;
        }
        if (BigInt(next) > MAX || (allowNegative && BigInt(next) < -MAX)) {
            setError('금액이 저장 가능한 범위를 벗어났습니다.');
            return;
        }
        cursor = text.slice(0, event.target.selectionStart).replace(/,/g, '').length;
        current = next;
        setError('');
        input.value = format(current);
        onChange(current);
        if (cursor !== null) {
            let position = 0;
            let count = 0;
            while (position < input.value.length && count < cursor) {
                if (input.value[position] !== ',') count++;
                position++;
            }
            input.setSelectionRange(position, position);
            cursor = null;
        }
    };
    for (const button of component.querySelectorAll('[data-increment]')) {
        button.disabled = disabled;
        button.setAttribute('aria-label', `${label} ${button.textContent.slice(1)} 원 더하기`);
        button.onclick = () => increment(button.dataset.increment);
    }
    container.replaceChildren(component);
    return { setLabel, setValue };
}
