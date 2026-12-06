import { cloneTemplate } from '../lib.js';
import { createModal } from './modal.js';

const NS = 'http://www.w3.org/2000/svg';
const palette = [
    '#83aeda', '#e6a3ad', '#83bea6', '#e6bf80',
    '#b2a1cf', '#7bbfc5', '#dba1c4', '#b6c886',
    '#dba990', '#8eb8c9', '#c4a99c', '#a5b0d7',
];
const colors = (index) => palette[index] ?? `hsl(${(index * 137.5) % 360}, 50%, 70%)`;
const amount = (value) => BigInt(value || 0).toLocaleString('ko-KR');
const svg = (name, attributes = {}) => {
    const element = document.createElementNS(NS, name);
    for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, value);
    return element;
};

export function attachReportChart(page, templates, modalTemplates, { getReport, getValue, setValue, annual = false }) {
    const component = cloneTemplate(templates, 'report-chart').firstElementChild;
    const trigger = component.querySelector('.report-chart-trigger');
    const heading = component.querySelector('#report-chart-title');
    const content = component.querySelector('.report-chart-content');
    const dateForm = component.querySelector('.report-chart-date-form');
    const dateLabel = component.querySelector('.report-chart-date-label');
    const dateInput = component.querySelector('.report-chart-date-input');
    const datePrevious = component.querySelector('.report-chart-date-prev');
    const dateNext = component.querySelector('.report-chart-date-next');
    const type = component.querySelector('.report-chart-type');
    const group = component.querySelector('.report-chart-group');
    const income = component.querySelector('.report-chart-income');
    const budget = component.querySelector('.report-chart-budget');
    const period = component.querySelector('.report-chart-period');
    const periodLabel = component.querySelector('.report-chart-pie-period');
    const description = component.querySelector('.report-chart-description');
    const error = component.querySelector('.report-chart-error');
    const chart = component.querySelector('svg');
    const legend = component.querySelector('.report-chart-legend');
    const tooltip = component.querySelector('.report-chart-tooltip');
    const hiddenDatasets = new Set();
    const track = (element, text) => {
        element.addEventListener('pointermove', (event) => {
            tooltip.textContent = typeof text === 'function' ? text(event) : text;
            tooltip.hidden = false;
            const bounds = tooltip.getBoundingClientRect();
            tooltip.style.left = `${Math.max(0, Math.min(event.clientX + 12, window.innerWidth - bounds.width))}px`;
            tooltip.style.top = `${Math.max(0, Math.min(event.clientY + 12, window.innerHeight - bounds.height))}px`;
        });
        element.addEventListener('pointerleave', () => { tooltip.hidden = true; });
    };
    const appendText = (attributes, value) => {
        const element = svg('text', attributes);
        element.textContent = value;
        chart.append(element);
    };
    const tableHead = component.querySelector('thead');
    const tableBody = component.querySelector('tbody');
    if (annual) {
        heading.textContent = '연결산 그래프';
        type.querySelector('option[value="bar"]').remove();
        type.value = 'line';
        income.closest('label').hidden = true;
        budget.closest('label').hidden = true;
        dateLabel.textContent = '연도';
        dateInput.type = 'number';
        dateInput.min = '1000';
        dateInput.max = '9999';
        dateInput.step = '1';
        datePrevious.textContent = '이전 연도';
        dateNext.textContent = '다음 연도';
    }
    let report = null;
    let latestRequest = 0;
    const modal = createModal(modalTemplates, {
        trigger,
        heading,
        content,
        onClose: () => { latestRequest++; tooltip.hidden = true; },
    });
    modal.dialog.classList.add('report-chart-dialog');
    component.append(modal.element);

    const rows = () => {
        const groups = report.expense.groups;
        if (group.value === 'all') {
            return groups.map((item) => {
                const hasBudget = item.rows.some((row) => row.budget !== null && row.budget !== undefined);
                const budgetSum = hasBudget
                    ? item.rows.reduce((sum, row) => sum + (row.budget !== null && row.budget !== undefined ? BigInt(row.budget) : 0n), 0n).toString()
                    : null;
                return {
                    name: item.name,
                    values: report.labels.map((_, index) =>
                        item.rows.reduce((sum, row) => sum + BigInt(row.values[index] || 0), 0n).toString()),
                    budget: budgetSum,
                };
            });
        }
        return groups.filter((item) => item.code === group.value).flatMap((item) => item.rows);
    };
    const draw = () => {
        const scrollTop = legend.scrollTop;
        tooltip.hidden = true;
        chart.replaceChildren();
        legend.replaceChildren();
        tableHead.replaceChildren();
        tableBody.replaceChildren();
        if (!report) return;
        const selectedRows = rows();
        const includeBudget = !annual && budget.checked && type.value === 'bar';
        const labels = includeBudget ? [report.labels[0], '이달 예산', report.labels[1]] : report.labels;
        const includeIncome = !annual && income.checked && type.value !== 'pie';
        const allDatasets = selectedRows.map((row, index) => ({
            id: index,
            name: row.name,
            values: includeBudget ? [row.values[0], row.budget ?? '0', row.values[1]] : row.values,
            budget: row.budget ?? null,
            cur: row.values[1] ?? '0',
            color: colors(index),
        }));
        if (includeIncome) {
            const incomeRows = (report.income.groups || []).flatMap((item) => item.rows);
            const incomeValues = report.labels.map((_, index) => incomeRows.reduce((sum, row) => sum + BigInt(row.values[index] || 0), 0n).toString());
            allDatasets.push({
                id: 'income',
                name: '수입 합계',
                values: includeBudget ? [incomeValues[0], '0', incomeValues[1]] : incomeValues,
                budget: null,
                cur: incomeValues[1] ?? '0',
                color: colors(allDatasets.length),
            });
        }
        const width = 760, height = 360, left = 100, right = 18, top = 20, bottom = 40;
        const plotWidth = width - left - right, plotHeight = height - top - bottom;
        for (const [index, dataset] of allDatasets.entries()) {
            const item = document.createElement('button');
            item.type = 'button';
            item.setAttribute('aria-pressed', String(!hiddenDatasets.has(dataset.id)));
            const swatch = document.createElement('i');
            swatch.style.backgroundColor = dataset.color;
            swatch.setAttribute('aria-hidden', 'true');
            item.append(swatch, document.createTextNode(dataset.name));
            item.onclick = () => {
                if (hiddenDatasets.has(dataset.id)) hiddenDatasets.delete(dataset.id);
                else hiddenDatasets.add(dataset.id);
                draw();
                legend.querySelectorAll('button')[index].focus({ preventScroll: true });
            };
            legend.append(item);
        }
        legend.scrollTop = scrollTop;
        const datasets = allDatasets.filter((dataset) => !hiddenDatasets.has(dataset.id));
        if (type.value === 'pie') {
            const index = Number(period.value);
            const pieLabel = annual && period.value === 'annual' ? '연 합계' : labels[index];
            const totals = datasets.map((dataset) => pieLabel === '연 합계'
                ? dataset.values.reduce((sum, value) => sum + BigInt(value), 0n)
                : BigInt(dataset.values[index] || 0));
            const total = totals.reduce((sum, value) => sum + value, 0n);
            if (totals.some((value) => value < 0n) || total === 0n) {
                appendText({ x: width / 2, y: height / 2, 'text-anchor': 'middle' },
                    totals.some((value) => value < 0n) ? '음수 금액은 원형 그래프로 표시할 수 없습니다.' : '선택한 조건에 해당하는 금액이 없습니다.');
            } else {
                const centerX = width / 2, centerY = height / 2, radius = 130;
                let angle = -Math.PI / 2;
                totals.forEach((value, indexValue) => {
                    if (value === 0n) return;
                    const next = angle + Number(value) / Number(total) * Math.PI * 2;
                    const large = next - angle > Math.PI ? 1 : 0;
                    const point = (r, a) => [centerX + r * Math.cos(a), centerY + r * Math.sin(a)];
                    const [x1, y1] = point(radius, angle), [x2, y2] = point(radius, next);
                    const path = value === total
                        ? svg('circle', { cx: centerX, cy: centerY, r: radius, fill: datasets[indexValue].color, stroke: '#fff' })
                        : svg('path', { d: `M ${centerX} ${centerY} L ${x1} ${y1} A ${radius} ${radius} 0 ${large} 1 ${x2} ${y2} Z`, fill: datasets[indexValue].color, stroke: '#fff' });
                    track(path, `${datasets[indexValue].name} / ${pieLabel}: ${amount(value)}`);
                    chart.append(path);
                    angle = next;
                });
            }
        } else {
            const values = datasets.flatMap((dataset) => dataset.values.map((value) => Number(value)));
            const minimum = Math.min(0, ...values);
            const maximum = Math.max(0, ...values) || (minimum === 0 ? 1 : 0);
            const range = maximum - minimum;
            const y = (value) => top + (maximum - value) / range * plotHeight;
            const zeroY = y(0);
            chart.append(svg('line', { x1: left, y1: top, x2: left, y2: height - bottom, stroke: '#526174' }));
            chart.append(svg('line', { x1: left, y1: zeroY, x2: width - right, y2: zeroY, stroke: '#526174' }));
            for (let tick = 0; tick <= 4; tick++) {
                const value = maximum - range * tick / 4;
                const tickY = top + plotHeight * tick / 4;
                appendText({ x: left - 6, y: tickY + 4, 'text-anchor': 'end', 'font-size': 'calc(11px * var(--font-scale, 1))' }, Math.round(value).toLocaleString('ko-KR'));
            }
            labels.forEach((label, index) => {
                const x = left + plotWidth * (index + 0.5) / labels.length;
                appendText({ x, y: height - 12, 'text-anchor': 'middle' }, label);
                if (type.value === 'bar') {
                    const barWidth = Math.min(42, plotWidth / labels.length / Math.max(1, datasets.length));
                    datasets.forEach((dataset, datasetIndex) => {
                        const value = Number(dataset.values[index] || 0);
                        const barX = x - (datasets.length * barWidth) / 2 + datasetIndex * barWidth;
                        const barHeight = Math.abs(zeroY - y(value));
                        const bar = svg('rect', { x: barX, y: Math.min(zeroY, y(value)), width: barWidth * 0.9, height: barHeight, fill: dataset.color });
                        chart.append(bar);
                        const target = barHeight ? bar : svg('rect', { x: barX, y: Math.max(top, Math.min(height - bottom - 8, zeroY - 4)), width: barWidth * 0.9, height: 8, fill: 'transparent' });
                        if (target !== bar) chart.append(target);
                        const valueLabel = includeBudget && index === 1 && dataset.budget === null
                            ? '미설정'
                            : amount(dataset.values[index]);
                        track(target, `${dataset.name} / ${label}: ${valueLabel}`);
                    });
                }
            });
            if (type.value === 'line') {
                datasets.forEach((dataset) => {
                    const points = labels.map((_, index) => `${left + plotWidth * (index + 0.5) / labels.length},${y(Number(dataset.values[index] || 0))}`).join(' ');
                    chart.append(svg('polyline', { points, fill: 'none', stroke: dataset.color, 'stroke-width': 3 }));
                    const target = svg('polyline', { points, fill: 'none', stroke: 'transparent', 'stroke-width': 14 });
                    track(target, (event) => {
                        const point = chart.createSVGPoint();
                        point.x = event.clientX;
                        point.y = event.clientY;
                        const x = point.matrixTransform(chart.getScreenCTM().inverse()).x;
                        const index = Math.max(0, Math.min(labels.length - 1, Math.round((x - left) / plotWidth * labels.length - 0.5)));
                        return `${dataset.name} / ${labels[index]}: ${amount(dataset.values[index])}`;
                    });
                    chart.append(target);
                    labels.forEach((label, index) => {
                        const point = svg('circle', { cx: left + plotWidth * (index + 0.5) / labels.length, cy: y(Number(dataset.values[index] || 0)), r: 4, fill: dataset.color });
                        track(point, `${dataset.name} / ${label}: ${amount(dataset.values[index])}`);
                        chart.append(point);
                    });
                });
            }
        }
        const header = document.createElement('tr');
        ['분류', ...(annual ? ['연 합계'] : []), ...labels, ...(includeBudget ? ['잔여 예산'] : [])].forEach((value) => { const cell = document.createElement('th'); cell.textContent = value; header.append(cell); });
        tableHead.append(header);
        datasets.forEach((dataset) => {
            const row = document.createElement('tr');
            const hasBudget = includeBudget && dataset.budget !== null && dataset.budget !== undefined;
            const remaining = hasBudget ? (BigInt(dataset.budget) - BigInt(dataset.cur)) : null;
            const values = annual
                ? [dataset.name, dataset.values.reduce((sum, value) => sum + BigInt(value), 0n), ...dataset.values]
                : [dataset.name, ...dataset.values, ...(includeBudget ? [remaining] : [])];
            values.forEach((value, index) => {
                const cell = document.createElement('td');
                if (index === 0) {
                    cell.textContent = value;
                } else if (includeBudget && index === 2 && !hasBudget) {
                    cell.textContent = '-';
                    cell.className = 'n';
                } else if (includeBudget && index === values.length - 1) {
                    cell.textContent = hasBudget ? amount(value) : '-';
                    cell.className = hasBudget && value < 0n ? 'n red' : 'n';
                } else {
                    cell.textContent = amount(value);
                    cell.className = 'n';
                }
                row.append(cell);
            });
            tableBody.append(row);
        });
    };
    const load = async (value, preserveSelection = false) => {
        const request = ++latestRequest;
        const selectedGroup = group.value;
        const selectedPeriod = period.value;
        error.hidden = true;
        report = null;
        hiddenDatasets.clear();
        description.textContent = '';
        draw();
        try {
            const result = await getReport(value);
            if (request !== latestRequest) return;
            report = result;
            description.textContent = report.description;
            if (annual) {
                period.replaceChildren(new Option('연 합계', 'annual'));
                report.labels.forEach((label, index) => period.append(new Option(label, String(index))));
                if (preserveSelection && [...period.options].some((option) => option.value === selectedPeriod)) {
                    period.value = selectedPeriod;
                }
            }
            group.replaceChildren(new Option('대분류 전체', 'all'));
            for (const item of report.expense.groups) group.append(new Option(`${item.name} 소분류`, item.code));
            if (preserveSelection && [...group.options].some((option) => option.value === selectedGroup)) {
                group.value = selectedGroup;
            }
            draw();
        } catch (value) {
            if (request !== latestRequest) {
                console.error(value);
                return;
            }
            error.textContent = value.message;
            error.hidden = false;
        }
    };
    const updateDateControls = () => {
        const valid = dateInput.validity.valid;
        const value = annual ? Number(dateInput.value) : dateInput.value;
        const min = annual ? Number(dateInput.min) : dateInput.min;
        const max = annual ? Number(dateInput.max) : dateInput.max;
        datePrevious.disabled = !valid || value <= min;
        dateNext.disabled = !valid || value >= max;
    };
    const validDate = () => {
        updateDateControls();
        if (dateInput.reportValidity()) return true;
        latestRequest++;
        error.textContent = annual ? '연도는 1000~9999 사이로 입력해야 합니다.' : '월은 1000-01~9999-12 사이로 입력해야 합니다.';
        error.hidden = false;
        return false;
    };
    const refreshDate = () => {
        if (!validDate()) return;
        const value = annual ? String(Number(dateInput.value)) : dateInput.value;
        dateInput.value = value;
        setValue(value);
        load(value, true);
    };
    trigger.onclick = () => {
        dateInput.value = getValue();
        modal.open();
        if (validDate()) load(dateInput.value);
    };
    dateInput.oninput = updateDateControls;
    dateInput.onchange = refreshDate;
    dateForm.onsubmit = (event) => { event.preventDefault(); refreshDate(); };
    datePrevious.onclick = () => { dateInput.stepDown(); refreshDate(); };
    dateNext.onclick = () => { dateInput.stepUp(); refreshDate(); };
    for (const control of [type, group, income, budget, period]) control.onchange = () => {
        if (control === group) hiddenDatasets.clear();
        periodLabel.hidden = type.value !== 'pie';
        income.disabled = type.value === 'pie';
        budget.disabled = type.value !== 'bar';
        draw();
    };
    page.append(component);
}
