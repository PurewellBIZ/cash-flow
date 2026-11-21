import { openCalculator } from './components/calculator.js';

export const state = {
    from: new Date().toISOString().slice(0, 7) + '-01',
    edit: null,
};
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
        for (const [label, page] of [['가계부', 'ledger'], ['통장', 'accounts'], ['카드', 'cards']]) {
            const button = document.createElement('button');
            button.type = 'button';
            button.textContent = label;
            button.onclick = () => window.go(page);
            actions.append(button);
        }
        const calculator = document.createElement('button');
        calculator.type = 'button';
        calculator.textContent = '계산기';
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
    const open = () => new Promise((resolve, reject) => {
        const dialog = document.querySelector('#app-alert');
        const onClose = () => resolve();
        dialog.querySelector('#app-alert-message').textContent = String(message);
        dialog.addEventListener('close', onClose, { once: true });
        try {
            dialog.showModal();
        } catch (error) {
            dialog.removeEventListener('close', onClose);
            reject(error);
        }
    });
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
