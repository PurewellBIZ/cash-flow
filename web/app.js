import { api, beginNavigation, cloneTemplate, isCurrent, loadTemplates, platform, primaryModifier, setFontFamily, setFontSize, showAlert, showError, runAction } from './lib.js';
import { ledger } from './pages/ledger.js';
import { dashboard } from './pages/dashboard.js';
import { calendar } from './pages/calendar.js';
import { recurring } from './pages/recurring.js';
import { accounts } from './pages/accounts.js';
import { cardPayment, cards } from './pages/cards.js';
import { paymentMethodManager } from './components/payment-method-manager.js';
import { monthlyReport, annualReport } from './pages/reports.js';
import { budgets } from './pages/budgets.js';
import { settings } from './pages/settings.js';
import { backups } from './pages/backups.js';
import { categories } from './pages/categories.js';
import { items } from './pages/items.js';
import { search as searchPage } from './pages/search.js';
import { databaseExportFinished, databaseExportPage, databaseExportProgress, databaseExportStarted, isDatabaseExportActive } from './pages/export.js';
import { openCalculator } from './components/calculator.js';
import { createModal } from './components/modal.js';
import { initMarkdownView } from './components/markdown-view.js';

async function search(version) {
    return await searchPage(version);
}

let unlocked = false;
let calendarUpdateActive = false;
let calendarUpdateTrigger = null;

window.startCalendarUpdate = () => {
    if (!unlocked || calendarUpdateActive || document.querySelector('.modal-backdrop:not([hidden])')) return;
    if (!window.ipc?.postMessage) {
        runAction(async () => { throw Error('파일 선택 창을 열 수 없습니다.'); });
        return;
    }
    calendarUpdateTrigger = document.activeElement;
    window.ipc.postMessage('calendar-update');
};

window.calendarUpdateStarted = () => {
    const overlay = document.querySelector('#calendar-update');
    calendarUpdateActive = true;
    overlay.querySelector('#calendar-update-status').textContent = '휴일 데이터를 가져오는 중...';
    overlay.querySelector('#calendar-update-progress').hidden = false;
    const progress = overlay.querySelector('#calendar-update-progress');
    progress.value = 5;
    progress.max = 100;
    overlay.querySelector('#calendar-update-close').hidden = true;
    overlay.hidden = false;
    overlay.onkeydown = (event) => {
        if (event.isComposing || event.keyCode === 229) return;
        const close = overlay.querySelector('#calendar-update-close');
        if (event.key === 'Tab') {
            event.preventDefault();
            (close.hidden ? overlay.querySelector('[role="dialog"]') : close).focus();
        } else if (event.key === 'Escape' && !close.hidden) {
            event.preventDefault();
            close.click();
        }
    };
    overlay.querySelector('[role="dialog"]').focus();
};

window.calendarUpdateFinished = (result) => {
    const overlay = document.querySelector('#calendar-update');
    const status = overlay.querySelector('#calendar-update-status');
    status.textContent = result.error
        ? `달력 업데이트 실패: ${result.error}`
        : `달력 업데이트 완료: 기존 데이터 ${result.deleted}건 삭제, 새 데이터 ${result.inserted}건 추가`;
    if (!result.error) {
        const settingsStatus = document.querySelector('#holiday-api-status');
        if (settingsStatus) {
            const parts = Object.fromEntries(new Intl.DateTimeFormat('en-CA', {
                timeZone: 'Asia/Seoul',
                year: 'numeric',
                month: '2-digit',
                day: '2-digit',
                hour: '2-digit',
                minute: '2-digit',
                hourCycle: 'h23',
            }).formatToParts(new Date()).map((part) => [part.type, part.value]));
            const timestamp = `${parts.year}-${parts.month}-${parts.day} ${parts.hour}:${parts.minute} (KST)`;
            settingsStatus.textContent = `API Key가 설정되어 있습니다. · 마지막 업데이트: ${timestamp}`;
        }
    }
    overlay.querySelector('#calendar-update-progress').hidden = true;
    const close = overlay.querySelector('#calendar-update-close');
    close.hidden = false;
    close.onclick = () => {
        overlay.hidden = true;
        calendarUpdateActive = false;
        calendarUpdateTrigger?.focus?.();
    };
    close.focus();
};

window.calendarUpdateProgress = (completed, total) => {
    const overlay = document.querySelector('#calendar-update');
    const progress = overlay.querySelector('#calendar-update-progress');
    progress.max = total;
    progress.value = completed;
    overlay.querySelector('#calendar-update-status').textContent =
        `휴일 데이터를 가져오는 중... ${completed}%`;
};

window.databaseExportStarted = databaseExportStarted;
window.databaseExportProgress = databaseExportProgress;
window.databaseExportFinished = databaseExportFinished;

export async function go(page, selectedId = '', selectedMonth = '', paymentPreview = null, paymentIds = null) {
    if (!unlocked || calendarUpdateActive || isDatabaseExportActive()) return;
    const version = beginNavigation();
    if (version === null) return;
    const show = async (lastPage, render) => {
        const result = await render();
        if (lastPage && isCurrent(version)) window.ipc?.postMessage?.(`current-page:${lastPage}`);
        return result;
    };
    try {
        const focus = { active: document.activeElement };
        if (page === 'accounts' || page === 'cards-manage') {
            const accountList = await api('/api/accounts');
            if (accountList.length === 0) {
                await showAlert('등록된 통장이 없습니다. 통장을 먼저 추가해야 합니다.');
                return await show('accounts', () => paymentMethodManager(version, 'accounts'));
            }
        }
        if (page === 'dashboard') return await show(page, () => dashboard(version));
        if (page === 'calendar') return await show(page, () => calendar(version, selectedMonth));
        if (page === 'recurring' || page === 'recurring-manage') {
            return await show(null, () => recurring(version, selectedMonth, page === 'recurring-manage'));
        }
        if (page === 'ledger') return await show(page, () => ledger(version, null, focus));
        if (page === 'search') return await show(null, () => search(version));
        if (page === 'accounts') return await show(page, () => accounts(version, selectedId, focus));
        if (page === 'cards') return await show(page, () => cards(version, selectedId, !selectedMonth, focus));
        if (page === 'card-payment') return await show('cards', () => cardPayment(version, selectedId, selectedMonth, paymentPreview, paymentIds));
        if (page === 'accounts-manage') return await show('accounts', () => paymentMethodManager(version, 'accounts', selectedId));
        if (page === 'cards-manage') return await show('cards', () => paymentMethodManager(version, 'cards', selectedId));
        if (page === 'report') return await show(null, () => monthlyReport(version, selectedMonth));
        if (page === 'year') return await show(null, () => annualReport(version));
        if (page === 'budgets') return await show(null, () => budgets(version, selectedMonth));
        if (page === 'settings') return await show(null, () => settings(version));
        if (page === 'export') return await show(null, () => databaseExportPage(version));
        if (page === 'backups') return await show(null, () => backups(version));
        if (page === 'categories') return await show(null, () => categories(version));
        return await show(null, () => items(version));
    } catch (error) {
        showError(error, version);
    }
}

window.go = go;

let openingAbout = false;
window.openAbout = () => {
    if (!unlocked || openingAbout || document.querySelector('.modal-backdrop:not([hidden])')) return;
    openingAbout = true;
    runAction(async () => {
        try {
            const app = document.querySelector('#app');
            const trigger = document.activeElement;
            const [info, templates, aboutTemplates] = await Promise.all([
                api('/api/about'), loadTemplates('components/modal'), loadTemplates('components/about'),
            ]);
            if (!app.isConnected || !trigger.isConnected || document.querySelector('.modal-backdrop:not([hidden])')) return;
            const date = new Date(Number(info.build_timestamp) * 1000);
            if (Number.isNaN(date.getTime())) throw Error('빌드 날짜가 올바르지 않습니다.');
            const about = cloneTemplate(aboutTemplates, 'about');
            const heading = about.querySelector('.about-heading');
            const content = about.querySelector('.about-content');
            for (const [selector, value] of [
                ['#about-name', info.name],
                ['#about-version', info.version],
                ['#about-build-date', date.toLocaleDateString('ko-KR')],
                ['#about-author', info.author],
                ['#about-copyright', info.copyright],
                ['#about-license', info.license],
            ]) {
                about.querySelector(selector).textContent = value;
            }
            const notice = about.querySelector('#about-notice');
            notice.innerHTML = info.notice;
            about.querySelector('#about-open-source-notices').addEventListener('click', (event) => {
                event.preventDefault();
                runAction(async () => {
                    if (!window.ipc?.postMessage) throw Error('오픈소스 알림 창을 열 수 없습니다.');
                    window.ipc.postMessage('open-third-party-notices');
                });
            });
            let stopNoticeScroll = () => {};
            const modal = createModal(templates, {
                trigger, heading, content, onClose: () => { stopNoticeScroll(); modal.element.remove(); },
            });
            modal.dialog.classList.add('about-dialog');
            app.append(modal.element);
            modal.open();
            stopNoticeScroll = initMarkdownView(notice.querySelector('.markdown-view'), {
                initialDelayMs: 5000, linesPerSecond: 0.5,
            });
        } finally {
            openingAbout = false;
        }
    });
};

function shortcutSubmit(button, shortcut, submit) {
    if (shortcut) button.dataset.shortcutSave = 'true';
    try {
        submit();
    } finally {
        delete button.dataset.shortcutSave;
    }
}

export function saveActiveInput(shortcut = false) {
    const active = document.activeElement;

    const rowButton = active.closest('tr')?.querySelector('.template-save, .item-save, .cat-save');
    if (rowButton && !rowButton.disabled && rowButton.getClientRects().length) {
        rowButton.click();
        return;
    }

    if (active instanceof HTMLButtonElement &&
        /저장/.test(active.textContent) &&
        !active.disabled &&
        active.getClientRects().length) {
        shortcutSubmit(active, shortcut, () => active.click());
        return;
    }

    const label = active.closest('label');
    const labelButton = label?.nextElementSibling;
    if (labelButton instanceof HTMLButtonElement && labelButton.textContent.trim() === '저장') {
        labelButton.click();
        return;
    }

    const form = active.form;
    if (form) {
        const saveButton = form.querySelector('.go, .group-submit')
            || (form.id ? document.querySelector(`[form="${form.id}"].go`) : null);
        if (saveButton && !saveButton.disabled && saveButton.getClientRects().length) {
            shortcutSubmit(saveButton, shortcut, () => form.requestSubmit(saveButton));
            return;
        }
        if (form.id === 'item-add' || form.id === 'cat-add') {
            form.requestSubmit();
            return;
        }
    }

    const budgetsButton = active.closest?.('.budgets-page')?.querySelector('.budgets-save');
    if (budgetsButton && !budgetsButton.disabled && budgetsButton.getClientRects().length) {
        const budgetsForm = document.querySelector('#budgets-form');
        shortcutSubmit(budgetsButton, shortcut, () => budgetsForm?.requestSubmit(budgetsButton));
        return;
    }

    const paymentMethodForm = active.closest('.payment-method-page')?.querySelector('form');
    if (paymentMethodForm) {
        const saveButton = paymentMethodForm.querySelector('.go');
        if (saveButton && !saveButton.disabled && saveButton.getClientRects().length) {
            shortcutSubmit(saveButton, shortcut, () => paymentMethodForm.requestSubmit(saveButton));
        }
        return;
    }

    if (active.closest('.ledger-row')) {
        const entryForm = document.querySelector('#ledger-form, #account-entry-form, #card-charge-form');
        const saveButton = entryForm?.querySelector('.go');
        if (saveButton && !saveButton.disabled && saveButton.getClientRects().length) {
            shortcutSubmit(saveButton, shortcut, () => entryForm.requestSubmit(saveButton));
        }
        return;
    }

    if (active === document.body) {
        const budgetsSave = document.querySelector('.budgets-save');
        const budgetsForm = document.querySelector('#budgets-form');
        if (budgetsForm && budgetsSave && !budgetsSave.disabled && budgetsSave.getClientRects().length) {
            shortcutSubmit(budgetsSave, shortcut, () => budgetsForm.requestSubmit(budgetsSave));
            return;
        }
        const entryForm = document.querySelector('#ledger-form, #account-entry-form, #card-charge-form');
        const saveButton = entryForm?.querySelector('.go');
        if (saveButton && !saveButton.disabled && saveButton.getClientRects().length) {
            shortcutSubmit(saveButton, shortcut, () => entryForm.requestSubmit(saveButton));
        }
    }
}

window.saveActiveInput = saveActiveInput;

document.addEventListener('keydown', (event) => {
    if (platform() !== 'windows' && !event.ctrlKey && !event.metaKey && !event.altKey &&
        !event.defaultPrevented && !event.isComposing && event.keyCode !== 229) {
        if (event.key === 'F5') {
            event.preventDefault();
            return;
        }
        if (event.key === 'F11') {
            event.preventDefault();
            runAction(async () => {
                if (!window.ipc?.postMessage) throw Error('창 모드를 변경할 수 없습니다.');
                window.ipc.postMessage('window-mode:toggle');
            });
            return;
        }
    }
    if (event.target.closest?.('.modal-backdrop')) return;
    if (primaryModifier(event) && !event.altKey && !event.defaultPrevented && !event.isComposing && event.keyCode !== 229) {
        const offset = !event.shiftKey && (event.key === ',' || event.code === 'Comma') ? -1
            : !event.shiftKey && (event.key === '.' || event.code === 'Period') ? 1
                : !event.shiftKey && event.key === '[' ? -12
                    : !event.shiftKey && event.key === ']' ? 12 : null;
        if (offset !== null && !document.querySelector('.modal-backdrop:not([hidden])')) {
            const button = document.querySelector(
                `#app .transaction-wrap .date-picker button[data-month-offset="${offset}"], ` +
                `#app .transaction-wrap .card-month-tools button[data-month-offset="${offset}"]`,
            );
            if (button) {
                event.preventDefault();
                if (!button.disabled) button.click();
            }
        }
        return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.defaultPrevented || event.isComposing || event.keyCode === 229) return;
    if (event.key === 'F1') {
        event.preventDefault();
        go('ledger');
    } else if (event.key === 'F2') {
        event.preventDefault();
        go('accounts');
    } else if (event.key === 'F3') {
        event.preventDefault();
        go('cards');
    } else if (event.key === 'F8') {
        const trigger = document.querySelector('#account-transfer-trigger');
        if (trigger) {
            event.preventDefault();
            trigger.click();
        }
    } else if (event.key === 'F9') {
        event.preventDefault();
        const trigger = document.querySelector('.page-shortcuts button:last-child') || document.activeElement;
        runAction(() => openCalculator(trigger));
    } else if (event.key === 'F12') {
        event.preventDefault();
        saveActiveInput(true);
    }
});

function setupCopyContextMenu() {
    const menu = document.createElement('div');
    menu.className = 'bulk-context-menu copy-context-menu';
    menu.setAttribute('role', 'menu');
    menu.hidden = true;
    const copyItem = document.createElement('button');
    copyItem.type = 'button';
    copyItem.setAttribute('role', 'menuitem');
    copyItem.textContent = '복사';
    menu.append(copyItem);
    document.body.append(menu);

    let copyText = '';
    const closeMenu = () => {
        menu.hidden = true;
        document.removeEventListener('pointerdown', closeOutside);
        document.removeEventListener('keydown', closeOnEscape);
    };
    const closeOutside = (event) => {
        if (!menu.contains(event.target)) closeMenu();
    };
    const closeOnEscape = (event) => {
        if (event.key === 'Escape') closeMenu();
    };

    document.addEventListener('contextmenu', (event) => {
        if (event.defaultPrevented) return;
        event.preventDefault();

        const target = event.target instanceof Element ? event.target : null;
        if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) {
            copyText = target.value.slice(target.selectionStart ?? 0, target.selectionEnd ?? 0);
        } else {
            copyText = document.getSelection()?.toString() ?? '';
        }
        if (!copyText) {
            closeMenu();
            return;
        }

        menu.hidden = false;
        const bounds = menu.getBoundingClientRect();
        menu.style.left = `${Math.max(0, Math.min(event.clientX, window.innerWidth - bounds.width))}px`;
        menu.style.top = `${Math.max(0, Math.min(event.clientY, window.innerHeight - bounds.height))}px`;
        document.addEventListener('pointerdown', closeOutside);
        document.addEventListener('keydown', closeOnEscape);
        copyItem.focus();
    });

    copyItem.onclick = async () => {
        const text = copyText;
        closeMenu();
        try {
            if (!navigator.clipboard?.writeText) throw Error('클립보드를 사용할 수 없습니다.');
            await navigator.clipboard.writeText(text);
        } catch (error) {
            showAlert(`복사하지 못했습니다: ${error.message}`);
        }
    };
}

setupCopyContextMenu();

async function start() {
    const app = document.querySelector('#app');
    try {
        const status = await api('/api/unlock');
        if (typeof status.locked !== 'boolean') throw Error('비밀번호 설정 응답이 올바르지 않습니다.');
        if (!status.locked) {
            unlocked = true;
            const settings = await api('/api/settings');
            setFontFamily(settings.font_family);
            setFontSize(settings.font_size);
            await go(initialPage(settings));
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
                const settings = await api('/api/settings');
                setFontFamily(settings.font_family);
                setFontSize(settings.font_size);
                await go(initialPage(settings));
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
        message.textContent = `앱을 시작하지 못했습니다: ${error.message}`;
        const retry = document.createElement('button');
        retry.textContent = '다시 시도';
        retry.onclick = start;
        container.append(message, retry);
        app.replaceChildren(container);
    }
}

function initialPage(settings) {
    if (settings.start_page === 'recent') {
        return ['dashboard', 'calendar', 'ledger', 'accounts', 'cards'].includes(settings.last_page)
            ? settings.last_page
            : 'dashboard';
    }
    return ['dashboard', 'ledger', 'accounts', 'cards', 'calendar'].includes(settings.start_page)
        ? settings.start_page
        : 'dashboard';
}

start();
