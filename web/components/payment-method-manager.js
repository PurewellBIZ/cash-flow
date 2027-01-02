import { api, cloneTemplate, loadTemplates, money, setNavigationGuard, shell } from '../lib.js';
import { attachAmountInput } from './amount-input.js';
import { maturityStatus } from '../lib/card-charges.js';

const configs = {
    accounts: {
        label: '통장',
        fields: [
            ['sort_position', '순번', 'position'],
            ['bank', '금융기관', 'bank', true],
            ['name', '통장이름', 'text', true],
            ['owner', '예금주', 'text', true],
            ['account_number', '계좌번호', 'text', true],
            ['init_balance', '초기 잔액', 'amount'],
            ['issued_date', '발행일', 'date'],
            ['maturity_date', '만기일', 'date'],
            ['is_active', '사용여부', 'active'],
            ['memo', '메모', 'textarea'],
        ],
    },
    cards: {
        label: '카드',
        fields: [
            ['sort_position', '순번', 'position'],
            ['company', '카드사', 'card-company', true],
            ['name', '카드이름', 'text', true],
            ['card_number', '카드번호', 'text', true],
            ['account_id', '연결통장', 'account', true],
            ['expiry', '유효기간', 'month'],
            ['pay_day', '결제일', 'pay-day'],
            ['billing_start_month', '시작 월', 'billing-month'],
            ['billing_start_day', '시작 일', 'billing-day'],
            ['billing_end_month', '종료 월', 'billing-month'],
            ['billing_end_day', '종료 일', 'billing-day'],
            ['credit_limit', '카드사용한도', 'optional-amount'],
            ['cash_service_limit', '현금서비스', 'optional-amount'],
            ['loan_limit', '대출한도', 'optional-amount'],
            ['issued_at', '발행일', 'date'],
            ['is_active', '사용여부', 'active'],
            ['card_password', '카드비밀번호', 'password'],
            ['cvc', 'CVC', 'cvc'],
            ['memo', '메모', 'textarea'],
        ],
    },
};

const emptyForm = (config) => Object.fromEntries(config.fields.map(([key, , type]) => [
    key, type === 'amount' ? '0' : '',
]));

export async function paymentMethodManager(version, type, selectedId = '') {
    const config = configs[type];
    if (!config) throw Error(`지원하지 않는 결제수단입니다: ${type}`);
    const [templates, amountTemplates, options, accounts, selected, nameTemplates] = await Promise.all([
        loadTemplates('components/payment-method-manager'),
        loadTemplates('components/amount-input'),
        api(`/api/${type}`),
        type === 'cards' ? api('/api/accounts') : Promise.resolve([]),
        selectedId ? api(`/api/${type}/manage?id=${encodeURIComponent(selectedId)}`) : Promise.resolve(null),
        api(type === 'accounts' ? '/api/bank-templates' : '/api/card-company-templates'),
    ]);
    const component = cloneTemplate(templates, 'payment-method-manager').firstElementChild;
    const returnButton = component.querySelector('.payment-method-return');
    const form = component.querySelector('form');
    const fields = component.querySelector('.payment-method-fields');
    const error = component.querySelector('.search-error');
    const title = component.querySelector('.payment-method-title');
    const saveButton = component.querySelector('.go');
    const list = component.querySelector(type === 'accounts' ? '.account-management-list' : '.card-management-list');
    const rows = list.querySelector('tbody');
    let managedId = String(selectedId || '');
    let currentOptions = options;
    let values = emptyForm(config);
    let initial = { ...values };
    let busy = false;
    const amountInputs = new Map();
    const newValues = () => ({
        ...emptyForm(config),
        sort_position: String(currentOptions.length + 1),
        ...(type === 'accounts' ? { is_active: '1' } : {}),
        ...(type === 'cards' ? { is_active: '1' } : {}),
    });

    const setError = (message) => {
        error.textContent = message || '';
        error.hidden = !message;
    };
    const dirty = () => config.fields.some(([key, , kind]) =>
        values[key] !== initial[key] ||
        (['amount', 'optional-amount'].includes(kind) && fields.querySelector(`[data-field="${key}"] .amount-input-field`).value.replace(/,/g, '') !== values[key]));
    const canLeave = () => !busy && (!dirty() || confirm('저장하지 않은 변경사항을 버릴까?'));
    const renderList = () => {
        rows.replaceChildren();
        list.querySelector(type === 'accounts' ? '.account-management-empty' : '.card-management-empty').hidden = currentOptions.length !== 0;
        const now = new Date();
        const today = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
        for (const [index, item] of currentOptions.entries()) {
            const row = cloneTemplate(templates, type === 'accounts' ? 'account-management-row' : 'card-management-row').firstElementChild;
            const id = String(item.id);
            row.dataset.id = id;
            row.classList.toggle('selected', id === managedId);
            row.setAttribute('aria-selected', String(id === managedId));
            const account = accounts.find((option) => String(option.id) === String(item.account_id));
            const cells = type === 'accounts' ? [
                ['.bank', item.bank], ['.name', item.name], ['.owner', item.owner],
                ['.account-number', item.account_number],
                ['.balance', item.balance_exact == null ? '—' : money(item.balance_exact)],
                ['.active', Number(item.is_active) === 0 ? '미사용' : '사용중'],
                ['.memo', item.memo],
            ] : [
                ['.company', item.company], ['.name', item.name], ['.card-number', item.card_number],
                ['.pay-day', item.pay_day], ['.account', account ? `${account.bank} - ${account.name}` : item.account_id ? `번호 ${item.account_id}` : '—'],
                ['.payment', item.payment ? money(item.payment.amount) : '—'],
                ['.active', item.is_active == null ? '사용중' : Number(item.is_active) === 0 ? '미사용' : '사용중'],
                ['.memo', item.memo],
            ];
            for (const [selector, value] of cells) row.querySelector(selector).textContent = value ?? '';
            if (type === 'accounts') {
                const maturity = row.querySelector('.maturity');
                const status = maturityStatus(item.maturity_date, item.is_active, today);
                maturity.textContent = status.text;
                maturity.classList.toggle('red', status.alert);
            }
            row.onclick = (event) => {
                if (!event.target.closest('button') && id !== managedId) choose(id);
            };
            row.onkeydown = (event) => {
                if (event.target === row && (event.key === 'Enter' || event.key === ' ')) {
                    event.preventDefault();
                    if (id !== managedId) choose(id);
                }
            };
            for (const [direction, button, disabled] of [
                ['up', row.querySelector('.move-up'), index === 0],
                ['down', row.querySelector('.move-down'), index === currentOptions.length - 1],
            ]) {
                button.disabled = busy || disabled;
                button.setAttribute('aria-label', `${item.name || item.bank || item.company} ${direction === 'up' ? '위로' : '아래로'} 이동`);
                button.onclick = () => moveMethod(id, direction);
            }
            const deleteButton = row.querySelector('.delete');
            deleteButton.disabled = busy;
            deleteButton.setAttribute('aria-label', `${item.name || item.bank || item.company} 삭제`);
            deleteButton.onclick = () => deleteMethod(item);
            rows.append(row);
        }
    };
    const setValues = (next) => {
        values = { ...emptyForm(config), ...next };
        if (type === 'accounts' || type === 'cards') {
            if (values.is_active === '' || values.is_active == null) values.is_active = '1';
        }
        initial = { ...values };
        for (const [key, , kind] of config.fields) {
            const input = fields.querySelector(`[data-field="${key}"]`);
            if (kind === 'active') {
                input.querySelectorAll('input').forEach((radio) => { radio.checked = radio.value === values[key]; });
            } else if (input) {
                input.value = values[key] ?? '';
                if (kind === 'date' || kind === 'month') {
                    const legacy = input.parentElement.querySelector('.payment-method-legacy-date');
                    legacy.hidden = !values[key] || input.value === values[key];
                    legacy.querySelector('span').textContent = `기존 값: ${values[key]}`;
                }
            }
            amountInputs.get(key)?.setValue(values[key] ?? '');
        }
        const billingWarning = fields.querySelector('.billing-legacy-warning');
        if (billingWarning) billingWarning.hidden = !next.billing_legacy_unconverted;
        title.textContent = `${config.label} ${managedId ? '수정' : '추가'}`;
    };
    const syncPosition = () => {
        const index = currentOptions.findIndex((account) => String(account.id) === managedId);
        const position = String(index >= 0 ? index + 1 : currentOptions.length + 1);
        if (values.sort_position === initial.sort_position) {
            values.sort_position = position;
            fields.querySelector('[data-field="sort_position"]').value = position;
        }
        initial.sort_position = position;
    };
    const renderFields = () => {
        fields.replaceChildren();
        let billingGroup;
        for (const [key, label, kind = 'text', required = false] of config.fields) {
            const isAmount = ['amount', 'optional-amount'].includes(kind);
            const isBilling = ['billing-month', 'billing-day'].includes(kind);
            const wrapper = document.createElement(isAmount ? 'div' : 'label');
            if (!isAmount) wrapper.textContent = label;
            if (kind === 'active') {
                const group = document.createElement('fieldset');
                group.className = 'payment-method-active';
                group.dataset.field = key;
                const legend = document.createElement('legend');
                legend.textContent = label;
                group.append(legend);
                for (const [value, text] of [['1', '사용중'], ['0', '미사용']]) {
                    const label = document.createElement('label');
                    const input = document.createElement('input');
                    input.type = 'radio';
                    input.name = key;
                    input.value = value;
                    input.onchange = () => { values[key] = value; };
                    label.append(input, document.createTextNode(` ${text}`));
                    group.append(label);
                }
                fields.append(group);
                continue;
            }
            if (isAmount) {
                const host = document.createElement('div');
                host.dataset.field = key;
                host.className = 'payment-method-amount';
                wrapper.append(host);
                fields.append(wrapper);
                amountInputs.set(key, attachAmountInput(component, amountTemplates, {
                    container: host,
                    label,
                    value: values[key],
                    allowNegative: kind === 'amount',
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
                input.append(new Option('통장 선택', ''));
                for (const option of accounts) {
                    input.append(new Option(`${option.bank ?? ''} / ${option.account_number ?? ''} / ${option.owner ?? ''}`, option.id));
                }
            } else if (kind === 'billing-month') {
                input = document.createElement('select');
                for (const [value, text] of [['', '선택'], ['-2', '전전월'], ['-1', '전월'], ['0', '당월']]) {
                    input.append(new Option(text, value));
                }
            } else {
                input = document.createElement('input');
                input.type = ['date', 'month'].includes(kind) ? kind
                    : ['position', 'billing-day'].includes(kind) ? 'number' : 'text';
                if (input.type === 'text') input.maxLength = 50;
                if (kind === 'position') { input.min = '1'; input.step = '1'; }
                if (kind === 'billing-day') { input.min = '1'; input.max = '31'; input.step = '1'; }
                if (kind === 'pay-day') { input.inputMode = 'numeric'; input.pattern = '(0?[1-9]|[12][0-9]|3[01])\\s*일?'; }
                if (kind === 'password' || kind === 'cvc') input.autocomplete = 'off';
                if (kind === 'cvc') { input.inputMode = 'numeric'; input.maxLength = 4; input.pattern = '[0-9]{3,4}'; }
            }
            input.required = required;
            if (key === 'memo') input.title = '메모에 #해시태그를 쓸 수 있습니다. 예: #여행';
            input.dataset.field = key;
            input.value = values[key] ?? '';
            input.oninput = () => {
                values[key] = input.value;
                if (kind === 'date' || kind === 'month') wrapper.querySelector('.payment-method-legacy-date').hidden = true;
            };
            if (kind === 'bank' || kind === 'card-company') {
                const datalist = document.createElement('datalist');
                datalist.id = `${kind}-template-options`;
                for (const template of nameTemplates.templates) {
                    datalist.append(new Option(template.title, template.title));
                }
                input.setAttribute('list', datalist.id);
                wrapper.append(input, datalist);
            } else {
                wrapper.append(input);
            }
            if (kind === 'date' || kind === 'month') {
                const legacy = document.createElement('small');
                legacy.className = 'payment-method-legacy-date';
                legacy.hidden = true;
                const text = document.createElement('span');
                const clear = document.createElement('button');
                clear.type = 'button';
                clear.textContent = '기존 값 지우기';
                clear.onclick = () => { values[key] = ''; input.value = ''; legacy.hidden = true; };
                legacy.append(text, clear);
                wrapper.append(legacy);
            }
            if (isBilling) {
                if (!billingGroup) {
                    billingGroup = document.createElement('fieldset');
                    billingGroup.className = 'payment-method-billing';
                    const legend = document.createElement('legend');
                    legend.textContent = '청구기간';
                    billingGroup.append(legend);
                    fields.append(billingGroup);
                }
                billingGroup.append(wrapper);
                if (key === 'billing_end_day') {
                    const warning = document.createElement('small');
                    warning.className = 'billing-legacy-warning';
                    warning.textContent = '기존 청구기간 코드를 변환하지 못했습니다. 기간을 직접 입력해야 합니다.';
                    warning.hidden = true;
                    billingGroup.append(warning);
                }
            } else {
                fields.append(wrapper);
            }
        }
    };
    const choose = async (id) => {
        if (!canLeave()) {
            return;
        }
        setError('');
        setBusy(true);
        try {
            const data = id ? await api(`/api/${type}/manage?id=${encodeURIComponent(id)}`) : newValues();
            managedId = id;
            if (id) selectedId = id;
            setValues(data);
            renderList();
        } catch (errorValue) {
            setError(errorValue.message);
        } finally {
            setBusy(false);
        }
    };
    const setBusy = (value) => {
        busy = value;
        component.querySelectorAll('button, input, select, textarea').forEach((element) => {
            element.disabled = value;
        });
        renderList();
    };

    const moveMethod = async (id, direction) => {
        setBusy(true);
        setError('');
        let moved = false;
        try {
            await api(`/api/${type}/order`, {
                method: 'PUT',
                body: JSON.stringify({ id: Number(id), direction }),
            });
            const index = currentOptions.findIndex((account) => String(account.id) === id);
            const next = index + (direction === 'up' ? -1 : 1);
            [currentOptions[index], currentOptions[next]] = [currentOptions[next], currentOptions[index]];
            moved = true;
            syncPosition();
            renderList();
            currentOptions = await api(`/api/${type}`);
            syncPosition();
            renderList();
        } catch (errorValue) {
            setError(errorValue.message);
        } finally {
            setBusy(false);
            if (moved) [...rows.children].find((row) => row.dataset.id === id)?.focus();
        }
    };
    const deleteMethod = async (item) => {
        const id = String(item.id);
        if (id === managedId && !canLeave()) return;
        if (!confirm(`${config.label} "${item.name || item.bank || item.company}"과 모든 거래 내역을 삭제할까요?`)) return;
        setBusy(true);
        setError('');
        try {
            await api(`/api/${type}/manage?id=${encodeURIComponent(id)}`, { method: 'DELETE' });
            currentOptions = currentOptions.filter((option) => String(option.id) !== id);
            if (selectedId === id) selectedId = '';
            if (managedId === id) {
                managedId = '';
                setValues(newValues());
            }
            syncPosition();
            renderList();
            currentOptions = await api(`/api/${type}`);
            syncPosition();
            renderList();
        } catch (errorValue) {
            setError(errorValue.message);
        } finally {
            setBusy(false);
        }
    };

    returnButton.textContent = `${config.label}${type === 'cards' ? '로' : '으로'} 돌아가기`;
    returnButton.onclick = () => window.go(type, selectedId);
    list.hidden = false;
    saveButton.textContent = '저장하기 (F12)';
    renderFields();
    if (selected) {
        setValues(selected);
        managedId = String(selectedId || '');
    } else {
        setValues(newValues());
        managedId = '';
    }
    renderList();
    component.querySelector('.payment-method-new').onclick = () => { choose(''); };
    form.onsubmit = async (event) => {
        event.preventDefault();
        setBusy(true);
        setError('');
        try {
            const result = await api(`/api/${type}/manage${managedId ? `?id=${managedId}` : ''}`, {
                method: managedId ? 'PUT' : 'POST',
                body: JSON.stringify(values),
            });
            managedId = String(managedId || result.id);
            selectedId = managedId;
            const previous = currentOptions.find((option) => String(option.id) === managedId);
            if (previous) {
                const active = previous.is_active;
                Object.assign(previous, values);
                if (type === 'accounts' || type === 'cards') {
                    if (values.is_active === '') previous.is_active = active;
                }
            }
            else currentOptions.push({ ...values, id: managedId });
            setValues(values);
            renderList();
            setValues(await api(`/api/${type}/manage?id=${encodeURIComponent(managedId)}`));
            currentOptions = await api(`/api/${type}`);
            renderList();
        } catch (errorValue) {
            setError(errorValue.message);
        } finally {
            setBusy(false);
        }
    };
    if (shell(`${config.label} 관리`, component, version)) setNavigationGuard(canLeave);
}
