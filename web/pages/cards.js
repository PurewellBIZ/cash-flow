import { api, attachEnterNavigation, attachSelectWheel, cloneTemplate, loadTemplates, money, monthShortcutTitle, runAction, setNavigationGuard, shell, shortDate, showAlert, showError } from '../lib.js';
import { attachAmountInput } from '../components/amount-input.js';
import { attachCategoryPicker, requireCategory } from '../components/category-picker.js';
import { attachRowSelection } from '../components/row-selection.js';
import { attachItemAutocomplete } from '../components/item-autocomplete.js';
import { createModal } from '../components/modal.js';
import { daysUntilPayment, nextCardPayDate, shiftMonth } from '../lib/card-charges.js';

const today = () => {
    const date = new Date();
    const part = (value) => String(value).padStart(2, '0');
    return `${date.getFullYear()}-${part(date.getMonth() + 1)}-${part(date.getDate())}`;
};

const amountValue = (value) => String(value ?? '').replace(/,/g, '');
const selectedPaymentPreview = (cardId, ids) => api(`/api/cards/${encodeURIComponent(cardId)}/payment/preview`, {
    method: 'POST',
    body: JSON.stringify({ ids }),
});

function attachCardSchedule(page, templates, modalTemplates) {
    const trigger = page.querySelector('#card-schedule-open');
    trigger.onclick = () => openCardSchedule(page, templates, modalTemplates, trigger);
}

function openCardSchedule(page, templates, modalTemplates, trigger) {
    const component = cloneTemplate(templates, 'schedule');
    const heading = component.querySelector('#card-schedule-title');
    const content = component.querySelector('.card-schedule-content');
    const months = content.querySelector('#card-schedule-months');
    const installments = content.querySelector('#card-schedule-installments');
    const error = content.querySelector('#card-schedule-error');
    const head = content.querySelector('thead');
    const body = content.querySelector('tbody');
    const foot = content.querySelector('tfoot');
    let request = 0;
    const modal = createModal(modalTemplates, {
        trigger, heading, content, onClose: () => { request++; },
    });
    modal.dialog.classList.add('card-schedule-dialog');
    trigger.closest('.transaction-wrap').append(modal.element);
    const load = async () => {
        const current = ++request;
        error.hidden = true;
        head.replaceChildren();
        body.replaceChildren();
        foot.replaceChildren();
        try {
            const params = new URLSearchParams({ months: months.value, installments_only: String(installments.checked) });
            const result = await api(`/api/cards/schedule?${params}`);
            if (request !== current || !modal.element.isConnected) return;
            const header = document.createElement('tr');
            for (const label of ['카드', '이전 미결제', ...result.months, '이후 예정', '결제일 미지정', '결제일 오류', '총 미결제']) {
                const cell = document.createElement('th');
                cell.textContent = label;
                cell.scope = 'col';
                header.append(cell);
            }
            head.append(header);
            const addRow = (target, name, amounts) => {
                const row = document.createElement('tr');
                const label = document.createElement('th');
                label.scope = 'row';
                label.textContent = name;
                row.append(label);
                for (const value of [amounts.before, ...amounts.months, amounts.after, amounts.undated, amounts.invalid_date, amounts.total]) {
                    const cell = document.createElement('td');
                    cell.className = 'n';
                    cell.textContent = money(value);
                    row.append(cell);
                }
                target.append(row);
            };
            for (const card of result.cards) addRow(body, card.name || `카드 ${card.id}`, card.amounts);
            addRow(foot, '전체 합계', result.total);
        } catch (reason) {
            if (request !== current || !modal.element.isConnected) return;
            error.textContent = reason.message;
            error.hidden = false;
        }
    };
    trigger.onclick = () => { modal.open(); load(); };
    months.onchange = load;
    installments.onchange = load;
    modal.open();
    load();
}

let paidFilter = '0';
let payMonth = today().slice(0, 7);
let currentPage = 1;
let cardsRequest = 0;

export async function cards(version, requestedId = '', resetMonth = true, focusRequest = null) {
    const request = ++cardsRequest;
    try {
        const [templates, modalTemplates, amountTemplates, itemTemplates, categoryTemplates, cardsData, categories, items] = await Promise.all([
            loadTemplates('cards'),
            loadTemplates('components/modal'),
            loadTemplates('components/amount-input'),
            loadTemplates('components/item-autocomplete'),
            loadTemplates('components/category-picker'),
            api('/api/cards'),
            api('/api/categories'),
            api('/api/items'),
        ]);
        if (request !== cardsRequest) return;
        const page = cloneTemplate(templates);
        attachCardSchedule(page, templates, modalTemplates);
        const cardId = String(requestedId || cardsData[0]?.id || '');
        const selectedCard = cardsData.find((card) => String(card.id) === cardId);
        const nextPayment = selectedCard ? nextCardPayDate(today(), selectedCard.pay_day) : '';
        if (resetMonth) {
            payMonth = (nextPayment || today()).slice(0, 7);
            currentPage = 1;
        }
        const query = new URLSearchParams({ pay_through: payMonth });
        if (paidFilter) query.set('paid', paidFilter);
        if (paidFilter !== '0') query.set('page', String(currentPage));
        const result = cardId ? await api(`/api/cards/${cardId}/charges?${query}`) : { rows: [], payment: null, undatedCount: 0 };
        if (request !== cardsRequest) return;
        if (paidFilter !== '0' && currentPage > 1 && result.rows.length === 0) {
            currentPage -= 1;
            return await cards(version, cardId, false, focusRequest);
        }
        const select = page.querySelector('#card-select');
        const form = page.querySelector('#card-charge-form');
        const body = page.querySelector('tbody');
        for (const card of cardsData) select.append(new Option(`${card.company} - ${card.name}`, card.id));
        select.value = cardId;
        select.onchange = () => runAction(() => cards(version, select.value));
        attachSelectWheel(select);
        const paidSelect = page.querySelector('#paid-filter');
        paidSelect.value = paidFilter;
        paidSelect.onchange = () => {
            paidFilter = paidSelect.value;
            currentPage = 1;
            runAction(() => cards(version, cardId, false));
        };
        const monthInput = page.querySelector('#pay-month');
        monthInput.value = payMonth;
        monthInput.onchange = () => {
            if (!monthInput.value || !monthInput.checkValidity()) {
                monthInput.value = payMonth;
                return;
            }
            payMonth = monthInput.value;
            currentPage = 1;
            runAction(() => cards(version, cardId, false));
        };
        const changeMonth = (offset) => {
            const nextMonth = shiftMonth(payMonth, offset);
            if (nextMonth === payMonth) return;
            payMonth = nextMonth;
            currentPage = 1;
            runAction(() => cards(version, cardId, false));
        };
        for (const [selector, offset] of [
            ['#pay-year-previous', -12], ['#pay-month-previous', -1],
            ['#pay-month-next', 1], ['#pay-year-next', 12],
        ]) {
            const button = page.querySelector(selector);
            button.title = monthShortcutTitle(offset);
            button.disabled = shiftMonth(payMonth, offset) === payMonth;
            button.onclick = () => changeMonth(offset);
        }
        page.querySelector('#pay-month-note').hidden = !selectedCard || Boolean(nextPayment);
        const payAll = page.querySelector('#pay-all');
        payAll.disabled = !selectedCard;
        payAll.onclick = () => runAction(async () => {
            const month = payMonth;
            payAll.disabled = true;
            try {
                const preview = await api(`/api/cards/${encodeURIComponent(cardId)}/payment?month=${encodeURIComponent(month)}`);
                if (payAll.isConnected && request === cardsRequest && month === payMonth) {
                    await window.go('card-payment', cardId, month, preview);
                }
            } finally {
                if (payAll.isConnected) payAll.disabled = false;
            }
        });
        const pagination = page.querySelector('#card-pagination');
        pagination.hidden = paidFilter === '0' || (currentPage === 1 && !result.hasMore);
        page.querySelector('#card-page-number').textContent = `${currentPage}페이지`;
        const previous = page.querySelector('#card-previous-page');
        const next = page.querySelector('#card-next-page');
        previous.disabled = currentPage === 1;
        next.disabled = !result.hasMore;
        previous.onclick = () => {
            previous.disabled = true;
            next.disabled = true;
            currentPage -= 1;
            runAction(() => cards(version, cardId, false));
        };
        next.onclick = () => {
            previous.disabled = true;
            next.disabled = true;
            currentPage += 1;
            runAction(() => cards(version, cardId, false));
        };

        page.querySelector('.payment-method-trigger').onclick = () => window.go('cards-manage', cardId);

        const itemInput = attachItemAutocomplete(page, itemTemplates, {
            required: true,
            onChange: (value) => { form.elements.namedItem('title').value = value; },
        });
        itemInput.setTemplates(items.items);
        let amount = '';
        let fee = '0';
        let edit = null;
        let payDateManual = false;
        const amountInput = attachAmountInput(page, amountTemplates, {
            container: page.querySelector('#amount-input'),
            label: '총 사용금액',
            required: true,
            onChange: (value) => { amount = value; },
        });
        const feeInput = attachAmountInput(page, amountTemplates, {
            container: page.querySelector('#fee-input'),
            label: '총 수수료',
            required: true,
            onChange: (value) => { fee = value; },
        });
        const categoryPicker = attachCategoryPicker(page, categoryTemplates, modalTemplates, categories, '', () => {},
            { openOnTab: true, isSelectable: (category) => !String(category.code).startsWith('0') });
        attachEnterNavigation(form, categoryPicker);

        const setPayDate = () => {
            if (!payDateManual && selectedCard) {
                const next = nextCardPayDate(form.elements.namedItem('used_date').value, selectedCard.pay_day);
                form.elements.namedItem('pay_date').value = next;
                form.querySelector('#pay-date-help').textContent = next ? '자동 입력된 날짜는 거래일 이후 가장 가까운 결제일입니다.' : '카드 결제일을 확인하고 첫 결제일을 직접 입력해 주세요.';
            }

        };
        const reset = () => {
            edit = null;
            amount = '';
            fee = '0';
            payDateManual = false;
            form.reset();
            form.elements.namedItem('used_date').value = today();
            form.querySelector('#card-entry-id-field').hidden = true;
            form.querySelector('#card-charge-cancel').hidden = true;
            form.querySelector('#card-duplicate-note').hidden = true;
            form.querySelector('.go').textContent = '저장하기 (F12)';
            form.elements.namedItem('installments').disabled = false;
            form.querySelector('#pay-date-label').textContent = '첫 결제일';
            itemInput.setValue('');
            categoryPicker.setValue('');
            amountInput.setValue('');
            feeInput.setValue('0');
            setPayDate();
        };
        const selectRow = (row) => {
            edit = row;
            amount = String(row.amount ?? 0);
            fee = String(row.fee ?? 0);
            payDateManual = true;
            form.elements.namedItem('id').value = row.id;
            form.elements.namedItem('used_date').value = row.used_date || '';
            form.elements.namedItem('pay_date').value = row.pay_date || '';
            form.elements.namedItem('installments').value = row.installments || 0;
            form.elements.namedItem('installments').disabled = true;
            form.elements.namedItem('memo').value = row.memo || '';
            form.elements.namedItem('category_code').value = row.category_code || '';
            form.querySelector('#card-entry-id-field').hidden = false;
            form.querySelector('#card-charge-cancel').hidden = false;
            form.querySelector('#card-duplicate-note').hidden = true;
            form.querySelector('.go').textContent = '수정하기 (F12)';
            form.querySelector('#pay-date-label').textContent = '결제일';
            itemInput.setValue(row.title || '');
            amountInput.setValue(amount);
            feeInput.setValue(fee);
            categoryPicker.setValue(row.category_code || '');
        };
        for (const row of result.rows) {
            const element = cloneTemplate(templates, 'row').firstElementChild;
            element.dataset.id = row.id;
            element.classList.toggle('selected', edit?.id === row.id);
            element.querySelector('.id').textContent = row.id;
            element.querySelector('.used-date').textContent = shortDate(row.used_date);
            element.querySelector('.used-date').title = row.used_date || '';
            element.querySelector('.title').textContent = row.title || '';
            element.querySelector('.amount').textContent = money(row.amount);
            element.querySelector('.fee').textContent = money(row.fee);
            element.querySelector('.pay-date').textContent = shortDate(row.pay_date);
            element.querySelector('.pay-date').title = row.pay_date || '';
            element.querySelector('.paid').textContent = row.paid ? '결제' : '미결제';
            element.querySelector('.installments').textContent = row.installments;
            element.querySelector('.installment-number').textContent = row.installment_number ?? '-';
            element.querySelector('.remaining-amount').textContent = row.remaining_amount == null ? '-' : money(row.remaining_amount);
            element.querySelector('.category').textContent = row.category || '';
            element.querySelector('.memo').textContent = row.memo || '';
            element.querySelector('.del').onclick = (event) => {
                event.stopPropagation();
                if (confirm('이 회차만 삭제할까요?')) runAction(async () => {
                    await api(`/api/cards/${cardId}/charges?entry=${row.id}`, { method: 'DELETE' });
                    await cards(version, cardId, false);
                });
            };
            body.append(element);
        }
        const rowsById = new Map(result.rows.map((row) => [String(row.id), row]));
        attachRowSelection(body, {
            onSingleSelect: (element) => selectRow(rowsById.get(element.dataset.id)),
            onDuplicate: (row) => {
                reset();
                amount = String(row.amount ?? 0);
                fee = String(row.fee ?? 0);
                form.elements.namedItem('installments').value = '0';
                form.elements.namedItem('memo').value = row.memo || '';
                form.querySelector('#card-charge-cancel').hidden = false;
                form.querySelector('#card-duplicate-note').hidden = !(row.installments > 0);
                itemInput.setValue(row.title || '');
                amountInput.setValue(amount);
                feeInput.setValue(fee);
                categoryPicker.setValue(row.category_code || '');
                itemInput.input.focus();
            },
            categories,
            categoryTemplates,
            modalTemplates,
            itemTemplates,
            items: items.items,
            kind: 'card_charge',
            rowsById,
            ownerId: cardId,
            onUpdated: () => cards(version, cardId, false),
            isSelectable: (category) => !String(category.code).startsWith('0'),
            contextAction: {
                label: '선택한 것 결제하기',
                enabled: (ids) => ids.length > 0 && ids.every((id) => rowsById.get(id)?.paid === false),
                run: async (ids) => {
                    const month = payMonth;
                    const preview = await selectedPaymentPreview(cardId, ids);
                    if (body.isConnected && request === cardsRequest && month === payMonth) {
                        await window.go('card-payment', cardId, month, preview, ids);
                    }
                },
            },
        });

        const payment = result.payment;
        const paymentSummary = page.querySelector('.card-summary');
        if (payment) {
            const days = daysUntilPayment(payment.pay_date, today());
            const countdown = days === null ? '' : ` (${days === 0 ? 'D-day' : days > 0 ? `D-${days}` : `D+${-days}`})`;
            page.querySelector('#card-payment-date').textContent = `결제 예정일: ${payment.pay_date}${countdown}`;
            page.querySelector('#card-payment-amount').textContent = `결제 예정 금액: ${money(payment.amount)}원`;
            paymentSummary.classList.toggle('card-payment-urgent', days !== null && days <= 3);
        } else {
            page.querySelector('#card-payment-date').textContent = '결제일이 지정된 미결제 내역이 없습니다.';
        }
        if (result.undatedCount > 0) {
            page.querySelector('#card-payment-note').textContent = `결제일 미입력 미결제 ${result.undatedCount}건 제외`;
        }
        page.querySelector('#card-empty').hidden = result.rows.length !== 0;
        form.elements.namedItem('used_date').onchange = () => { payDateManual = false; setPayDate(); };
        form.elements.namedItem('pay_date').onchange = () => { payDateManual = true; };
        form.onsubmit = (event) => {
            event.preventDefault();
            const submit = form.querySelector('.go');
            if (submit.disabled) return;
            const focus = event.submitter?.dataset.shortcutSave ? { form, active: document.activeElement } : null;
            runAction(async () => {
                submit.disabled = true;
                let saved = false;
                try {
                    const values = new FormData(form);
                    const payload = {
                        used_date: values.get('used_date'),
                        pay_date: values.get('pay_date'),
                        title: values.get('title'),
                        amount: amountValue(amount),
                        fee: amountValue(fee),
                        installments: values.get('installments') ?? '0',
                        paid: edit?.paid ?? false,
                        category_code: requireCategory(form),
                        memo: values.get('memo'),
                    };
                    const url = edit ? `/api/cards/${cardId}/charges?entry=${edit.id}` : `/api/cards/${cardId}/charges`;
                    const data = await api(url, { method: edit ? 'PUT' : 'POST', body: JSON.stringify(payload) });
                    saved = true;
                    if (data.count > 1) await showAlert(`${data.count}개 회차를 생성했습니다.`);
                    await cards(version, cardId, false, focus);
                } finally {
                    submit.disabled = saved;
                }
            });
        };
        form.querySelector('#card-charge-cancel').onclick = reset;
        reset();
        const restoreFocus = focusRequest && (!focusRequest.form || focusRequest.form.isConnected) &&
            document.activeElement === focusRequest.active;
        if (request === cardsRequest && shell('카드', page, version, true) && restoreFocus) itemInput.input.focus();
    } catch (error) {
        if (request === cardsRequest) showError(error, version, '카드');
    }
}

export async function cardPayment(version, cardId, month, paymentPreview = null, paymentIds = null) {
    const [templates, preview] = await Promise.all([
        loadTemplates('cards'),
        paymentPreview ?? (paymentIds
            ? selectedPaymentPreview(cardId, paymentIds)
            : api(`/api/cards/${encodeURIComponent(cardId)}/payment?month=${encodeURIComponent(month)}`)),
    ]);
    const page = cloneTemplate(templates, 'payment');
    const form = page.querySelector('#payment-form');
    const error = page.querySelector('#payment-error');
    const submit = form.querySelector('.go');
    const body = page.querySelector('tbody');
    let busy = false;
    page.querySelector('#payment-heading').textContent = `${preview.company || ''} ${preview.name || ''} · ${paymentIds ? '선택 내역' : month} 결제 예정`.trim();
    page.querySelector('#payment-account').textContent = preview.account_exists
        ? `연결 통장: ${[preview.account_bank, preview.account_number, preview.account_owner].filter(Boolean).join(' / ')}`
        : '연결 통장이 없습니다. 통장에 추가하려면 카드 관리에서 연결해 주세요.';
    let amountTotal = 0n;
    let feeTotal = 0n;
    for (const row of preview.rows) {
        const element = cloneTemplate(templates, 'payment-row').firstElementChild;
        for (const [selector, value] of [['.used-date', row.used_date], ['.pay-date', row.pay_date]]) {
            const date = element.querySelector(selector);
            date.textContent = shortDate(value);
            date.title = value || '';
        }
        for (const [selector, value] of [
            ['.title', row.title], ['.memo', row.memo],
        ]) element.querySelector(selector).textContent = value || '';
        element.querySelector('.amount').textContent = money(row.amount);
        element.querySelector('.fee').textContent = money(row.fee);
        element.querySelector('.category').textContent = row.category || '';
        body.append(element);
        amountTotal += BigInt(row.amount);
        feeTotal += BigInt(row.fee);
    }
    const total = amountTotal + feeTotal;
    page.querySelector('#payment-count').textContent = `항목 ${preview.rows.length}건`;
    page.querySelector('#payment-amount-sum').textContent = `사용금액 ${money(amountTotal.toString())}원`;
    page.querySelector('#payment-fee-sum').textContent = `수수료 ${money(feeTotal.toString())}원`;
    page.querySelector('#payment-sum').textContent = `총 결제금액 ${money(total.toString())}원`;
    page.querySelector('#payment-total').textContent = `${preview.rows.length}건 · 결제 합계 ${money(total.toString())}원`;
    page.querySelector('#payment-empty').hidden = preview.rows.length !== 0;
    submit.disabled = preview.rows.length === 0;
    page.querySelector('#payment-return').onclick = () => window.go('cards', cardId, month);
    page.querySelector('#payment-refresh').onclick = () => window.go('card-payment', cardId, month, null, paymentIds);
    form.onsubmit = async (event) => {
        event.preventDefault();
        if (busy) return;
        busy = true;
        submit.disabled = true;
        error.hidden = true;
        let completed = false;
        try {
            const result = await api(`/api/cards/${encodeURIComponent(cardId)}/payment`, {
                method: 'POST',
                body: JSON.stringify({
                    month, preview, selected_ids: paymentIds,
                    add_to_ledger: form.elements.namedItem('add_to_ledger').checked,
                    add_to_account: form.elements.namedItem('add_to_account').checked,
                }),
            });
            completed = true;
            await showAlert(`${result.count}건을 결제했습니다.`);
            busy = false;
            await window.go('cards', cardId, month);
        } catch (reason) {
            error.textContent = completed ? `결제는 완료됐지만 화면을 갱신하지 못했습니다: ${reason.message}` : reason.message;
            error.hidden = false;
            busy = false;
            submit.disabled = completed;
        }
    };
    if (shell('결제하기', page, version)) setNavigationGuard(() => !busy);
}
