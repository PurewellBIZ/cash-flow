export function fraction(text) {
    const [whole, decimal = ''] = text.split('.');
    return [BigInt(whole + decimal), 10n ** BigInt(decimal.length)];
}

export function calculate([a, b], [c, d], operator) {
    if (operator === '+') return [a * d + c * b, b * d];
    if (operator === '-') return [a * d - c * b, b * d];
    if (operator === '*') return [a * c, b * d];
    if (c === 0n) throw Error('0으로 나눌 수 없습니다.');
    return [a * d, b * c];
}

export function format([numerator, denominator]) {
    const negative = (numerator < 0n) !== (denominator < 0n);
    numerator = numerator < 0n ? -numerator : numerator;
    denominator = denominator < 0n ? -denominator : denominator;
    const whole = numerator / denominator;
    let remainder = numerator % denominator;
    let decimal = '';
    while (remainder && decimal.length < 12) {
        remainder *= 10n;
        decimal += (remainder / denominator).toString();
        remainder %= denominator;
    }
    return `${negative && numerator ? '-' : ''}${whole}${decimal ? '.' + decimal : ''}${remainder ? '…' : ''}`;
}

export function groupDigits(text) {
    return text.replace(/^-?\d+/, (whole) => whole.replace(/\B(?=(\d{3})+(?!\d))/g, ','));
}

export function parsePastedNumber(text) {
    let number = text.normalize('NFKC').trim().replace(/\u2212/g, '-');
    const parenthesized = number.startsWith('(') && number.endsWith(')');
    if (parenthesized) number = number.slice(1, -1).trim();
    number = number.replace(/^([+-]?)\s*[₩$€£]\s*/, '$1').replace(/\s*원$/, '').trim();
    number = number.replace(/^([+-])\s+/, '$1');
    if (!/^[+-]?(?:(?:\d+|\d{1,3}(?:,\d{3})+)(?:\.\d*)?|\.\d+)$/.test(number)
        || (parenthesized && /^[+-]/.test(number))) {
        throw Error('붙여넣을 숫자를 확인해야 합니다.');
    }
    number = number.replace(/,/g, '').replace(/^\+/, '');
    if (parenthesized) number = '-' + number;
    number = number.replace(/^(-?)\./, '$10.').replace(/^(-?)0+(?=\d)/, '$1');
    if (number.length > 30) throw Error('숫자는 30자리까지 입력할 수 있습니다.');
    return number;
}
