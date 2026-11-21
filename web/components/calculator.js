import { api, cloneTemplate, loadTemplates } from '../lib.js';
import { createModal } from './modal.js';
import { calculate, format, fraction, groupDigits, parsePastedNumber } from './calculator-math.mjs';

export async function openCalculator(trigger) {
    const settings = await api('/api/settings');
    if (!trigger.isConnected) return;
    const mode = settings.calculator_mode ?? 'windows';
    if (mode === 'windows') {
        if (!window.ipc?.postMessage) throw Error('Windows 계산기를 실행할 수 없습니다.');
        window.ipc.postMessage('open-calculator');
        return;
    }
    if (mode !== 'component') throw Error('계산기 설정이 올바르지 않습니다.');

    const [templates, modalTemplates] = await Promise.all([
        loadTemplates('components/calculator'),
        loadTemplates('components/modal'),
    ]);
    if (!trigger.isConnected) return;
    const component = cloneTemplate(templates, 'calculator');
    const heading = component.querySelector('#calculator-title');
    const content = component.querySelector('.calculator-content');
    const display = content.querySelector('.calculator-display');
    const message = content.querySelector('.calculator-message');
    const modal = createModal(modalTemplates, {
        trigger, heading, content, onClose: () => modal.element.remove(),
    });
    modal.dialog.classList.add('calculator-dialog');
    document.querySelector('#app').append(modal.element);
    let input = '0';
    let value = [0n, 1n];
    let saved = null;
    let operator = null;
    let replace = true;
    let revision = 0;

    const press = (key) => {
        revision++;
        message.textContent = '';
        if (key === 'clear') {
            input = '0';
            value = [0n, 1n];
            saved = operator = null;
            replace = true;
        } else if (key === 'backspace') {
            if (replace) return;
            input = input.slice(0, -1);
            if (!input || input === '-') input = '0';
            value = fraction(input);
        } else if (/^[0-9.]$/.test(key)) {
            if (replace) input = '0';
            replace = false;
            if (key === '.' && input.includes('.')) return;
            if (input.length >= 30) {
                message.textContent = '숫자는 30자리까지 입력할 수 있습니다.';
                return;
            }
            input = key === '.' ? input + '.' : input === '0' ? key : input === '-0' ? '-' + key : input + key;
            value = fraction(input);
        } else if (['+', '-', '*', '/', '='].includes(key)) {
            if (operator && !replace) {
                try {
                    value = calculate(saved, value, operator);
                } catch (error) {
                    message.textContent = error.message;
                    return;
                }
            }
            saved = key === '=' ? null : value;
            operator = key === '=' ? null : key;
            replace = true;
        } else {
            return;
        }
        display.textContent = groupDigits(replace ? format(value) : input);
        if (display.textContent.endsWith('…')) message.textContent = '소수점 12자리 이후는 생략했습니다.';
    };
    content.querySelectorAll('[data-key]').forEach((button) => {
        button.onclick = () => press(button.dataset.key);
    });
    const displayedNumber = () => display.textContent.replace(/,/g, '').replace(/…$/, '');
    const pasteNumber = (text) => {
        const next = parsePastedNumber(text);
        input = next;
        value = fraction(next);
        replace = false;
        revision++;
        display.textContent = groupDigits(input);
        message.textContent = '';
    };
    content.querySelector('.calculator-copy').onclick = async () => {
        try {
            if (!navigator.clipboard?.writeText) throw Error('클립보드를 사용할 수 없습니다.');
            const truncated = display.textContent.endsWith('…');
            await navigator.clipboard.writeText(displayedNumber());
            message.textContent = truncated ? '소수점 12자리 이후를 생략해 복사했습니다.' : '복사했습니다.';
        } catch (error) {
            message.textContent = `복사하지 못했습니다: ${error.message}`;
        }
    };
    const pasteButton = content.querySelector('.calculator-paste');
    let pastePending = false;
    pasteButton.onclick = async () => {
        if (pastePending) {
            message.textContent = '붙여넣기를 처리 중입니다.';
            return;
        }
        const previousRevision = revision;
        pastePending = true;
        try {
            if (!navigator.clipboard?.readText) throw Error('클립보드를 사용할 수 없습니다.');
            const text = await navigator.clipboard.readText();
            if (!modal.element.isConnected) return;
            if (revision !== previousRevision) {
                message.textContent = '입력이 변경되어 붙여넣기를 취소했습니다.';
                return;
            }
            pasteNumber(text);
        } catch (error) {
            message.textContent = `붙여넣지 못했습니다: ${error.message}`;
        } finally {
            pastePending = false;
        }
    };
    modal.dialog.addEventListener('copy', (event) => {
        event.preventDefault();
        if (!event.clipboardData) {
            message.textContent = '클립보드에 복사할 수 없습니다.';
            return;
        }
        event.clipboardData.setData('text/plain', displayedNumber());
    });
    modal.dialog.addEventListener('paste', (event) => {
        event.preventDefault();
        if (!event.clipboardData) {
            message.textContent = '클립보드에서 붙여넣을 수 없습니다.';
            return;
        }
        try {
            pasteNumber(event.clipboardData.getData('text/plain'));
        } catch (error) {
            message.textContent = error.message;
        }
    });
    modal.dialog.addEventListener('keydown', (event) => {
        if (event.ctrlKey || event.metaKey || event.altKey) return;
        if (event.key === 'Enter' && event.target.matches('.modal-close, .calculator-clipboard')) return;
        const key = event.key === 'Enter' ? '=' : event.key === 'Backspace' ? 'backspace' : event.key;
        if (/^[0-9.+\-*/=]$/.test(key) || key === 'backspace') {
            event.preventDefault();
            press(key);
        }
    });
    modal.open();
    display.focus();
}
