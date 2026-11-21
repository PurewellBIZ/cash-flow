import { api, cloneTemplate, loadTemplates, money, shell, runAction, showError } from '../lib.js';
import { attachReportChart } from '../components/report-chart.js';

export async function monthlyReport(version) {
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
        const chartSlot = page.querySelector('#report-chart-slot');
        const body = page.querySelector('tbody');
        const period = page.querySelector('#period');
        const empty = page.querySelector('#empty');
        let latestRequest = 0;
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
            period.textContent = `지난달 ${report.prev.start} ~ ${report.prev.last} / 이달 ${report.cur.start} ~ ${report.cur.last}`;
            body.replaceChildren();
            let hasRows = false;
            for (const group of report.groups) {
                hasRows = true;
                let previous = 0n;
                let current = 0n;
                for (const [index, row] of group.rows.entries()) {
                    previous += BigInt(row.prev);
                    current += BigInt(row.cur);
                    const element = document.createElement('tr');
                    if (index === 0) {
                        const groupCell = document.createElement('td');
                        groupCell.rowSpan = group.rows.length + 1;
                        groupCell.textContent = group.name;
                        groupCell.style.background = '#dbe8fb';
                        element.append(groupCell);
                    }
                    for (const [column, value] of [row.name, money(row.prev), money(row.cur), money(BigInt(row.cur) - BigInt(row.prev))].entries()) {
                        const cell = document.createElement('td');
                        cell.textContent = value;
                        if (column > 0) cell.className = 'n';
                        element.append(cell);
                    }
                    body.append(element);
                }
                const subtotal = document.createElement('tr');
                subtotal.className = 'sub';
                for (const value of ['소 계', money(previous), money(current), money(current - previous)]) {
                    const cell = document.createElement('td');
                    cell.textContent = value;
                    if (value !== '소 계') cell.className = 'n';
                    subtotal.append(cell);
                }
                body.append(subtotal);
            }
            empty.hidden = hasRows;
        };
        monthInput.value = new Date().toISOString().slice(0, 7);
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
        shell('월결산', page, version);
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
                error.textContent = '연도는 1000~9999 사이로 입력해 주세요.';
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
        shell('연결산', page, version);
    } catch (value) {
        showError(value, version, '연결산');
    }
}
