import { openCalculator } from './components/calculator.js';

export const state = {
    from: new Date().toISOString().slice(0, 7) + '-01',
    edit: null,
};
export function calculatorMode(value) {
    return value === 'component' ? 'component' : 'system';
}
export function platform() {
    const value = document.documentElement.dataset.platform;
    if (!['windows', 'macos', 'linux'].includes(value)) throw Error('플랫폼을 확인할 수 없습니다.');
    return value;
}
export function primaryModifier(event) {
    return platform() === 'macos'
        ? event.metaKey && !event.ctrlKey
        : event.ctrlKey && !event.metaKey;
}
export function monthShortcutTitle(offset) {
    const shortcut = {
        '-12': 'Shift+,',
        '-1': ',',
        '1': '.',
        '12': 'Shift+.',
    }[offset];
    if (!shortcut) throw Error('날짜 단축키가 올바르지 않습니다.');
    return `${platform() === 'macos' ? '⌘' : 'Ctrl'}+${shortcut}`;
}
export function setFontFamily(value = 'Malgun Gothic') {
    if (!['Malgun Gothic', 'Gulim', 'Dotum', 'Batang', 'Gungsuh', 'system-ui'].includes(value)) {
        throw Error('글꼴 설정이 올바르지 않습니다.');
    }
    const selected = platform() !== 'windows' || value === 'system-ui' ? 'system-ui' : `"${value}"`;
    document.body.style.fontFamily = `${selected}, "Apple SD Gothic Neo", "Noto Sans CJK KR", "Noto Sans KR", sans-serif`;
}
export function setFontSize(value = '14') {
    if (!['12', '14', '16', '18'].includes(value)) throw Error('글꼴 크기 설정이 올바르지 않습니다.');
    document.documentElement.style.setProperty('--font-scale', String(Number(value) / 14));
}
export const money = (value) => {
    try {
        return BigInt(value || 0).toLocaleString('ko-KR');
    } catch {
        return Number(value || 0).toLocaleString('ko-KR');
    }
};
export const shortDate = (value) => {
    const text = String(value ?? '');
    return /^\d{4}-\d{2}-\d{2}$/.test(text) ? text.slice(2) : text;
};

export function attachSelectWheel(select) {
    select.addEventListener('wheel', (event) => {
        if (select.disabled || select.selectedIndex < 0 || !event.deltaY ||
            event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
        event.preventDefault();
        const next = Math.max(0, Math.min(select.options.length - 1, select.selectedIndex + Math.sign(event.deltaY)));
        if (next === select.selectedIndex) return;
        select.selectedIndex = next;
        select.dispatchEvent(new Event('change', { bubbles: true }));
    }, { passive: false });
}

export function attachEnterNavigation(form, categoryPicker, { includeSelect = false } = {}) {
    form.addEventListener('keydown', (event) => {
        if (event.key !== 'Enter' || event.defaultPrevented || event.isComposing ||
            event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
        const target = event.target;
        const category = target.matches('.category-picker-trigger');
        if (!target.matches('input:not([type="hidden"])') && !(includeSelect && target.matches('select')) && !category) return;
        if (category && !form.elements.namedItem('category_code').value) return;
        event.preventDefault();
        const focusable = [...form.querySelectorAll('input:not([type="hidden"]), select, textarea, button, [tabindex]')]
            .filter((element) => element.tabIndex >= 0 && !element.matches(':disabled') && element.getClientRects().length);
        const index = focusable.indexOf(target);
        const next = index < 0 ? null : focusable[index + 1];
        if (!next) return;
        next.focus();
        if (next.matches('.category-picker-trigger')) categoryPicker.open();
    });
}

export async function api(url, options) {
    const response = await fetch(url, { headers: { 'Content-Type': 'application/json' }, ...options });
    const text = await response.text();
    let data;
    try {
        data = text ? JSON.parse(text) : {};
    } catch {
        throw Error(text.trim() ? `서버 응답이 올바르지 않습니다: ${text.trim()}` : '서버 응답이 올바르지 않습니다.');
    }
    if (!response.ok) throw Error(data.error || '요청에 실패했습니다.');
    return data;
}
const templates = new Map();
let navigation = 0;
let navigationGuard = null;
let alertCount = 0;
let alertQueue = Promise.resolve();

export function beginNavigation() {
    if (alertCount > 0) return null;
    if (navigationGuard && !navigationGuard()) return null;
    navigationGuard = null;
    return ++navigation;
}

export function setNavigationGuard(guard) {
    navigationGuard = guard;
}

export function isCurrent(version) {
    return navigation === version;
}

export async function loadTemplates(page) {
    if (!templates.has(page)) {
        const path = page.startsWith('components/') ? page : `pages/${page}`;
        const request = fetch(`/assets/${path}.html`).then(async (response) => {
            if (!response.ok) throw Error(`화면을 불러오지 못했습니다: ${page} (${response.status})`);
            return new DOMParser().parseFromString(await response.text(), 'text/html');
        }).catch((error) => {
            templates.delete(page);
            throw error;
        });
        templates.set(page, request);
    }
    return templates.get(page);
}

export function cloneTemplate(document, id = 'page') {
    const template = document.getElementById(id);
    if (!(template instanceof HTMLTemplateElement)) {
        throw Error(`화면 템플릿을 찾을 수 없습니다: ${id}`);
    }
    return template.content.cloneNode(true);
}

export function shell(title, body, version, shortcuts = false) {
    if (!isCurrent(version)) return false;
    const heading = document.createElement('h2');
    heading.textContent = title;
    if (shortcuts) {
        heading.classList.add('page-heading');
        heading.setAttribute('aria-label', title);
        const actions = document.createElement('span');
        actions.className = 'page-shortcuts';
        for (const [label, page] of [['📄요약', 'dashboard'], ['🏠가계부 (F1)', 'ledger'], ['🏧통장 (F2)', 'accounts'], ['💳카드 (F3)', 'cards'], ['🧷고정 거래', 'recurring'], ['📅달력', 'calendar']]) {
            const button = document.createElement('button');
            button.type = 'button';
            button.textContent = label;
            button.onclick = () => window.go(page);
            actions.append(button);
        }
        const calculator = document.createElement('button');
        calculator.type = 'button';
        calculator.textContent = '💾계산기 (F9)';
        calculator.onclick = () => runAction(async () => {
            calculator.disabled = true;
            try {
                await openCalculator(calculator);
            } finally {
                calculator.disabled = false;
            }
        });
        actions.append(calculator);
        heading.append(actions);
    }
    document.querySelector('#app').replaceChildren(heading, body);
    return true;
}

export function showError(error, version, title = '오류') {
    const message = document.createElement('p');
    message.className = 'category-error';
    message.textContent = error.message;
    shell(title, message, version);
}

export function showAlert(message) {
    alertCount += 1;
    const open = () => window.alert(String(message));
    const current = alertQueue.then(open, open);
    const completed = current.finally(() => { alertCount -= 1; });
    alertQueue = completed;
    return completed.then(async () => {
        while (alertCount > 0) {
            try {
                await alertQueue;
            } catch (error) {
                console.error(error);
            }
        }
    });
}

export function runAction(action) {
    return action().catch(async (error) => {
        console.error(error);
        await showAlert(error.message);
    });
}
