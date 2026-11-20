import { api, cloneTemplate } from '../lib.js';
import { attachAmountInput } from './amount-input.js';
import { createModal } from './modal.js';

const configs = {
    accounts: {
        label: '통장',
        fields: [
            ['bank', '금융기관', 'text', true],
            ['name', '통장이름', 'text', true],
            ['owner', '예금주'],
            ['account_number', '계좌번호'],
            ['init_balance', '초기 잔액', 'amount'],
            ['issued_date', '발행일'],
            ['maturity_date', '만기일'],
            ['memo', '메모', 'textarea'],
        ],
    },
    cards: {
        label: '카드',
        fields: [
            ['company', '카드사', 'text', true],
            ['name', '카드명', 'text', true],
            ['pay_day', '결제일'],
            ['card_number', '카드번호'],
            ['account_id', '연결 통장', 'account'],
            ['memo', '메모', 'textarea'],
        ],
    },
};

const emptyForm = (config) => Object.fromEntries(config.fields.map(([key, , type]) => [
    key, type === 'amount' ? '0' : '',
]));

export function attachPaymentMethodManager(page, templates, {
    type,
    selectedId = '',
    options = [],
    onChanged,
    amountTemplates,
    modalTemplates,
}) {
    const config = configs[type];
    if (!config) throw Error(`지원하지 않는 결제수단입니다: ${type}`);
    const container = page.querySelector('#payment-method-manager');
    const component = cloneTemplate(templates, 'payment-method-manager').firstElementChild;
    const trigger = component.querySelector('.payment-method-trigger');
    const content = component.querySelector('.payment-method-content');
    const select = component.querySelector('.payment-method-select');
    const form = component.querySelector('form');
    const fields = component.querySelector('.payment-method-fields');
    const error = component.querySelector('.search-error');
    const title = component.querySelector('.payment-method-title');
    let managedId = String(selectedId || '');
    let currentOptions = options;
    let values = emptyForm(config);
    let initial = { ...values };
    let busy = false;
    const amountInputs = new Map();

    const setError = (message) => {
        error.textContent = message || '';
        error.hidden = !message;
    };
    const dirty = () => config.fields.some(([key]) => values[key] !== initial[key]);
    const modal = createModal(modalTemplates, {
        trigger,
        heading: title,
        content,
        beforeClose: () => !busy && (!dirty() || confirm('저장하지 않은 변경사항을 버릴까요?')),
    });
    component.append(modal.element);
    const renderSelect = () => {
        select.replaceChildren(new Option(`새 ${config.label} 추가`, ''));
        for (const option of currentOptions) select.append(new Option(option.label, option.id));
        select.value = managedId;
    };
    const setValues = (next) => {
        values = { ...emptyForm(config), ...next };
        initial = { ...values };
        for (const [key] of config.fields) {
            const input = fields.querySelector(`[data-field="${key}"]`);
            if (input) input.value = values[key] ?? '';
            amountInputs.get(key)?.setValue(values[key] ?? '');
        }
        title.textContent = `${config.label} ${managedId ? '수정' : '추가'}`;
    };
    const renderFields = () => {
        fields.replaceChildren();
        for (const [key, label, kind = 'text', required = false] of config.fields) {
            const wrapper = document.createElement('label');
            wrapper.textContent = label;
            if (kind === 'amount') {
                const host = document.createElement('div');
                host.dataset.field = key;
                host.className = 'payment-method-amount';
                wrapper.append(host);
                fields.append(wrapper);
                amountInputs.set(key, attachAmountInput(component, amountTemplates, {
                    container: host,
                    label,
                    value: values[key],
                    allowNegative: true,
                    required,
                    onChange: (value) => { values[key] = value; },
                }));
                continue;
            }
            let input;
            if (kind === 'textarea') {
                input = document.createElement('textarea');
                input.rows = 3;
            } else if (kind === 'account') {
                input = document.createElement('select');
                input.append(new Option('연결 없음', ''));
                for (const option of currentOptions.accounts || []) {
                    input.append(new Option(`${option.bank} - ${option.name} (번호 ${option.id})`, option.id));
                }
            } else {
                input = document.createElement('input');
                input.type = 'text';
                input.maxLength = key === 'memo' ? 65535 : 50;
                input.required = required;
            }
            input.dataset.field = key;
            input.value = values[key] ?? '';
            input.oninput = () => { values[key] = input.value; };
            wrapper.append(input);
            fields.append(wrapper);
        }
    };
    const load = async () => {
        if (!managedId) {
            setValues(emptyForm(config));
            return;
        }
        const data = await api(`/api/${type}/manage?id=${encodeURIComponent(managedId)}`);
        setValues(data);
    };
    const choose = async (id) => {
        if (dirty() && !confirm('저장하지 않은 변경사항을 버릴까요?')) {
            select.value = managedId;
            return;
        }
        managedId = id;
        setError('');
        await load();
    };
    const setBusy = (value) => {
        busy = value;
        component.querySelectorAll('button, input, select, textarea').forEach((element) => {
            element.disabled = value;
        });
    };

    trigger.textContent = `${config.label} 관리`;
    renderFields();
    renderSelect();
    trigger.onclick = async () => {
        modal.open();
        managedId = String(selectedId || '');
        renderSelect();
        setError('');
        try { await load(); } catch (errorValue) { setError(errorValue.message); }
    };
    select.onchange = () => { choose(select.value).catch((errorValue) => setError(errorValue.message)); };
    component.querySelector('.payment-method-new').onclick = () => {
        managedId = '';
        setValues(emptyForm(config));
        renderSelect();
    };
    component.querySelector('.payment-method-delete').onclick = async () => {
        if (!managedId || !confirm(`${config.label} "${values.name || values.bank || values.company}"을 삭제할까요?`)) return;
        setBusy(true);
        try {
            await api(`/api/${type}/manage?id=${managedId}`, { method: 'DELETE' });
            managedId = '';
            setValues(emptyForm(config));
            const nextId = await onChanged('');
            selectedId = nextId || '';
            currentOptions = await api(`/api/${type}`);
            renderSelect();
        } catch (errorValue) { setError(errorValue.message); }
        finally { setBusy(false); }
    };
    form.onsubmit = (event) => {
        event.preventDefault();
        setBusy(true);
        setError('');
        api(`/api/${type}/manage${managedId ? `?id=${managedId}` : ''}`, {
            method: managedId ? 'PUT' : 'POST',
            body: JSON.stringify(values),
        }).then(async (result) => {
            managedId = String(managedId || result.id);
            const nextId = await onChanged(managedId);
            selectedId = nextId || managedId;
            await load();
            renderSelect();
        }).catch((errorValue) => setError(errorValue.message))
            .finally(() => setBusy(false));
    };
    container.replaceChildren(component);
    return {
        refresh(nextOptions, nextSelectedId = selectedId) {
            currentOptions = nextOptions;
            selectedId = nextSelectedId || '';
            managedId = selectedId;
            renderSelect();
        },
    };
}
