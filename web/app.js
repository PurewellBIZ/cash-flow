import { api, beginNavigation, showError } from './lib.js';
import { ledger } from './pages/ledger.js';
import { simple } from './pages/simple.js';
import { accounts } from './pages/accounts.js';
import { cards } from './pages/cards.js';
import { monthlyReport, annualReport } from './pages/reports.js';
import { settings } from './pages/settings.js';
import { categories } from './pages/categories.js';
import { items } from './pages/items.js';
import { search as searchPage } from './pages/search.js';

async function search(version) {
    return await searchPage(version);
}

let unlocked = false;

export async function go(page) {
    if (!unlocked) return;
    const version = beginNavigation();
    try {
        if (page === 'ledger') return await ledger(version);
        if (page === 'search') return await search(version);
        if (page === 'accounts') return await accounts(version);
        if (page === 'cards') return await cards(version);
        if (page === 'report') return await monthlyReport(version);
        if (page === 'year') return await annualReport(version);
        if (page === 'settings') return await settings(version);
        if (page === 'categories') return await categories(version);
        return await items(version);
    } catch (error) {
        showError(error, version);
    }
}

window.go = go;

async function start() {
    const app = document.querySelector('#app');
    try {
        const status = await api('/api/unlock');
        if (typeof status.locked !== 'boolean') throw Error('비밀번호 설정 응답이 올바르지 않습니다.');
        if (!status.locked) {
            unlocked = true;
            await go('ledger');
            return;
        }
        const content = document.querySelector('#unlock-page').content.cloneNode(true);
        const form = content.querySelector('form');
        const password = form.elements.namedItem('password');
        const message = form.querySelector('[role="alert"]');
        const button = form.querySelector('button');
        form.onsubmit = async (event) => {
            event.preventDefault();
            button.disabled = true;
            message.hidden = true;
            try {
                const result = await api('/api/unlock', {
                    method: 'POST',
                    body: JSON.stringify({ password: password.value }),
                });
                if (result.ok !== true) throw Error('비밀번호 확인 응답이 올바르지 않습니다.');
                unlocked = true;
                await go('ledger');
            } catch (error) {
                message.textContent = error.message;
                message.hidden = false;
                password.select();
            } finally {
                button.disabled = false;
            }
        };
        app.replaceChildren(content);
        password.focus();
    } catch (error) {
        const container = document.createElement('div');
        container.className = 'unlock-screen';
        const message = document.createElement('p');
        message.className = 'search-error';
        message.setAttribute('role', 'alert');
        message.textContent = `비밀번호 설정을 확인하지 못했습니다: ${error.message}`;
        const retry = document.createElement('button');
        retry.textContent = '다시 시도';
        retry.onclick = start;
        container.append(message, retry);
        app.replaceChildren(container);
    }
}

start();
