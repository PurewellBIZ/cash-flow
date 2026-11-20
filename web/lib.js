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
    const data = await response.json();
    if (!response.ok) throw Error(data.error || '요청에 실패했습니다.');
    return data;
}
const templates = new Map();
let navigation = 0;

export function beginNavigation() {
    return ++navigation;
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

export function shell(title, body, version) {
    if (!isCurrent(version)) return false;
    const heading = document.createElement('h2');
    heading.textContent = title;
    document.querySelector('#app').replaceChildren(heading, body);
    return true;
}

export function showError(error, version, title = '오류') {
    const message = document.createElement('p');
    message.className = 'category-error';
    message.textContent = error.message;
    shell(title, message, version);
}

export function runAction(action) {
    return action().catch((error) => {
        console.error(error);
        alert(error.message);
    });
}
