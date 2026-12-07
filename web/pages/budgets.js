import { api, cloneTemplate, loadTemplates, money, runAction, setNavigationGuard, shell } from '../lib.js';
import { shiftMonth } from '../lib/card-charges.js';

const maxAmount = 9223372036854775807n;

function formatAmountText(raw) {
    if (raw === '' || raw === null || raw === undefined) return '';
    return BigInt(raw).toLocaleString('en-US');
}

function parseAmountInput(value) {
    const raw = String(value ?? '').replace(/,/g, '').trim();
    if (raw === '') return { valid: true, value: '' };
    if (!/^\d+$/.test(raw) || BigInt(raw) > maxAmount) {
        return { valid: false, value: raw };
    }
    return { valid: true, value: BigInt(raw).toString() };
}

export async function budgets(version, initialMonth = '') {
    const now = new Date();
    let month = /^\d{4}-\d{2}$/.test(initialMonth)
        ? initialMonth
        : `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}`;
    const [templates, initialData] = await Promise.all([
        loadTemplates('budgets'),
        api(`/api/budgets?month=${encodeURIComponent(month)}`),
    ]);

    const page = cloneTemplate(templates);
    const modeSelect = page.querySelector('.budgets-mode');
    const monthInput = page.querySelector('.budgets-month');
    const monthLabel = page.querySelector('.budgets-month-label');
    const prevButton = page.querySelector('.budgets-prev');
    const queryButton = page.querySelector('.budgets-query');
    const nextButton = page.querySelector('.budgets-next');
    const groupFilter = page.querySelector('.budgets-group-filter');
    const loadDefaultButton = page.querySelector('.budgets-load-default');
    const copyPrevButton = page.querySelector('.budgets-copy-prev');
    const clearOverridesButton = page.querySelector('.budgets-clear-overrides');
    const openReportButton = page.querySelector('.budgets-open-report');
    const amountHeading = page.querySelector('.budgets-amount-heading');
    const referenceNote = page.querySelector('.budgets-reference-note');
    const errorBanner = page.querySelector('.budgets-error');
    const form = page.querySelector('#budgets-form');
    const tbody = page.querySelector('.budgets-table tbody');
    const emptyState = page.querySelector('.budgets-empty');
    const totalBudgetNode = page.querySelector('.budgets-total-budget');
    const totalPrevNode = page.querySelector('.budgets-total-prev');
    const totalAvg3Node = page.querySelector('.budgets-total-avg3');
    const statusNode = page.querySelector('.budgets-status');

    let currentData = initialData;
    let mode = /^\d{4}-\d{2}$/.test(initialMonth) && initialData.totals.default_total !== null ? 'month' : 'default';
    let dirty = false;
    let savedNotice = false;
    let busy = false;
    let latestRequest = 0;
    const drafts = new Map();
    const groupSubtotalCells = new Map();

    const showError = (message) => {
        errorBanner.textContent = message || '';
        errorBanner.hidden = !message;
    };

    const allRows = () => currentData.groups.flatMap((group) => group.rows);

    const resetDrafts = () => {
        drafts.clear();
        for (const row of allRows()) {
            if (mode === 'default') {
                drafts.set(row.code, {
                    amount: row.default_amount ?? '',
                    memo: row.default_memo ?? '',
                });
            } else {
                drafts.set(row.code, {
                    amount: row.month_amount ?? '',
                    memo: row.month_memo ?? '',
                });
            }
        }
        dirty = false;
    };

    const effectiveRowAmount = (row) => {
        const draft = drafts.get(row.code);
        const parsed = parseAmountInput(draft?.amount ?? '');
        if (!parsed.valid) return { valid: false, amount: null };
        if (parsed.value !== '') return { valid: true, amount: BigInt(parsed.value) };
        if (mode === 'month' && row.default_amount !== null) {
            return { valid: true, amount: BigInt(row.default_amount) };
        }
        return { valid: true, amount: null };
    };

    const updateTotals = () => {
        let totalBudget = null;
        let hasInvalid = false;
        for (const group of currentData.groups) {
            let groupBudget = null;
            for (const row of group.rows) {
                const { valid, amount } = effectiveRowAmount(row);
                if (!valid) {
                    hasInvalid = true;
                    continue;
                }
                if (amount !== null) {
                    groupBudget = (groupBudget ?? 0n) + amount;
                    totalBudget = (totalBudget ?? 0n) + amount;
                }
            }
            const subtotalCell = groupSubtotalCells.get(group.code);
            if (subtotalCell) {
                subtotalCell.textContent = groupBudget === null ? '-' : money(groupBudget);
            }
        }
        const label = mode === 'default' ? '기본 지출 예산 합계' : `${month} 지출 예산 합계`;
        totalBudgetNode.textContent = `${label}: ${totalBudget === null ? '-' : `${money(totalBudget)}원`}`;
        totalPrevNode.textContent = `지난달 실지출: ${money(currentData.totals.prev_expense)}원`;
        totalAvg3Node.textContent = `3개월 평균: ${money(currentData.totals.avg3_expense)}원`;
        statusNode.textContent = hasInvalid
            ? '금액 오류 확인 필요'
            : dirty
                ? '변경사항 있음 (F12 저장)'
                : savedNotice
                    ? '저장됨'
                    : '';
        statusNode.classList.toggle('red', hasInvalid || dirty);
    };

    const updateModeControls = () => {
        const isMonth = mode === 'month';
        modeSelect.value = mode;
        monthInput.value = month;
        monthLabel.textContent = isMonth ? '예산 월' : '참고 월';
        amountHeading.textContent = isMonth ? `${month} 예산` : '기본 예산';
        loadDefaultButton.hidden = !isMonth;
        copyPrevButton.hidden = !isMonth;
        clearOverridesButton.hidden = !isMonth;
        const prevText = currentData.prev_period
            ? `지난달(${currentData.prev_period.start} ~ ${currentData.prev_period.last})`
            : '지난달';
        const avg3Text = currentData.avg3_period
            ? `3개월 평균(${currentData.avg3_period.start} ~ ${currentData.avg3_period.last})`
            : '3개월 평균';
        referenceNote.textContent = isMonth
            ? `${month} 월별 예외 예산을 설정합니다. 비워 둔 항목은 기본 예산이 적용되며, 0원을 입력하면 해당 월 예산을 0원으로 덮어써. · 참고 기준: ${prevText}, ${avg3Text}`
            : `매월 공통으로 적용되는 기본 지출 예산을 설정합니다. 비워 둔 항목은 미설정(-)으로 유지됩니다. · 참고 기준: ${prevText}, ${avg3Text}`;
        prevButton.disabled = !monthInput.validity.valid || month <= monthInput.min;
        nextButton.disabled = !monthInput.validity.valid || month >= monthInput.max;
    };

    const populateGroupFilter = () => {
        const selected = groupFilter.value;
        groupFilter.replaceChildren(new Option('전체', ''));
        for (const group of currentData.groups) {
            groupFilter.append(new Option(`${group.code} ${group.name}`, group.code));
        }
        if ([...groupFilter.options].some((opt) => opt.value === selected)) {
            groupFilter.value = selected;
        }
    };

    const renderTable = () => {
        tbody.replaceChildren();
        groupSubtotalCells.clear();
        const selectedGroup = groupFilter.value;
        const groups = selectedGroup
            ? currentData.groups.filter((group) => group.code === selectedGroup)
            : currentData.groups;
        emptyState.hidden = groups.length > 0;

        for (const group of groups) {
            for (const [index, row] of group.rows.entries()) {
                const tr = cloneTemplate(templates, 'budget-row').firstElementChild;
                const groupCell = tr.querySelector('.budgets-group-cell');
                if (index === 0) {
                    groupCell.rowSpan = group.rows.length + 1;
                    groupCell.textContent = `${group.code} ${group.name}`;
                    groupCell.style.background = '#dbe8fb';
                } else {
                    groupCell.remove();
                }

                const categoryCell = tr.querySelector('.budgets-category-cell');
                categoryCell.textContent = `${row.code} ${row.name}`;
                if (mode === 'month' && drafts.get(row.code)?.amount !== '') {
                    const badge = document.createElement('span');
                    badge.className = 'budgets-override-badge';
                    badge.textContent = '예외';
                    categoryCell.append(' ', badge);
                }

                tr.querySelector('.budgets-prev-cell').textContent = money(row.prev_expense);
                tr.querySelector('.budgets-avg3-cell').textContent = money(row.avg3_expense);

                const draft = drafts.get(row.code) || { amount: '', memo: '' };
                const amountField = tr.querySelector('.budgets-amount-input');
                const autoButton = tr.querySelector('.budgets-auto');
                const memoField = tr.querySelector('.budgets-memo-input');

                amountField.value = formatAmountText(draft.amount);
                amountField.placeholder = mode === 'month'
                    ? (row.default_amount !== null ? `기본 ${money(row.default_amount)}` : '미설정')
                    : '미설정';
                amountField.setAttribute('aria-label', `${row.name} 예산 금액`);
                autoButton.hidden = mode !== 'default';
                autoButton.setAttribute('aria-label', `${row.name} 3개월 평균으로 기본 예산 자동 입력`);
                autoButton.onclick = () => {
                    showError('');
                    const average = BigInt(row.avg3_expense);
                    const rounded = average / 1000n * 1000n + (average % 1000n > 0n ? 1000n : 0n);
                    if (rounded < 0n || rounded > maxAmount) {
                        showError(`「${row.name}」의 3개월 평균은 예산 금액으로 입력할 수 없습니다.`);
                        return;
                    }
                    amountField.value = rounded.toString();
                    amountField.dispatchEvent(new Event('input', { bubbles: true }));
                };

                memoField.value = draft.memo;
                memoField.placeholder = mode === 'month' && row.default_memo ? `기본: ${row.default_memo}` : '';
                memoField.setAttribute('aria-label', `${row.name} 비고`);

                amountField.oninput = () => {
                    savedNotice = false;
                    dirty = true;
                    const raw = amountField.value.replace(/,/g, '');
                    if (raw === '') {
                        drafts.set(row.code, { ...drafts.get(row.code), amount: '' });
                        amountField.classList.remove('budgets-input-invalid');
                        if (mode === 'month') {
                            const existingBadge = categoryCell.querySelector('.budgets-override-badge');
                            if (existingBadge) existingBadge.remove();
                        }
                        updateTotals();
                        return;
                    }
                    if (!/^\d+$/.test(raw) || BigInt(raw) > maxAmount) {
                        drafts.set(row.code, { ...drafts.get(row.code), amount: raw });
                        amountField.classList.add('budgets-input-invalid');
                        updateTotals();
                        return;
                    }
                    amountField.classList.remove('budgets-input-invalid');
                    const cursor = amountField.selectionStart;
                    const before = amountField.value.slice(0, cursor).replace(/,/g, '').length;
                    const formatted = BigInt(raw).toLocaleString('en-US');
                    amountField.value = formatted;
                    let position = 0;
                    let digits = 0;
                    while (position < formatted.length && digits < before) {
                        if (formatted[position] !== ',') digits++;
                        position++;
                    }
                    amountField.setSelectionRange(position, position);
                    drafts.set(row.code, { ...drafts.get(row.code), amount: BigInt(raw).toString() });
                    if (mode === 'month' && !categoryCell.querySelector('.budgets-override-badge')) {
                        const badge = document.createElement('span');
                        badge.className = 'budgets-override-badge';
                        badge.textContent = '예외';
                        categoryCell.append(' ', badge);
                    }
                    updateTotals();
                };

                memoField.oninput = () => {
                    savedNotice = false;
                    dirty = true;
                    drafts.set(row.code, { ...drafts.get(row.code), memo: memoField.value });
                    updateTotals();
                };

                tbody.append(tr);
            }

            const subtotal = document.createElement('tr');
            subtotal.className = 'sub';
            const labelCell = document.createElement('td');
            labelCell.textContent = '소 계';
            const prevCell = document.createElement('td');
            prevCell.className = 'n';
            prevCell.textContent = money(group.prev_expense);
            const avg3Cell = document.createElement('td');
            avg3Cell.className = 'n';
            avg3Cell.textContent = money(group.avg3_expense);
            const budgetCell = document.createElement('td');
            budgetCell.className = 'n';
            const noteCell = document.createElement('td');
            subtotal.append(labelCell, prevCell, avg3Cell, budgetCell, noteCell);
            groupSubtotalCells.set(group.code, budgetCell);
            tbody.append(subtotal);
        }

        updateTotals();
    };

    const loadMonth = async (targetMonth, { reset = true } = {}) => {
        const request = ++latestRequest;
        showError('');
        const next = await api(`/api/budgets?month=${encodeURIComponent(targetMonth)}`);
        if (request !== latestRequest) return;
        currentData = next;
        month = next.month;
        if (reset) resetDrafts();
        populateGroupFilter();
        updateModeControls();
        renderTable();
    };

    const confirmDiscard = () => !dirty || confirm('저장하지 않은 예산 변경사항이 있습니다. 계속할까요?');

    modeSelect.onchange = () => {
        if (!confirmDiscard()) {
            modeSelect.value = mode;
            return;
        }
        mode = modeSelect.value;
        savedNotice = false;
        showError('');
        resetDrafts();
        updateModeControls();
        renderTable();
    };

    const requestMonthChange = (nextMonth) => {
        if (nextMonth < '1000-01' || nextMonth > '9999-12' || nextMonth === month) {
            monthInput.value = month;
            return;
        }
        if (mode === 'month' && !confirmDiscard()) {
            monthInput.value = month;
            return;
        }
        savedNotice = false;
        runAction(() => loadMonth(nextMonth, { reset: mode === 'month' }));
    };

    prevButton.onclick = () => requestMonthChange(shiftMonth(month, -1));
    nextButton.onclick = () => requestMonthChange(shiftMonth(month, 1));
    queryButton.onclick = () => {
        if (!monthInput.reportValidity()) return;
        requestMonthChange(monthInput.value);
    };
    monthInput.onchange = () => {
        if (monthInput.reportValidity()) requestMonthChange(monthInput.value);
    };
    groupFilter.onchange = renderTable;

    loadDefaultButton.onclick = () => {
        if (mode !== 'month') return;
        for (const row of allRows()) {
            drafts.set(row.code, {
                amount: row.default_amount ?? '',
                memo: row.default_memo ?? '',
            });
        }
        dirty = true;
        savedNotice = false;
        renderTable();
    };

    copyPrevButton.onclick = () => {
        if (mode !== 'month') return;
        const prevMonth = shiftMonth(month, -1);
        if (prevMonth < '1000-01') return;
        runAction(async () => {
            showError('');
            const prevData = await api(`/api/budgets?month=${encodeURIComponent(prevMonth)}`);
            const prevMap = new Map(prevData.groups.flatMap((group) => group.rows).map((row) => [row.code, row]));
            for (const row of allRows()) {
                const prevRow = prevMap.get(row.code);
                drafts.set(row.code, {
                    amount: prevRow?.effective_amount ?? '',
                    memo: prevRow?.effective_memo ?? '',
                });
            }
            dirty = true;
            savedNotice = false;
            renderTable();
        }).catch((error) => {
            showError(error.message);
        });
    };

    clearOverridesButton.onclick = () => {
        if (mode !== 'month') return;
        for (const row of allRows()) {
            drafts.set(row.code, { amount: '', memo: '' });
        }
        dirty = true;
        savedNotice = false;
        renderTable();
    };

    openReportButton.onclick = () => window.go('report', '', month);

    form.addEventListener('keydown', (event) => {
        if (event.key !== 'Enter' || event.defaultPrevented || event.isComposing || event.keyCode === 229 ||
            event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
        if (!(event.target instanceof HTMLInputElement)) return;
        event.preventDefault();
        const inputs = [...tbody.querySelectorAll('.budgets-amount-input, .budgets-memo-input')];
        const index = inputs.indexOf(event.target);
        if (index >= 0 && index + 1 < inputs.length) {
            inputs[index + 1].focus();
            inputs[index + 1].select?.();
        }
    });

    form.onsubmit = (event) => {
        event.preventDefault();
        if (busy) return;
        runAction(async () => {
            showError('');
            const items = [];
            for (const row of allRows()) {
                const draft = drafts.get(row.code) || { amount: '', memo: '' };
                const parsed = parseAmountInput(draft.amount);
                if (!parsed.valid) {
                    throw Error(`「${row.name}」의 예산 금액은 0 이상의 정수로 입력해야 합니다.`);
                }
                const memo = String(draft.memo ?? '').trim();
                if (memo.length > 500) {
                    throw Error(`「${row.name}」의 비고는 500자 이하로 입력해야 합니다.`);
                }
                items.push({
                    category_code: row.code,
                    amount: parsed.value === '' ? null : parsed.value,
                    memo: memo || null,
                });
            }
            busy = true;
            try {
                await api('/api/budgets', {
                    method: 'PUT',
                    body: JSON.stringify({
                        mode,
                        ...(mode === 'month' ? { month } : {}),
                        items,
                    }),
                });
                savedNotice = true;
                dirty = false;
                await loadMonth(month, { reset: true });
            } finally {
                busy = false;
            }
        }).catch((error) => {
            showError(error.message);
        });
    };

    resetDrafts();
    populateGroupFilter();
    updateModeControls();
    renderTable();
    if (shell('예산 설정', page, version, true)) {
        setNavigationGuard(() => !busy && confirmDiscard());
    }
}
