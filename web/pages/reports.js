import { api, cloneTemplate, loadTemplates, money, shell, runAction, showError } from '../lib.js';
import { attachReportChart } from '../components/report-chart.js';

function formatRate(actual, budget) {
    if (budget === null) return '-';
    if (budget === 0n) return actual > 0n ? '초과' : '0.0%';
    const sign = actual < 0n ? -1n : 1n;
    const absActual = actual < 0n ? -actual : actual;
    const tenths = sign * ((absActual * 1000n + budget / 2n) / budget);
    const whole = tenths / 10n;
    const frac = tenths < 0n ? -(tenths % 10n) : (tenths % 10n);
    return `${whole}.${frac}%`;
}

export async function monthlyReport(version, initialMonth = '') {
    try {
        const [templates, chartTemplates, modalTemplates] = await Promise.all([
            loadTemplates('monthly'),
            loadTemplates('components/report-chart'),
            loadTemplates('components/modal'),
        ]);
        const page = cloneTemplate(templates);
        const monthInput = page.querySelector('#month');
        const monthForm = page.querySelector('.monthly-report-month-form');
        const previousMonth = page.querySelector('.monthly-prev');
        const nextMonth = page.querySelector('.monthly-next');
        const viewMode = page.querySelector('.monthly-view-mode');
        const budgetsOpen = page.querySelector('.monthly-budgets-open');
        const chartSlot = page.querySelector('#report-chart-slot');
        const head = page.querySelector('thead');
        const body = page.querySelector('tbody');
        const period = page.querySelector('#period');
        const budgetSummary = page.querySelector('#monthly-budget-summary');
        const empty = page.querySelector('#empty');
        let latestRequest = 0;
        let currentReport = null;

        const appendSummaryItem = (label, value, isNegative = false) => {
            const item = document.createElement('span');
            const strong = document.createElement('strong');
            strong.textContent = value;
            if (isNegative) strong.className = 'red';
            item.append(`${label} `, strong);
            budgetSummary.append(item);
        };

        const renderReport = () => {
            if (!currentReport) return;
            const report = currentReport;
            const mode = viewMode.value;
            period.textContent = `지난달 ${report.prev.start} ~ ${report.prev.last} / 이달 ${report.cur.start} ~ ${report.cur.last}`;

            budgetSummary.replaceChildren();
            const summary = report.budget_summary;
            if (summary && summary.total_budget !== null && summary.total_budget !== undefined) {
                const totalBudget = BigInt(summary.total_budget);
                const budgetedExpense = BigInt(summary.budgeted_expense);
                const totalExpense = BigInt(summary.total_expense);
                const remaining = BigInt(summary.remaining);
                appendSummaryItem('총 지출 예산', `${money(totalBudget)}원`);
                if (budgetedExpense === totalExpense) {
                    appendSummaryItem('이달 지출', `${money(totalExpense)}원`);
                } else {
                    appendSummaryItem('예산 항목 지출', `${money(budgetedExpense)}원`);
                    appendSummaryItem('전체 지출', `${money(totalExpense)}원`);
                }
                appendSummaryItem('잔여 예산', `${money(remaining)}원`, remaining < 0n);
                appendSummaryItem('소진율', formatRate(budgetedExpense, totalBudget), budgetedExpense > totalBudget);
                budgetSummary.hidden = false;
            } else {
                budgetSummary.textContent = '설정된 지출 예산이 없습니다.';
                budgetSummary.hidden = false;
            }

            const headers = mode === 'budget'
                ? ['대분류', '소분류', '이달 예산', '이달의 결산', '잔여 예산', '달성률']
                : mode === 'prev'
                    ? ['대분류', '소분류', '지난달 결산', '이달의 결산', '증감(이달-지난달)']
                    : ['대분류', '소분류', '지난달 결산', '이달 예산', '이달의 결산', '증감(이달-지난달)', '잔여 예산', '달성률'];
            const headerRow = document.createElement('tr');
            for (const label of headers) {
                const th = document.createElement('th');
                th.textContent = label;
                headerRow.append(th);
            }
            head.replaceChildren(headerRow);

            body.replaceChildren();
            let hasRows = false;
            for (const group of report.groups) {
                hasRows = true;
                const isIncomeGroup = group.code === '0';
                let previous = 0n;
                let current = 0n;
                let groupBudget = 0n;
                let groupHasBudget = false;
                for (const [index, row] of group.rows.entries()) {
                    const prevVal = BigInt(row.prev);
                    const curVal = BigInt(row.cur);
                    previous += prevVal;
                    current += curVal;
                    const hasBudget = !isIncomeGroup && row.budget !== null && row.budget !== undefined;
                    const budgetVal = hasBudget ? BigInt(row.budget) : null;
                    if (hasBudget) {
                        groupBudget += budgetVal;
                        groupHasBudget = true;
                    }
                    const remainingVal = hasBudget ? budgetVal - curVal : null;
                    const rateText = formatRate(curVal, budgetVal);
                    const exceeded = hasBudget && curVal > budgetVal;

                    const element = document.createElement('tr');
                    if (index === 0) {
                        const groupCell = document.createElement('td');
                        groupCell.rowSpan = group.rows.length + 1;
                        groupCell.textContent = group.name;
                        groupCell.style.background = '#dbe8fb';
                        element.append(groupCell);
                    }
                    const columns = mode === 'budget'
                        ? [
                            { text: row.name, numeric: false },
                            { text: hasBudget ? money(budgetVal) : '-', numeric: true },
                            { text: money(curVal), numeric: true },
                            { text: hasBudget ? money(remainingVal) : '-', numeric: true, red: hasBudget && remainingVal < 0n },
                            { text: rateText, numeric: true, red: exceeded },
                        ]
                        : mode === 'prev'
                            ? [
                                { text: row.name, numeric: false },
                                { text: money(prevVal), numeric: true },
                                { text: money(curVal), numeric: true },
                                { text: money(curVal - prevVal), numeric: true },
                            ]
                            : [
                                { text: row.name, numeric: false },
                                { text: money(prevVal), numeric: true },
                                { text: hasBudget ? money(budgetVal) : '-', numeric: true },
                                { text: money(curVal), numeric: true },
                                { text: money(curVal - prevVal), numeric: true },
                                { text: hasBudget ? money(remainingVal) : '-', numeric: true, red: hasBudget && remainingVal < 0n },
                                { text: rateText, numeric: true, red: exceeded },
                            ];
                    for (const col of columns) {
                        const cell = document.createElement('td');
                        cell.textContent = col.text;
                        if (col.numeric) cell.classList.add('n');
                        if (col.red) cell.classList.add('red');
                        element.append(cell);
                    }
                    body.append(element);
                }

                const groupRemaining = groupHasBudget ? groupBudget - current : null;
                const groupRate = groupHasBudget ? formatRate(current, groupBudget) : '-';
                const groupExceeded = groupHasBudget && current > groupBudget;
                const subtotal = document.createElement('tr');
                subtotal.className = 'sub';
                const subColumns = mode === 'budget'
                    ? [
                        { text: '소 계', numeric: false },
                        { text: groupHasBudget ? money(groupBudget) : '-', numeric: true },
                        { text: money(current), numeric: true },
                        { text: groupHasBudget ? money(groupRemaining) : '-', numeric: true, red: groupHasBudget && groupRemaining < 0n },
                        { text: groupRate, numeric: true, red: groupExceeded },
                    ]
                    : mode === 'prev'
                        ? [
                            { text: '소 계', numeric: false },
                            { text: money(previous), numeric: true },
                            { text: money(current), numeric: true },
                            { text: money(current - previous), numeric: true },
                        ]
                        : [
                            { text: '소 계', numeric: false },
                            { text: money(previous), numeric: true },
                            { text: groupHasBudget ? money(groupBudget) : '-', numeric: true },
                            { text: money(current), numeric: true },
                            { text: money(current - previous), numeric: true },
                            { text: groupHasBudget ? money(groupRemaining) : '-', numeric: true, red: groupHasBudget && groupRemaining < 0n },
                            { text: groupRate, numeric: true, red: groupExceeded },
                        ];
                for (const col of subColumns) {
                    const cell = document.createElement('td');
                    cell.textContent = col.text;
                    if (col.numeric) cell.classList.add('n');
                    if (col.red) cell.classList.add('red');
                    subtotal.append(cell);
                }
                body.append(subtotal);
            }
            empty.hidden = hasRows;
        };

        const load = async () => {
            const request = ++latestRequest;
            let report;
            try {
                report = await api('/api/report?month=' + encodeURIComponent(monthInput.value));
            } catch (error) {
                if (request === latestRequest) throw error;
                console.error(error);
                return;
            }
            if (request !== latestRequest) return;
            currentReport = report;
            renderReport();
        };
        monthInput.value = /^\d{4}-\d{2}$/.test(initialMonth)
            ? initialMonth
            : new Date().toISOString().slice(0, 7);
        viewMode.onchange = renderReport;
        budgetsOpen.onclick = () => window.go('budgets', '', monthInput.value);
        attachReportChart(chartSlot, chartTemplates, modalTemplates, {
            getValue: () => monthInput.value,
            setValue: (value) => { monthInput.value = value; refreshMonth(); },
            getReport: (value) => api('/api/report/chart?month=' + encodeURIComponent(value)),
        });
        const updateMonthControls = () => {
            previousMonth.disabled = !monthInput.validity.valid || monthInput.value <= monthInput.min;
            nextMonth.disabled = !monthInput.validity.valid || monthInput.value >= monthInput.max;
        };
        const refreshMonth = () => {
            updateMonthControls();
            if (!monthInput.reportValidity()) {
                latestRequest++;
                return;
            }
            runAction(load);
        };
        monthInput.oninput = updateMonthControls;
        monthInput.onchange = refreshMonth;
        monthForm.onsubmit = (event) => { event.preventDefault(); refreshMonth(); };
        previousMonth.onclick = () => { monthInput.stepDown(); refreshMonth(); };
        nextMonth.onclick = () => { monthInput.stepUp(); refreshMonth(); };
        updateMonthControls();
        await load();
        shell('월결산', page, version, true);
    } catch (error) {
        showError(error, version, '월결산');
    }
}

export async function annualReport(version) {
    try {
        const [templates, chartTemplates, modalTemplates] = await Promise.all([
            loadTemplates('annual'),
            loadTemplates('components/report-chart'),
            loadTemplates('components/modal'),
        ]);
        const page = cloneTemplate(templates);
        const form = page.querySelector('.annual-report-year-form');
        const input = page.querySelector('.annual-year-input');
        const previous = page.querySelector('.annual-prev');
        const next = page.querySelector('.annual-next');
        const description = page.querySelector('.annual-description');
        const error = page.querySelector('.annual-error');
        const loading = page.querySelector('.annual-loading');
        const empty = page.querySelector('.annual-empty');
        const table = page.querySelector('.annual-report-table');
        const head = table.querySelector('thead');
        const body = table.querySelector('tbody');
        let year = new Date().getFullYear();
        let requestId = 0;
        attachReportChart(page.querySelector('#report-chart-slot'), chartTemplates, modalTemplates, {
            annual: true,
            getValue: () => String(year),
            setValue: (value) => showYear(value),
            getReport: async (value) => {
                const report = await api(`/api/report/year?year=${encodeURIComponent(value)}`);
                return {
                    description: `${report.year}년 (${report.start} ~ ${report.end})`,
                    labels: report.periods.map((_, index) => `${index + 1}월`),
                    expense: {
                        groups: report.groups.map((group) => ({
                            code: group.code === null ? 'unclassified' : `group:${group.code}`,
                            name: group.name,
                            rows: group.rows.map((row) => ({ name: row.name, values: row.months })),
                        })),
                    },
                };
            },
        });
        const render = (report) => {
            description.textContent = `${report.year}년 (${report.start} ~ ${report.end})`;
            head.replaceChildren();
            body.replaceChildren();
            const header = document.createElement('tr');
            ['대분류', '소분류', '연 합계', ...report.periods.map((_, index) => `${index + 1}월`)].forEach((value, index) => {
                const cell = document.createElement('th');
                cell.textContent = value;
                if (index >= 2) cell.className = 'n';
                header.append(cell);
            });
            head.append(header);
            for (const group of report.groups) {
                const subtotal = document.createElement('tr');
                subtotal.className = 'sub';
                appendAnnualCells(subtotal, [group.name, '소계', group.total, ...group.months]);
                body.append(subtotal);
                for (const row of group.rows) {
                    const element = document.createElement('tr');
                    appendAnnualCells(element, ['', group.code === null ? '미등록 계정과목' : row.name, row.total, ...row.months]);
                    body.append(element);
                }
            }
            const total = document.createElement('tr');
            total.className = 'annual-report-total';
            const label = document.createElement('td');
            label.colSpan = 2;
            label.textContent = '지출 합계';
            total.append(label);
            appendAnnualCells(total, [report.total, ...report.months], true);
            body.append(total);
            table.hidden = report.groups.length === 0;
            empty.hidden = report.groups.length !== 0;
        };
        const appendAnnualCells = (row, values, allAmounts = false) => {
            values.forEach((value, index) => {
                const cell = document.createElement('td');
                cell.textContent = !allAmounts && index < 2 ? value : money(value);
                cell.title = cell.textContent;
                if (index > (allAmounts ? -1 : 1)) cell.className = 'n';
                row.append(cell);
            });
        };
        const load = async () => {
            const request = ++requestId;
            loading.hidden = false;
            table.hidden = true;
            empty.hidden = true;
            error.hidden = true;
            try {
                const report = await api(`/api/report/year?year=${encodeURIComponent(String(year))}`);
                if (request !== requestId) return;
                render(report);
            } catch (value) {
                if (request !== requestId) return;
                error.textContent = value.message;
                error.hidden = false;
            } finally {
                if (request === requestId) loading.hidden = true;
            }
            input.value = year;
            previous.disabled = year <= 1000;
            next.disabled = year >= 9999;
        };
        const showYear = (value) => {
            const nextYear = Number(value);
            if (!Number.isInteger(nextYear) || nextYear < 1000 || nextYear > 9999) {
                error.textContent = '연도는 1000~9999 사이로 입력해야 합니다.';
                error.hidden = false;
                return;
            }
            year = nextYear;
            input.value = year;
            previous.disabled = year <= 1000;
            next.disabled = year >= 9999;
            load();
        };
        form.onsubmit = (event) => { event.preventDefault(); showYear(input.value); };
        previous.onclick = () => showYear(year - 1);
        next.onclick = () => showYear(year + 1);
        input.value = year;
        await load();
        shell('연결산', page, version, true);
    } catch (value) {
        showError(value, version, '연결산');
    }
}
