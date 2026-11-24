import { api, attachEnterNavigation, cloneTemplate, loadTemplates, money, runAction, shell, shortDate, showError, state } from '../lib.js';
import { attachAmountInput } from '../components/amount-input.js';
import { attachCategoryPicker, requireCategory } from '../components/category-picker.js';
import { attachItemAutocomplete } from '../components/item-autocomplete.js';
import { attachDatePicker } from '../components/date-picker.js';
import { attachRowSelection } from '../components/row-selection.js';

const today = () => {
    const date = new Date();
    const part = (value) => String(value).padStart(2, '0');
    return `${date.getFullYear()}-${part(date.getMonth() + 1)}-${part(date.getDate())}`;
};

const isDeposit = (code) => String(code || '').startsWith('0');

const amountFromRow = (row) => {
    const deposit = String(row.deposit ?? 0);
    const withdrawal = String(row.withdrawal ?? 0);
    const matching = isDeposit(row.category_code) ? deposit : withdrawal;
    const other = isDeposit(row.category_code) ? withdrawal : deposit;
    return {
        amount: BigInt(matching) === 0n && BigInt(other) !== 0n ? other : matching,
        originalAmounts: BigInt(other) !== 0n ? { deposit, withdrawal } : null,
    };
};

export async function accounts(version, requestedId = '', focusRequest = null) {
    try {
        const [templates, categoryTemplates, modalTemplates, amountTemplates, itemTemplates, datePickerTemplates, accountData, categories, items, ledgerData] = await Promise.all([
            loadTemplates('accounts'),
            loadTemplates('components/category-picker'),
            loadTemplates('components/modal'),
            loadTemplates('components/amount-input'),
            loadTemplates('components/item-autocomplete'),
            loadTemplates('components/date-picker'),
            api('/api/accounts'),
            api('/api/categories'),
            api('/api/items'),
            api('/api/ledger?from=' + encodeURIComponent(state.from)),
        ]);
        const page = cloneTemplate(templates);
        const select = page.querySelector('#account-select');
        const form = page.querySelector('#account-entry-form');
        const rowsBody = page.querySelector('tbody');
        const selectedId = String(requestedId || accountData.find((account) => BigInt(account.balance || 0) !== 0n)?.id ||
            accountData[0]?.id || '');
        for (const account of accountData) {
            select.append(new Option(`${account.bank} - ${account.name}`, account.id));
        }
        select.value = selectedId;
        const data = selectedId
            ? await api(`/api/accounts/${selectedId}?from=${encodeURIComponent(state.from)}`)
            : { rows: [], balance: 0 };
        page.querySelector('#summary-period').textContent = `현황(기간: ${ledgerData.period.start.slice(5).replace('-', '/')} ~ ${ledgerData.period.last.slice(5).replace('-', '/')})`;
        page.querySelector('#summary-income').textContent = `수입: ${money(ledgerData.income)}`;
        page.querySelector('#summary-expense').textContent = `지출: ${money(ledgerData.expense)}`;
        page.querySelector('#summary-balance').textContent = `현재잔액: ${money(ledgerData.balance)}`;
        page.querySelector('#account-empty').hidden = data.rows.length !== 0;
        attachDatePicker(page, datePickerTemplates, {
            value: state.from,
            onChange: (value) => {
                state.from = value;
                runAction(() => accounts(version, selectedId));
            },
        });

        page.querySelector('.payment-method-trigger').onclick = () => window.go('accounts-manage', selectedId);

        let edit = null;
        let amounts = { amount: '', originalAmounts: null, changed: false };
        const itemInput = attachItemAutocomplete(page, itemTemplates, {
            required: true,
            onChange: (value) => { form.elements.namedItem('title').value = value; },
        });
        itemInput.setTemplates(items.items);
        const amountInput = attachAmountInput(page, amountTemplates, {
            label: '금액',
            required: true,
            onChange: (value) => {
                amounts.amount = value;
                amounts.changed = true;
            },
        });
        const categoryPicker = attachCategoryPicker(page, categoryTemplates, modalTemplates, categories, '', (code) => {
            if (edit && (edit.category_code || '') !== code) amounts.changed = true;
            amountInput.setLabel(code ? (isDeposit(code) ? '입금액' : '출금액') : '금액');
        }, { openOnTab: true });
        attachEnterNavigation(form, categoryPicker);

        const reset = () => {
            edit = null;
            amounts = { amount: '', originalAmounts: null, changed: false };
            form.reset();
            form.elements.namedItem('date').value = today();
            form.querySelector('#account-entry-id-field').hidden = true;
            form.querySelector('#account-entry-cancel').hidden = true;
            form.querySelector('.go').textContent = '저장하기 (F12)';
            form.querySelector('#account-entry-warning').hidden = true;
            itemInput.setValue('');
            amountInput.setValue('');
            amountInput.setLabel('금액');
            categoryPicker.setValue('');
        };
        const selectRow = (row) => {
            edit = row;
            amounts = { ...amountFromRow(row), changed: false };
            form.elements.namedItem('id').value = row.id;
            form.elements.namedItem('date').value = row.date;
            form.elements.namedItem('memo').value = row.memo || '';
            form.querySelector('#account-entry-id-field').hidden = false;
            form.querySelector('#account-entry-cancel').hidden = false;
            form.querySelector('.go').textContent = '수정하기 (F12)';
            itemInput.setValue(row.title || '');
            amountInput.setValue(amounts.amount);
            categoryPicker.setValue(row.category_code || '');
            form.querySelector('#account-entry-warning').hidden = !amounts.originalAmounts;
        };
        const render = () => {
            rowsBody.replaceChildren();
            for (const row of data.rows) {
                const element = cloneTemplate(templates, 'row').firstElementChild;
                element.dataset.id = row.id;
                element.classList.toggle('selected', edit?.id === row.id);
                element.querySelector('.id').textContent = row.id;
                element.querySelector('.date').textContent = shortDate(row.date);
                element.querySelector('.date').title = row.date;
                element.querySelector('.title').textContent = row.title || '';
                element.querySelector('.deposit').textContent = money(row.deposit);
                element.querySelector('.withdrawal').textContent = money(row.withdrawal);
                element.querySelector('.balance').textContent = money(row.balance);
                element.querySelector('.category').textContent = row.category || '';
                element.querySelector('.transaction-date').textContent = shortDate(row.transaction_date);
                element.querySelector('.transaction-date').title = row.transaction_date || '';
                element.querySelector('.memo').textContent = row.memo || '';
                element.querySelector('.del').onclick = (event) => {
                    event.stopPropagation();
                    if (confirm('삭제할까요?')) runAction(async () => {
                        await api(`/api/accounts/${selectedId}/entries/${row.id}`, { method: 'DELETE' });
                        if (edit?.id === row.id) reset();
                        await accounts(version, selectedId);
                    });
                };
                rowsBody.append(element);
            }
        };
        form.onsubmit = (event) => {
            event.preventDefault();
            if (!selectedId) return;
            const focus = event.submitter?.dataset.shortcutSave ? { form, active: document.activeElement } : null;
            runAction(async () => {
                const values = new FormData(form);
                const code = requireCategory(form);
                const amount = values.get('amount').replace(/,/g, '');
                const body = {
                    date: values.get('date'),
                    title: values.get('title'),
                    deposit: amounts.originalAmounts && !amounts.changed ? amounts.originalAmounts.deposit : isDeposit(code) ? amount : '0',
                    withdrawal: amounts.originalAmounts && !amounts.changed ? amounts.originalAmounts.withdrawal : isDeposit(code) ? '0' : amount,
                    category_code: code,
                    memo: values.get('memo'),
                };
                await api(edit ? `/api/accounts/${selectedId}/entries/${edit.id}` : `/api/accounts/${selectedId}`, {
                    method: edit ? 'PUT' : 'POST',
                    body: JSON.stringify(body),
                });
                await accounts(version, selectedId, focus);
            });
        };
        form.querySelector('#account-entry-cancel').onclick = reset;
        select.onchange = () => runAction(() => accounts(version, select.value));
        form.querySelector('.go').textContent = '저장하기 (F12)';
        amountInput.setValue('');
        form.elements.namedItem('date').value = today();
        render();
        const rowsById = new Map(data.rows.map((row) => [String(row.id), row]));
        attachRowSelection(rowsBody, {
            onSingleSelect: (element) => selectRow(rowsById.get(element.dataset.id)),
            categories,
            categoryTemplates,
            modalTemplates,
            itemTemplates,
            items: items.items,
            kind: 'account_entry',
            ownerId: selectedId,
            onUpdated: () => accounts(version, selectedId),
        });
        const restoreFocus = focusRequest && (!focusRequest.form || focusRequest.form.isConnected) &&
            document.activeElement === focusRequest.active;
        if (shell('통장', page, version, true) && restoreFocus) itemInput.input.focus();
    } catch (error) {
        showError(error, version, '통장');
    }
}
