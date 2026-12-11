import {
    api, attachEnterNavigation, cloneTemplate, loadTemplates, money, runAction, shell,
} from '../lib.js';
import { attachAmountInput } from '../components/amount-input.js';
import { attachCategoryPicker, requireCategory } from '../components/category-picker.js';
import { attachItemAutocomplete } from '../components/item-autocomplete.js';
import { shiftMonth } from '../lib/card-charges.js';

const frequencies = {
    weekly: '매주',
    biweekly: '격주',
    monthly: '매월',
    bimonthly: '격월',
    quarterly: '분기',
    yearly: '매년',
};
const weekdayNames = ['', '월', '화', '수', '목', '금', '토', '일'];
const ordinalNames = ['', '첫 번째', '두 번째', '세 번째', '네 번째', '마지막'];
const maxAmount = 9223372036854775807n;

export async function recurring(version, selectedMonth = '', manage = false) {
    const now = new Date();
    let month = selectedMonth || `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}`;
    const [pageTemplates, categoryTemplates, modalTemplates, amountTemplates, itemTemplates, data] =
        await Promise.all([
            loadTemplates('recurring'),
            loadTemplates('components/category-picker'),
            loadTemplates('components/modal'),
            loadTemplates('components/amount-input'),
            loadTemplates('components/item-autocomplete'),
            api(`/api/recurring?month=${encodeURIComponent(month)}`),
        ]);
    const page = cloneTemplate(pageTemplates);
    const root = page.querySelector('.recurring-page');
    root.querySelector('.recurring-applications').hidden = manage;
    root.querySelector('.recurring-management').hidden = !manage;
    const monthInput = root.querySelector('.recurring-month');
    const applicationRows = root.querySelector('.recurring-application-table tbody');
    const ruleRows = root.querySelector('.recurring-rules-table tbody');
    const applicationError = root.querySelector('.recurring-error');
    const form = root.querySelector('.recurring-form');
    const formError = root.querySelector('.recurring-form-error');
    const targetType = form.elements.namedItem('target_type');
    const targetId = form.elements.namedItem('target_id');
    const targetLabel = root.querySelector('.recurring-target-id-label');
    const syncLedger = root.querySelector('.recurring-sync-ledger');
    const categoryInput = form.elements.namedItem('category_code');
    const daySelect = form.elements.namedItem('execution_day');
    const frequencyInput = form.elements.namedItem('frequency');
    const executionType = form.elements.namedItem('execution_type');
    const executionWeek = form.elements.namedItem('execution_week');
    const executionWeekday = form.elements.namedItem('execution_weekday');
    const businessDayAdjustment = form.elements.namedItem('business_day_adjustment');
    const anchorDateInput = form.elements.namedItem('anchor_date');
    const amountInput = attachAmountInput(page, amountTemplates, {
        label: '금액',
        required: true,
        onChange: () => {},
    });
    const itemInput = attachItemAutocomplete(page, itemTemplates, {
        required: true,
        onChange: () => {},
    });
    itemInput.setTemplates(data.choices.items);
    let currentData = data;
    let loadId = 0;
    let managedId = null;
    let categoryPicker;

    for (let day = 1; day <= 31; day++) {
        const option = document.createElement('option');
        option.value = String(day);
        option.textContent = day === 31 ? '말일 (31일)' : `${day}일`;
        daySelect.append(option);
    }
    const updateScheduleFields = () => {
        const weekly = ['weekly', 'biweekly'].includes(frequencyInput.value);
        const weekday = weekly || executionType.value === 'weekday';
        form.querySelector('.recurring-type-field').hidden = weekly;
        form.querySelector('.recurring-day-field').hidden = weekday;
        form.querySelector('.recurring-weekday-fields').hidden = !weekday;
        form.querySelector('.recurring-week-ordinal-field').hidden = weekly;
        form.querySelector('.recurring-anchor-date-field').hidden = frequencyInput.value !== 'biweekly';
        executionType.disabled = weekly;
        daySelect.required = !weekday;
        executionWeek.required = weekday && !weekly;
        executionWeekday.required = weekday;
        anchorDateInput.required = frequencyInput.value === 'biweekly';
    };
    frequencyInput.onchange = updateScheduleFields;
    executionType.onchange = updateScheduleFields;
    const localToday = () => {
        const today = new Date();
        return `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, '0')}-${String(today.getDate()).padStart(2, '0')}`;
    };

    const isIncome = (code) => String(code || '').startsWith('0');
    categoryPicker = attachCategoryPicker(
        page,
        categoryTemplates,
        modalTemplates,
        data.choices.categories,
        '',
        (code) => { amountInput.setLabel(isIncome(code) ? '수입금액' : '지출금액'); },
        { isSelectable: (category) => targetType.value !== 'card' || !isIncome(category.code) },
    );
    attachEnterNavigation(form, categoryPicker, { includeSelect: true });

    const showFormError = (message) => {
        formError.textContent = message || '';
        formError.hidden = !message;
    };
    const showApplicationError = (message) => {
        applicationError.textContent = message || '';
        applicationError.hidden = !message;
    };
    const setTargetOptions = (selectedId = '') => {
        const type = targetType.value;
        const options = type === 'account' ? currentData.choices.accounts
            : type === 'card' ? currentData.choices.cards : [];
        targetLabel.hidden = type === 'ledger';
        targetLabel.firstChild.textContent = type === 'card' ? '카드' : '통장';
        targetId.disabled = type === 'ledger';
        targetId.required = type !== 'ledger';
        targetId.replaceChildren();
        for (const target of options) {
            const option = document.createElement('option');
            option.value = String(target.id);
            option.textContent = type === 'account'
                ? `${target.bank} ${target.name}${target.is_active === 0 ? ' (미사용)' : ''}`.trim()
                : `${target.company} ${target.name} (결제일 ${target.pay_day || '미지정'})`.trim();
            targetId.append(option);
        }
        if (selectedId && !options.some((option) => String(option.id) === String(selectedId))) {
            const option = document.createElement('option');
            option.value = String(selectedId);
            option.textContent = `삭제된 ${type === 'account' ? '통장' : '카드'} (${selectedId})`;
            targetId.append(option);
        }
        syncLedger.hidden = type !== 'account';
        if (selectedId) targetId.value = String(selectedId);
        const selectedCategory = currentData.choices.categories.find((category) => category.code === categoryInput.value);
        if (type === 'card' && selectedCategory && isIncome(selectedCategory.code)) {
            categoryPicker.setValue('');
            amountInput.setLabel('금액');
        }
    };
    targetType.onchange = () => setTargetOptions();
    for (const category of data.choices.categories) {
        if (category.code === categoryInput.value) amountInput.setLabel(isIncome(category.code) ? '수입금액' : '지출금액');
    }

    const resetForm = () => {
        managedId = null;
        form.reset();
        form.elements.namedItem('active').checked = true;
        frequencyInput.value = 'monthly';
        executionType.value = 'day';
        form.querySelector('.recurring-form-title').textContent = '새 고정 거래';
        form.querySelector('.go').textContent = '저장하기';
        form.querySelector('.recurring-cancel').hidden = true;
        form.querySelector('.recurring-delete').hidden = true;
        form.elements.namedItem('anchor_month').value = month;
        form.elements.namedItem('execution_day').value = '1';
        executionWeek.value = '1';
        executionWeekday.value = '1';
        anchorDateInput.value = localToday();
        updateScheduleFields();
        itemInput.setValue('');
        categoryPicker.setValue('');
        amountInput.setValue('');
        showFormError('');
        setTargetOptions();
        amountInput.setLabel('금액');
    };
    const editRule = (rule) => {
        managedId = rule.id;
        frequencyInput.value = rule.frequency;
        executionType.value = rule.execution_type;
        businessDayAdjustment.value = rule.business_day_adjustment;
        if (rule.execution_day) daySelect.value = String(rule.execution_day);
        if (rule.execution_week) executionWeek.value = String(rule.execution_week);
        if (rule.execution_weekday) executionWeekday.value = String(rule.execution_weekday);
        anchorDateInput.value = rule.anchor_date || '';
        updateScheduleFields();
        targetType.value = rule.target_type;
        setTargetOptions(rule.target_id);
        form.elements.namedItem('anchor_month').value = rule.anchor_month;
        form.elements.namedItem('end_month').value = rule.end_month || '';
        form.elements.namedItem('sync_ledger').checked = rule.sync_ledger;
        form.elements.namedItem('active').checked = rule.active;
        form.elements.namedItem('memo').value = rule.memo || '';
        itemInput.setValue(rule.title);
        categoryPicker.setValue(rule.category_code);
        amountInput.setValue(rule.amount);
        amountInput.setLabel(isIncome(rule.category_code) ? '수입금액' : '지출금액');
        form.querySelector('.recurring-form-title').textContent = '고정 거래 수정';
        form.querySelector('.go').textContent = '수정하기';
        form.querySelector('.recurring-cancel').hidden = false;
        form.querySelector('.recurring-delete').hidden = false;
        showFormError(rule.warning || '');
    };
    const managementFilter = () => {
        const target = root.querySelector('.recurring-target-filter').value;
        const active = root.querySelector('.recurring-active-filter').value;
        ruleRows.replaceChildren();
        const rules = currentData.rules.filter((rule) =>
            (!target || rule.target_type === target) &&
            (active === '' || String(rule.active) === active))
            .sort((a, b) => Number(b.active) - Number(a.active) ||
                a.target_name.localeCompare(b.target_name, 'ko') ||
                a.title.localeCompare(b.title, 'ko'));
        root.querySelector('.recurring-rules-empty').hidden = rules.length > 0;
        for (const rule of rules) {
            const row = cloneTemplate(pageTemplates, 'rule-row').firstElementChild;
            row.classList.toggle('disabled', !rule.active);
            row.querySelector('.recurring-rule-active').textContent = rule.active ? '사용중' : '중지';
            row.querySelector('.recurring-rule-frequency').textContent = frequencies[rule.frequency];
            row.querySelector('.recurring-rule-day').textContent = rule.execution_type === 'day'
                ? (rule.execution_day === 31 ? '말일' : `${rule.execution_day}일`)
                : ['weekly', 'biweekly'].includes(rule.frequency)
                    ? `${weekdayNames[rule.execution_weekday]}요일`
                    : `${ordinalNames[rule.execution_week]} ${weekdayNames[rule.execution_weekday]}요일`;
            row.querySelector('.recurring-rule-target').textContent = rule.target_name;
            row.querySelector('.recurring-rule-title').textContent = rule.title;
            row.querySelector('.recurring-rule-category').textContent =
                `${rule.category_code} ${rule.category_name || ''}`.trim();
            row.querySelector('.recurring-rule-amount').textContent = money(rule.amount);
            row.querySelector('.recurring-rule-latest').textContent = rule.latest_applied_month || '-';
            row.querySelector('.recurring-edit').onclick = () => editRule(rule);
            row.querySelector('.recurring-remove').disabled = rule.has_history;
            row.querySelector('.recurring-remove').title = rule.has_history
                ? '반영 이력이 있는 규칙은 삭제할 수 없습니다.'
                : '';
            row.querySelector('.recurring-remove').onclick = () => runAction(async () => {
                if (!confirm(`「${rule.title}」 규칙을 삭제할까요?`)) return;
                await api(`/api/recurring/${rule.id}`, { method: 'DELETE' });
                if (managedId === rule.id) resetForm();
                await refresh();
            });
            ruleRows.append(row);
        }
    };
    const selectedItems = () => [...applicationRows.querySelectorAll('tr')]
        .filter((row) => row.querySelector('.recurring-select').checked)
        .map((row) => {
            const id = Number(row.dataset.id);
            const amount = row.querySelector('.recurring-amount').value.replace(/,/g, '').trim();
            if (!/^\d+$/.test(amount) || BigInt(amount) > maxAmount) {
                throw Error('금액은 0 이상의 정수로 입력해야 합니다.');
            }
            const date = row.querySelector('.recurring-date').value;
            if (!date || date.slice(0, 7) !== month) {
                throw Error('예정일은 선택한 달 안에서 입력해야 합니다.');
            }
            return {
                rule_id: id,
                occurrence_date: row.dataset.occurrenceDate,
                date,
                amount,
                memo: row.querySelector('.recurring-memo').value,
            };
        });
    const updateSummary = () => {
        const selected = [...applicationRows.querySelectorAll('tr')]
            .filter((row) => row.querySelector('.recurring-select').checked);
        let income = 0n;
        let expense = 0n;
        for (const row of selected) {
            const amount = row.querySelector('.recurring-amount').value.replace(/,/g, '').trim();
            if (!/^\d+$/.test(amount) || BigInt(amount) > maxAmount) continue;
            if (row.dataset.income === 'true') income += BigInt(amount);
            else expense += BigInt(amount);
        }
        root.querySelector('.recurring-selected-count').textContent = `선택 ${money(selected.length)}건`;
        root.querySelector('.recurring-income').textContent = `예상 수입 ${money(income)}원`;
        root.querySelector('.recurring-expense').textContent = `예상 지출 ${money(expense)}원`;
        const hasSelection = selected.length > 0;
        root.querySelector('.recurring-apply').disabled = !hasSelection;
        root.querySelector('.recurring-skip').disabled = !hasSelection;
    };
    const renderApplications = () => {
        applicationRows.replaceChildren();
        const occurrences = currentData.rules.flatMap((rule) =>
            rule.occurrences.map((occurrence) => ({ rule, occurrence })))
            .sort((a, b) => a.occurrence.scheduled_date.localeCompare(b.occurrence.scheduled_date) ||
                a.rule.target_name.localeCompare(b.rule.target_name, 'ko') ||
                a.rule.title.localeCompare(b.rule.title, 'ko'));
        root.querySelector('.recurring-application-empty').hidden = occurrences.length > 0;
        const today = localToday();
        for (const { rule, occurrence } of occurrences) {
            const row = cloneTemplate(pageTemplates, 'application-row').firstElementChild;
            row.classList.toggle('disabled', occurrence.status === 'applied');
            row.dataset.id = String(rule.id);
            row.dataset.occurrenceDate = occurrence.occurrence_date;
            row.dataset.income = String(isIncome(rule.category_code));
            const checkbox = row.querySelector('.recurring-select');
            const dateInput = row.querySelector('.recurring-date');
            const amount = row.querySelector('.recurring-amount');
            const memo = row.querySelector('.recurring-memo');
            const warning = occurrence.warning || rule.warning;
            const editable = occurrence.status === 'pending' && !warning;
            checkbox.checked = editable && occurrence.scheduled_date <= today;
            checkbox.disabled = !editable;
            dateInput.value = occurrence.scheduled_date;
            dateInput.title = occurrence.scheduled_date === occurrence.occurrence_date
                ? '' : `기준일: ${occurrence.occurrence_date}`;
            dateInput.disabled = !editable;
            amount.value = BigInt(occurrence.applied_amount ?? rule.amount).toLocaleString('en-US');
            amount.disabled = !editable;
            memo.value = occurrence.applied_memo ?? rule.memo ?? '';
            memo.disabled = !editable;
            row.querySelector('.recurring-target').textContent = rule.target_name;
            row.querySelector('.recurring-kind').textContent = isIncome(rule.category_code) ? '수입' : '지출';
            row.querySelector('.recurring-title').textContent = rule.title;
            row.querySelector('.recurring-category').textContent =
                `${rule.category_code} ${rule.category_name || ''}`.trim();
            const status = row.querySelector('.recurring-status');
            status.textContent = warning ? `확인 필요: ${warning}` : ({
                applied: '반영됨',
                skipped: '건너뜀',
                inactive: '중지',
                pending: '미반영',
            }[occurrence.status] || occurrence.status);
            status.title = warning || '';
            checkbox.onchange = updateSummary;
            amount.oninput = () => {
                const raw = amount.value.replace(/,/g, '');
                if (!raw || !/^\d+$/.test(raw) || BigInt(raw) > maxAmount) {
                    updateSummary();
                    return;
                }
                const cursor = amount.selectionStart;
                const before = amount.value.slice(0, cursor).replace(/,/g, '').length;
                amount.value = BigInt(raw).toLocaleString('en-US');
                let position = 0;
                let digits = 0;
                while (position < amount.value.length && digits < before) {
                    if (amount.value[position] !== ',') digits++;
                    position++;
                }
                amount.setSelectionRange(position, position);
                updateSummary();
            };
            row.querySelector('.recurring-date').onchange = updateSummary;
            memo.oninput = updateSummary;
            applicationRows.append(row);
        }
        updateSummary();
    };
    const refresh = async () => {
        const request = ++loadId;
        showApplicationError('');
        const next = await api(`/api/recurring?month=${encodeURIComponent(month)}`);
        if (request !== loadId) return;
        currentData = next;
        monthInput.value = month;
        renderApplications();
        managementFilter();
    };
    const shift = (offset) => {
        const next = shiftMonth(month, offset);
        if (next < '1000-01' || next > '9999-12' || next === month) return;
        month = next;
        runAction(refresh);
    };

    monthInput.value = month;
    root.querySelector('.recurring-manage').onclick = () => window.go('recurring-manage', '', month);
    root.querySelector('.recurring-return').onclick = () => window.go('recurring', '', month);
    root.querySelector('.recurring-prev').onclick = () => shift(-1);
    root.querySelector('.recurring-next').onclick = () => shift(1);
    root.querySelector('.recurring-query').onclick = () => {
        if (!monthInput.reportValidity()) return;
        month = monthInput.value;
        runAction(refresh);
    };
    monthInput.onchange = () => {
        if (monthInput.value) {
            month = monthInput.value;
            runAction(refresh);
        }
    };
    root.querySelector('.recurring-target-filter').onchange = managementFilter;
    root.querySelector('.recurring-active-filter').onchange = managementFilter;
    root.querySelector('.recurring-cancel').onclick = resetForm;
    root.querySelector('.recurring-delete').onclick = () => {
        const rule = currentData.rules.find((item) => item.id === managedId);
        if (!rule) return;
        runAction(async () => {
            if (!confirm(`「${rule.title}」 규칙을 삭제할까요?`)) return;
            await api(`/api/recurring/${rule.id}`, { method: 'DELETE' });
            resetForm();
            await refresh();
        });
    };
    root.querySelector('.recurring-skip').onclick = () => runAction(async () => {
        const items = [...applicationRows.querySelectorAll('tr')]
            .filter((row) => row.querySelector('.recurring-select').checked)
            .map((row) => ({
                rule_id: Number(row.dataset.id),
                occurrence_date: row.dataset.occurrenceDate,
            }));
        if (!items.length) return;
        if (!confirm(`선택한 ${items.length}건을 이번 달 건너뛸까?`)) return;
        await api('/api/recurring/skip', {
            method: 'POST',
            body: JSON.stringify({ month, items }),
        });
        await refresh();
    });
    root.querySelector('.recurring-apply').onclick = () => runAction(async () => {
        const items = selectedItems();
        if (!items.length) return;
        await api('/api/recurring/apply', {
            method: 'POST',
            body: JSON.stringify({ month, items }),
        });
        await refresh();
    });
    form.onsubmit = (event) => {
        event.preventDefault();
        runAction(async () => {
            showFormError('');
            const code = requireCategory(form);
            const title = itemInput.input.value.trim();
            if (!title) throw Error('품목을 입력해야 합니다.');
            const amount = form.querySelector('.amount-input-field').value.replace(/,/g, '').trim();
            if (!/^\d+$/.test(amount) || BigInt(amount) > maxAmount) {
                throw Error('금액은 0 이상의 정수로 입력해야 합니다.');
            }
            const body = {
                frequency: frequencyInput.value,
                anchor_month: form.elements.namedItem('anchor_month').value,
                execution_type: ['weekly', 'biweekly'].includes(frequencyInput.value)
                    ? 'weekday' : executionType.value,
                business_day_adjustment: businessDayAdjustment.value,
                execution_day: frequencyInput.value !== 'weekly' && frequencyInput.value !== 'biweekly'
                    && executionType.value === 'day' ? Number(daySelect.value) : null,
                execution_week: !['weekly', 'biweekly'].includes(frequencyInput.value)
                    && executionType.value === 'weekday' ? Number(executionWeek.value) : null,
                execution_weekday: executionType.value === 'weekday'
                    || ['weekly', 'biweekly'].includes(frequencyInput.value)
                    ? Number(executionWeekday.value) : null,
                anchor_date: frequencyInput.value === 'biweekly' ? anchorDateInput.value : null,
                target_type: targetType.value,
                target_id: targetType.value === 'ledger' ? null : Number(targetId.value),
                sync_ledger: targetType.value === 'account' && form.elements.namedItem('sync_ledger').checked,
                title,
                amount,
                category_code: code,
                end_month: form.elements.namedItem('end_month').value || null,
                memo: form.elements.namedItem('memo').value,
                active: form.elements.namedItem('active').checked,
            };
            await api(managedId ? `/api/recurring/${managedId}` : '/api/recurring', {
                method: managedId ? 'PUT' : 'POST',
                body: JSON.stringify(body),
            });
            resetForm();
            await refresh();
        }).catch((error) => {
            showFormError(error.message);
            throw error;
        });
    };
    form.querySelector('.go').type = 'submit';
    setTargetOptions();
    resetForm();
    renderApplications();
    managementFilter();
    shell(manage ? '고정 거래 관리' : '고정 거래', page, version, !manage);
}
