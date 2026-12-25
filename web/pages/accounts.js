import { api, attachEnterNavigation, attachSelectWheel, cloneTemplate, loadTemplates, money, runAction, shell, shortDate, showError, state } from '../lib.js';
import { attachAmountInput } from '../components/amount-input.js';
import { attachCategoryPicker, requireCategory } from '../components/category-picker.js';
import { attachItemAutocomplete } from '../components/item-autocomplete.js';
import { attachDatePicker } from '../components/date-picker.js';
import { attachRowSelection } from '../components/row-selection.js';
import { createModal } from '../components/modal.js';

const today = () => {
    const date = new Date();
    const part = (value) => String(value).padStart(2, '0');
    return `${date.getFullYear()}-${part(date.getMonth() + 1)}-${part(date.getDate())}`;
};

const isDeposit = (code) => String(code || '').startsWith('0');
let accountsRequest = 0;
let accountEntryDateVersion = null;
let lastAccountEntryDate = null;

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
    if (version !== accountEntryDateVersion) {
        accountEntryDateVersion = version;
        lastAccountEntryDate = today();
    }
    const request = ++accountsRequest;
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
        if (request !== accountsRequest) return;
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
        if (request !== accountsRequest) return;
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

        page.querySelector('.payment-method-trigger').onclick = () => window.go('accounts-manage');
        const transferTrigger = page.querySelector('#account-transfer-trigger');
        transferTrigger.onclick = () => {
            const content = cloneTemplate(templates, 'transfer').firstElementChild;
            const transferForm = content.querySelector('form');
            const from = transferForm.elements.namedItem('from_account');
            const to = transferForm.elements.namedItem('to_account');
            const save = transferForm.querySelector('.go');
            let saving = false;
            const modal = createModal(modalTemplates, {
                trigger: transferTrigger,
                heading: content.querySelector('.transfer-heading'),
                content,
                beforeClose: () => !saving,
                onClose: () => modal.element.remove(),
            });
            for (const control of [from, to]) {
                control.append(new Option('통장 선택', ''));
                for (const account of accountData) {
                    control.append(new Option(`${account.bank} - ${account.name}`, account.id));
                }
            }
            from.value = selectedId;
            transferForm.elements.namedItem('date').value = today();
            const transferItem = attachItemAutocomplete(content, itemTemplates, {
                required: true,
                onChange() {},
            });
            transferItem.setTemplates(items.items);
            transferItem.input.addEventListener('keydown', (event) => {
                if (event.key === 'Enter' && event.defaultPrevented && !event.isComposing && event.keyCode !== 229) {
                    from.focus();
                }
            });
            attachAmountInput(content, amountTemplates, {
                label: '이체금액', required: true, onChange() {},
                container: content.querySelector('.transfer-amount'),
            });
            attachAmountInput(content, amountTemplates, {
                label: '이체수수료', value: '0', required: true, onChange() {},
                container: content.querySelector('.transfer-fee'),
            });
            content.querySelector('.transfer-amount input').setAttribute('aria-label', '이체금액');
            content.querySelector('.transfer-fee input').setAttribute('aria-label', '이체수수료');
            content.querySelector('.transfer-fee input').name = 'fee';
            const validateAccounts = () => {
                to.setCustomValidity(from.value && from.value === to.value ? '출금통장과 입금통장은 달라야 합니다.' : '');
            };
            from.onchange = to.onchange = validateAccounts;
            attachEnterNavigation(transferForm, null, { includeSelect: true });
            transferForm.onsubmit = (event) => {
                event.preventDefault();
                if (saving) return;
                validateAccounts();
                if (!transferForm.reportValidity()) return;
                const values = new FormData(transferForm);
                const amount = values.get('amount').replace(/,/g, '');
                const fee = values.get('fee').replace(/,/g, '');
                if (BigInt(amount) === 0n) {
                    const input = content.querySelector('.transfer-amount input');
                    input.setCustomValidity('이체금액은 0보다 커야 합니다.');
                    input.reportValidity();
                    input.setCustomValidity('');
                    return;
                }
                saving = true;
                save.disabled = true;
                runAction(async () => {
                    try {
                        await api('/api/accounts/transfer', {
                            method: 'POST',
                            body: JSON.stringify({
                                date: values.get('date'), title: values.get('title'),
                                from_account: Number(from.value), to_account: Number(to.value), amount, fee,
                            }),
                        });
                        saving = false;
                        modal.close();
                        lastAccountEntryDate = values.get('date');
                        await accounts(version, selectedId);
                    } finally {
                        saving = false;
                        save.disabled = false;
                    }
                });
            };
            modal.dialog.addEventListener('keydown', (event) => {
                if (event.key === 'F12' && !event.ctrlKey && !event.metaKey && !event.altKey && !event.isComposing && event.keyCode !== 229) {
                    event.preventDefault();
                    if (!saving) transferForm.requestSubmit(save);
                }
            });
            transferTrigger.closest('.transaction-wrap').append(modal.element);
            modal.open();
            transferItem.input.focus();
        };

        let edit = null;
        let sourceCategory = null;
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
                form.querySelector('#account-entry-warning').hidden = true;
            },
        });
        const categoryPicker = attachCategoryPicker(page, categoryTemplates, modalTemplates, categories, '', (code) => {
            if (sourceCategory !== null && sourceCategory !== code) amounts.changed = true;
            amountInput.setLabel(code ? (isDeposit(code) ? '입금액' : '출금액') : '금액');
            form.querySelector('#account-entry-warning').hidden = !amounts.originalAmounts || amounts.changed;
        }, { openOnTab: true });
        attachEnterNavigation(form, categoryPicker);

        const reset = () => {
            lastAccountEntryDate = today();
            edit = null;
            sourceCategory = null;
            amounts = { amount: '', originalAmounts: null, changed: false };
            form.reset();
            form.elements.namedItem('date').value = today();
            form.querySelector('#account-entry-id-field').hidden = true;
            form.querySelector('#account-entry-ledger-option').hidden = false;
            form.elements.namedItem('save_to_ledger').checked = true;
            form.querySelector('#account-entry-cancel').hidden = true;
            form.querySelector('.go').textContent = '저장하기 (F12)';
            form.querySelector('#account-entry-warning').hidden = true;
            itemInput.setValue('');
            amountInput.setValue('');
            amountInput.setLabel('금액');
            categoryPicker.setValue('');
        };
        const selectRow = (row, duplicate = false) => {
            edit = duplicate ? null : row;
            sourceCategory = row.category_code || '';
            amounts = { ...amountFromRow(row), changed: false };
            form.elements.namedItem('id').value = duplicate ? '' : row.id;
            form.elements.namedItem('date').value = duplicate ? today() : row.date;
            form.elements.namedItem('memo').value = row.memo || '';
            form.querySelector('#account-entry-id-field').hidden = duplicate;
            form.querySelector('#account-entry-ledger-option').hidden = !duplicate;
            form.elements.namedItem('save_to_ledger').checked = duplicate;
            form.querySelector('#account-entry-cancel').hidden = false;
            form.querySelector('.go').textContent = duplicate ? '저장하기 (F12)' : '수정하기 (F12)';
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
                const code = edit && !sourceCategory
                    ? form.elements.namedItem('category_code').value.trim()
                    : requireCategory(form);
                const amount = values.get('amount').replace(/,/g, '');
                const depositEntry = code
                    ? isDeposit(code)
                    : BigInt(edit?.deposit || 0) > 0n && BigInt(edit?.withdrawal || 0) === 0n;
                const body = {
                    date: values.get('date'),
                    title: values.get('title'),
                    deposit: amounts.originalAmounts && !amounts.changed ? amounts.originalAmounts.deposit : depositEntry ? amount : '0',
                    withdrawal: amounts.originalAmounts && !amounts.changed ? amounts.originalAmounts.withdrawal : depositEntry ? '0' : amount,
                    category_code: code,
                    memo: values.get('memo'),
                    save_to_ledger: !edit && form.elements.namedItem('save_to_ledger').checked,
                };
                await api(edit ? `/api/accounts/${selectedId}/entries/${edit.id}` : `/api/accounts/${selectedId}`, {
                    method: edit ? 'PUT' : 'POST',
                    body: JSON.stringify(body),
                });
                lastAccountEntryDate = edit ? today() : values.get('date');
                await accounts(version, selectedId, focus);
            });
        };
        form.querySelector('#account-entry-cancel').onclick = reset;
        select.onchange = () => runAction(() => accounts(version, select.value));
        attachSelectWheel(select);
        form.querySelector('.go').textContent = '저장하기 (F12)';
        amountInput.setValue('');
        form.elements.namedItem('date').value = lastAccountEntryDate;
        render();
        const rowsById = new Map(data.rows.map((row) => [String(row.id), row]));
        attachRowSelection(rowsBody, {
            onSingleSelect: (element) => selectRow(rowsById.get(element.dataset.id)),
            onDuplicate: (row) => {
                selectRow(row, true);
                itemInput.input.focus();
            },
            categories,
            categoryTemplates,
            modalTemplates,
            itemTemplates,
            items: items.items,
            kind: 'account_entry',
            rowsById,
            ownerId: selectedId,
            onUpdated: () => {
                lastAccountEntryDate = today();
                return accounts(version, selectedId);
            },
        });
        const restoreFocus = focusRequest && (!focusRequest.form || focusRequest.form.isConnected) &&
            document.activeElement === focusRequest.active;
        if (shell('통장', page, version, true) && restoreFocus) itemInput.input.focus();
    } catch (error) {
        if (request === accountsRequest) showError(error, version, '통장');
    }
}
