import { api, attachEnterNavigation, cloneTemplate, loadTemplates, money, runAction, shell, shortDate, showError, state } from '../lib.js';
import { attachCategoryPicker, requireCategory } from '../components/category-picker.js';
import { attachRowSelection } from '../components/row-selection.js';
import { attachAmountInput } from '../components/amount-input.js';
import { attachItemAutocomplete } from '../components/item-autocomplete.js';
import { attachDatePicker } from '../components/date-picker.js';

const today = () => {
    const date = new Date();
    const part = (value) => String(value).padStart(2, '0');
    return `${date.getFullYear()}-${part(date.getMonth() + 1)}-${part(date.getDate())}`;
};

const monthStart = (date) => `${date.slice(0, 7)}-01`;
const isIncome = (code) => String(code || '').startsWith('0');
let ledgerRequest = 0;
const amountValue = (value) => {
    const text = String(value ?? '').replace(/,/g, '').trim();
    if (!/^\d+$/.test(text)) throw Error('금액은 0 이상의 정수로 입력해야 합니다.');
    const amount = BigInt(text);
    if (amount > 9223372036854775807n) throw Error('금액이 저장 가능한 범위를 벗어났습니다.');
    return text;
};

function amountFromRow(row) {
    const income = String(row.income ?? 0);
    const expense = String(row.expense ?? 0);
    const matching = isIncome(row.category_code) ? income : expense;
    const other = isIncome(row.category_code) ? expense : income;
    return {
        amount: BigInt(matching) === 0n && BigInt(other) !== 0n ? other : matching,
        originalAmounts: BigInt(other) !== 0n ? { income, expense } : null,
    };
}

function updateAmountLabel(form, amountInput, warning) {
    amountInput.setLabel(isIncome(form.elements.namedItem('category_code').value) ? '수입금액' : '지출금액');
    form.querySelector('#amount-warning').hidden = !warning;
}

export async function ledger(version, previousGrid = null, focusRequest = null, newEntryDate = null) {
    const request = ++ledgerRequest;
    if (globalThis.linkedFocus?.screen === 'ledger') {
        state.from = globalThis.linkedFocus.date;
        state.edit = null;
    }
    try {
        const [templates, categoryTemplates, modalTemplates, amountTemplates, itemTemplates, datePickerTemplates, data, categories, items] = await Promise.all([
            loadTemplates('ledger'),
            loadTemplates('components/category-picker'),
            loadTemplates('components/modal'),
            loadTemplates('components/amount-input'),
            loadTemplates('components/item-autocomplete'),
            loadTemplates('components/date-picker'),
            api('/api/ledger?from=' + encodeURIComponent(state.from)),
            api('/api/categories'),
            api('/api/items'),
        ]);
        if (request !== ledgerRequest || (previousGrid && !previousGrid.isConnected)) return;
        const page = cloneTemplate(templates);
        const form = page.querySelector('#ledger-form');
        const grid = page.querySelector('.grid');
        const edit = state.edit;
        let amounts = edit ? amountFromRow(edit) : { amount: '', originalAmounts: null };
        let sourceCategory = edit ? edit.category_code || '' : null;
        const amountChanged = Boolean(state.amountChanged);

        attachDatePicker(page, datePickerTemplates, {
            value: state.from,
            onChange: (value) => {
                state.from = value;
                runAction(() => ledger(version));
            },
        });
        const itemInput = attachItemAutocomplete(page, itemTemplates, {
            value: edit?.title || '',
            required: true,
            onChange: (value) => { form.elements.namedItem('title').value = value; },
        });
        itemInput.setTemplates(items.items);
        form.querySelector('#id-field').hidden = !edit;
        form.elements.namedItem('id').value = edit?.id || '';
        form.elements.namedItem('date').value = edit?.date || newEntryDate || today();
        form.elements.namedItem('memo').value = edit?.memo || '';
        form.querySelector('.go').textContent = edit ? '수정하기 (F12)' : '저장하기 (F12)';
        form.querySelector('#cancel').hidden = !edit;

        const amountInput = attachAmountInput(page, amountTemplates, {
            label: isIncome(edit?.category_code) ? '수입금액' : '지출금액',
            value: amounts.amount,
            required: true,
            onChange: () => {
                state.amountChanged = true;
                updateAmountLabel(form, amountInput, Boolean(amounts.originalAmounts && !state.amountChanged));
            },
        });
        const categoryPicker = attachCategoryPicker(page, categoryTemplates, modalTemplates, categories, edit?.category_code || '', (code) => {
            if (sourceCategory !== null) state.amountChanged = state.amountChanged || sourceCategory !== code;
            updateAmountLabel(form, amountInput, Boolean(amounts.originalAmounts && !state.amountChanged));
        }, { openOnTab: true });
        attachEnterNavigation(form, categoryPicker);
        updateAmountLabel(form, amountInput, Boolean(amounts.originalAmounts && !amountChanged));

        const body = page.querySelector('tbody');
        page.querySelector('#ledger-empty').hidden = data.rows.length !== 0;
        const rowsById = new Map(data.rows.map((row) => [String(row.id), row]));
        for (const row of data.rows) {
            const element = cloneTemplate(templates, 'row').firstElementChild;
            element.dataset.id = row.id;
            element.classList.toggle('selected', edit?.id === row.id);
            element.querySelector('.id').textContent = row.id;
            element.querySelector('.date').textContent = shortDate(row.date);
            element.querySelector('.date').title = row.date;
            element.querySelector('.title').textContent = row.title || '';
            element.querySelector('.category').textContent = row.category || '';
            element.querySelector('.transaction-date').textContent = shortDate(row.transaction_date);
            element.querySelector('.transaction-date').title = row.transaction_date || '';
            element.querySelector('.memo').textContent = row.memo || '';
            element.querySelector('.income').textContent = money(row.income);
            element.querySelector('.expense').textContent = money(row.expense);
            element.querySelector('.balance').textContent = money(row.balance);
            element.querySelector('.del').onclick = (event) => {
                event.stopPropagation();
                if (confirm(row.links?.card
                    ? '결제로 생성한 통장·가계부 내역이 함께 삭제되며, 다른 결제 내역이 없으면 카드 거래는 미결제가 됩니다. 삭제할까요?'
                    : row.links ? '연결된 통장·가계부 내역이 함께 삭제됩니다. 삭제할까요?' : '삭제할까요?')) runAction(async () => {
                    await api('/api/ledger/' + row.id, { method: 'DELETE' });
                    if (state.edit?.id === row.id) resetEdit();
                    await ledger(version);
                });
            };
            body.append(element);
        }
        attachRowSelection(body, {
            onSingleSelect: (element) => {
                state.edit = rowsById.get(element.dataset.id);
                state.amountChanged = false;
                runAction(() => ledger(version, grid));
            },
            onDuplicate: (row) => {
                state.edit = null;
                state.amountChanged = false;
                sourceCategory = row.category_code || '';
                amounts = amountFromRow(row);
                form.elements.namedItem('id').value = '';
                form.elements.namedItem('date').value = today();
                form.elements.namedItem('memo').value = row.memo || '';
                form.querySelector('#id-field').hidden = true;
                form.querySelector('#cancel').hidden = false;
                form.querySelector('.go').textContent = '저장하기 (F12)';
                itemInput.setValue(row.title || '');
                amountInput.setValue(amounts.amount);
                categoryPicker.setValue(sourceCategory);
                itemInput.input.focus();
            },
            categories,
            categoryTemplates,
            modalTemplates,
            itemTemplates,
            items: items.items,
            kind: 'ledger',
            rowsById,
            onUpdated: async () => {
                state.edit = null;
                state.amountChanged = false;
                await ledger(version, grid);
            },
        });

        page.querySelector('#summary-period').textContent = `현황(기간: ${data.period.start.slice(5).replace('-', '/')} ~ ${data.period.last.slice(5).replace('-', '/')})`;
        page.querySelector('#summary-income').textContent = `수입: ${money(data.income)}`;
        page.querySelector('#summary-expense').textContent = `지출: ${money(data.expense)}`;
        page.querySelector('#summary-balance').textContent = `현재잔액: ${money(data.balance)}`;
        page.querySelector('#summary-reconciliation').textContent =
            `현재잔액 - 예금잔액: ${money(data.balance_difference)}`;

        form.onsubmit = (event) => {
            event.preventDefault();
            const focus = event.submitter?.dataset.shortcutSave ? { form, active: document.activeElement } : null;
            runAction(() => saveLedger(form, version, amounts.originalAmounts, focus));
        };
        form.querySelector('#cancel').onclick = () => {
            resetEdit();
            runAction(() => ledger(version));
        };
        const scroll = previousGrid && {
            top: previousGrid.scrollTop,
            left: previousGrid.scrollLeft,
            windowX: window.scrollX,
            windowY: window.scrollY,
        };
        const restoreFocus = focusRequest && (!focusRequest.form || focusRequest.form.isConnected) &&
            document.activeElement === focusRequest.active;
        if (shell('가계부', page, version, true)) {
            if (scroll) {
                grid.scrollTop = scroll.top;
                grid.scrollLeft = scroll.left;
                window.scrollTo(scroll.windowX, scroll.windowY);
            }
            if (restoreFocus) itemInput.input.focus();
        }
    } catch (error) {
        showError(error, version, '가계부');
    }
}

function resetEdit() {
    state.edit = null;
    state.amountChanged = false;
}

async function saveLedger(form, version, originalAmounts, focusRequest) {
    const edit = state.edit;
    const data = new FormData(form);
    const code = requireCategory(form);
    const amount = amountValue(data.get('amount'));
    const amounts = originalAmounts && !state.amountChanged
        ? originalAmounts
        : isIncome(code) ? { income: amount, expense: '0' } : { income: '0', expense: amount };
    await api(edit ? '/api/ledger/' + edit.id : '/api/ledger', {
        method: edit ? 'PUT' : 'POST',
        body: JSON.stringify({
            date: data.get('date'),
            title: data.get('title'),
            ...amounts,
            category_code: code,
            memo: data.get('memo'),
        }),
    });
    const newEntryDate = edit ? null : data.get('date');
    resetEdit();
    await ledger(version, null, focusRequest, newEntryDate);
}
