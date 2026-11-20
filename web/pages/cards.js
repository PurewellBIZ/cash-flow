import { api, cloneTemplate, loadTemplates, money, runAction, shell, shortDate, showError, state } from '../lib.js';
import { attachAmountInput } from '../components/amount-input.js';
import { attachCategoryPicker } from '../components/category-picker.js';
import { attachItemAutocomplete } from '../components/item-autocomplete.js';
import { attachPaymentMethodManager } from '../components/payment-method-manager.js';
import { attachDatePicker } from '../components/date-picker.js';
import { daysUntilPayment, nextCardPayDate } from '../lib/card-charges.js';

const today = () => {
    const date = new Date();
    const part = (value) => String(value).padStart(2, '0');
    return `${date.getFullYear()}-${part(date.getMonth() + 1)}-${part(date.getDate())}`;
};

const amountValue = (value) => String(value ?? '').replace(/,/g, '');

export async function cards(version, requestedId = '') {
    try {
        const [templates, managerTemplates, modalTemplates, amountTemplates, itemTemplates, categoryTemplates, datePickerTemplates, cardsData, categories, items, accounts] = await Promise.all([
            loadTemplates('cards'),
            loadTemplates('components/payment-method-manager'),
            loadTemplates('components/modal'),
            loadTemplates('components/amount-input'),
            loadTemplates('components/item-autocomplete'),
            loadTemplates('components/category-picker'),
            loadTemplates('components/date-picker'),
            api('/api/cards'),
            api('/api/categories'),
            api('/api/items'),
            api('/api/accounts'),
        ]);
        const page = cloneTemplate(templates);
        const cardId = String(requestedId || cardsData[0]?.id || '');
        const result = cardId ? await api(`/api/cards/${cardId}/charges?from=${encodeURIComponent(state.from)}`) : { rows: [], payment: null, undatedCount: 0 };
        const selectedCard = cardsData.find((card) => String(card.id) === cardId);
        const select = page.querySelector('#card-select');
        const form = page.querySelector('#card-charge-form');
        const body = page.querySelector('tbody');
        for (const card of cardsData) select.append(new Option(`${card.company} - ${card.name}`, card.id));
        select.value = cardId;
        select.onchange = () => runAction(() => cards(version, select.value));
        attachDatePicker(page, datePickerTemplates, {
            value: state.from,
            onChange: (value) => {
                state.from = value;
                runAction(() => cards(version, cardId));
            },
        });

        const options = cardsData.map((card) => ({ id: String(card.id), label: `${card.company} - ${card.name}` }));
        Object.assign(options, { accounts });
        attachPaymentMethodManager(page, managerTemplates, {
            type: 'cards',
            selectedId: cardId,
            options,
            amountTemplates,
            modalTemplates,
            onChanged: async (nextId) => {
                await cards(version, nextId);
                return nextId;
            },
        });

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
        const categoryPicker = attachCategoryPicker(page, categoryTemplates, modalTemplates, categories, '', () => {
            updateCategoryControls();
        }, { isSelectable: (category) => !String(category.code).startsWith('0') });
        const updateCategoryControls = () => {
            const enabled = form.elements.namedItem('save_to_ledger').checked && !edit;
            form.querySelector('#category-picker-trigger').disabled = !enabled;
            form.querySelector('#clear-category').hidden = !enabled || !form.elements.namedItem('category_code').value;
        };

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
            form.querySelector('.go').textContent = '저장하기';
            form.elements.namedItem('installments').disabled = false;
            form.elements.namedItem('save_to_ledger').disabled = false;
            form.querySelector('#pay-date-label').textContent = '첫 결제일';
            form.querySelector('#clear-category').hidden = true;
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
            form.elements.namedItem('paid').checked = Boolean(row.paid);
            form.elements.namedItem('installments').value = row.installments || 0;
            form.elements.namedItem('installments').disabled = true;
            form.elements.namedItem('save_to_ledger').checked = false;
            form.elements.namedItem('save_to_ledger').disabled = true;
            form.elements.namedItem('memo').value = row.memo || '';
            form.elements.namedItem('category_code').value = row.category_code || '';
            form.querySelector('#card-entry-id-field').hidden = false;
            form.querySelector('#card-charge-cancel').hidden = false;
            form.querySelector('.go').textContent = '수정하기';
            form.querySelector('#pay-date-label').textContent = '결제일';
            itemInput.setValue(row.title || '');
            amountInput.setValue(amount);
            feeInput.setValue(fee);
            categoryPicker.setValue(row.category_code || '');
        };
        for (const row of result.rows) {
            const element = cloneTemplate(templates, 'row').firstElementChild;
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
            element.querySelector('.installments').textContent = row.installments
                ? `${row.installment_number || 1}/${row.installments}회` : '일시불';
            element.querySelector('.category').textContent = row.category || '';
            element.querySelector('.memo').textContent = row.memo || '';
            element.onclick = (event) => { if (!event.target.closest('.del')) selectRow(row); };
            element.querySelector('.del').onclick = (event) => {
                event.stopPropagation();
                if (confirm('이 회차만 삭제할까요?')) runAction(async () => {
                    await api(`/api/cards/${cardId}/charges?entry=${row.id}`, { method: 'DELETE' });
                    await cards(version, cardId);
                });
            };
            body.append(element);
        }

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
        form.elements.namedItem('save_to_ledger').onchange = updateCategoryControls;
        page.querySelector('#clear-category').onclick = () => {
            form.elements.namedItem('category_code').value = '';
            categoryPicker.setValue('');
            form.querySelector('#clear-category').hidden = true;
        };
        form.onsubmit = (event) => {
            event.preventDefault();
            runAction(async () => {
                const values = new FormData(form);
                const payload = {
                    used_date: values.get('used_date'),
                    pay_date: values.get('pay_date'),
                    title: values.get('title'),
                    amount: amountValue(amount),
                    fee: amountValue(fee),
                    installments: values.get('installments') ?? '0',
                    paid: values.get('paid') === 'on',
                    category_code: edit || values.get('save_to_ledger') === 'on' ? values.get('category_code') : null,
                    memo: values.get('memo'),
                    save_to_ledger: values.get('save_to_ledger') === 'on',
                };
                const url = edit ? `/api/cards/${cardId}/charges?entry=${edit.id}` : `/api/cards/${cardId}/charges`;
                const data = await api(url, { method: edit ? 'PUT' : 'POST', body: JSON.stringify(payload) });
                if (data.count > 1) alert(`${data.count}개 회차를 생성했습니다.`);
                await cards(version, cardId);
            });
        };
        form.querySelector('#card-charge-cancel').onclick = reset;
        reset();
        shell('카드', page, version);
    } catch (error) {
        showError(error, version, '카드');
    }
}
