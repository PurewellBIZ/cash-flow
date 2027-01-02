import { api, cloneTemplate, loadTemplates, money, shell, shortDate } from '../lib.js';
import { attachAmountInput } from '../components/amount-input.js';
import { attachCategoryPicker } from '../components/category-picker.js';

const initialForm = {
    dateEnabled: false, from: '', to: '', title: '', codes: '', type: 'either',
    amount: '', comparison: 'equal', memo: '', tag: '', sort: 'date', direction: 'desc',
};

function criteriaFromForm(form) {
    const data = new FormData(form);
    return {
        dateEnabled: data.get('dateEnabled') === 'on',
        from: data.get('from') || '',
        to: data.get('to') || '',
        title: data.get('title')?.trim() || '',
        codes: data.get('codes')?.trim() || '',
        type: data.get('type') || 'either',
        amount: data.get('amount')?.replace(/,/g, '') || '',
        comparison: data.get('comparison') || 'equal',
        memo: data.get('memo')?.trim() || '',
        tag: data.get('tag')?.trim() || '',
        sort: data.get('sort') || 'date',
        direction: data.get('direction') || 'desc',
    };
}

function setForm(form, criteria) {
    form.elements.namedItem('dateEnabled').checked = criteria.dateEnabled;
    for (const key of ['from', 'to', 'title', 'codes', 'memo', 'tag', 'sort', 'direction', 'type', 'comparison']) {
        form.elements.namedItem(key).value = criteria[key];
    }
    form.elements.namedItem('from').disabled = !criteria.dateEnabled;
    form.elements.namedItem('to').disabled = !criteria.dateEnabled;
}

function searchParams(criteria, page) {
    const params = new URLSearchParams({
        title: criteria.title, codes: criteria.codes, type: criteria.type,
        amount: criteria.amount, comparison: criteria.comparison, memo: criteria.memo, tag: criteria.tag,
        sort: criteria.sort, direction: criteria.direction, page: String(page),
    });
    if (criteria.dateEnabled) {
        params.set('from', criteria.from);
        params.set('to', criteria.to);
    }
    return params;
}

async function requestSearch(criteria, page) {
    return api('/api/ledger/search?' + searchParams(criteria, page));
}

export async function search(version) {
    const [templates, amountTemplates, categoryTemplates, modalTemplates, categories] = await Promise.all([
        loadTemplates('search'),
        loadTemplates('components/amount-input'),
        loadTemplates('components/category-picker'),
        loadTemplates('components/modal'),
        api('/api/categories'),
    ]);
    const page = cloneTemplate(templates);
    const form = page.querySelector('.search-form');
    attachAmountInput(page, amountTemplates, {
        label: '금액',
        required: false,
        onChange: () => {},
    });
    page.querySelector('#amount-input .amount-input-field').title =
        '금액을 입력한 경우에만 적용하며, 실제 수입 또는 지출이 있는 내역을 검색합니다.';
    setForm(form, initialForm);
    const codes = form.elements.namedItem('codes');
    const categoryTrigger = form.querySelector('#category-picker-trigger');
    attachCategoryPicker(page, categoryTemplates, modalTemplates, categories, '', (code) => {
        const current = codes.value.trim();
        if (!current.split(',').some((part) => part.trim().toLowerCase() === code.toLowerCase())) {
            codes.value = current ? `${current}${current.endsWith(',') ? ' ' : ', '}${code}` : code;
        }
        categoryTrigger.textContent = '계정과목 추가';
    });
    categoryTrigger.textContent = '계정과목 추가';
    const resultBody = page.querySelector('tbody');
    const empty = page.querySelector('#empty-result');
    const status = page.querySelector('#result-status');
    const summary = page.querySelector('#search-summary');
    const summaryCount = page.querySelector('#summary-count');
    const summaryIncome = page.querySelector('#summary-income');
    const summaryExpense = page.querySelector('#summary-expense');
    const summaryNet = page.querySelector('#summary-net');
    const tagSummary = page.querySelector('#tag-summary');
    const tagSummaryBody = page.querySelector('#tag-summary-body');
    const tagSummaryEmpty = page.querySelector('#tag-summary-empty');
    const pagination = page.querySelector('.search-pagination');
    const pageNumber = page.querySelector('#page-number');
    const previous = page.querySelector('#previous-page');
    const next = page.querySelector('#next-page');
    const error = page.querySelector('#search-error');
    const exportButton = page.querySelector('#export-search');
    let submitted = null;
    let currentPage = 1;
    let result = null;
    let loading = false;
    let exporting = false;

    const render = () => {
        resultBody.replaceChildren();
        if (result) {
            for (const row of result.rows) {
                const element = cloneTemplate(templates, 'row').firstElementChild;
                element.querySelector('.id').textContent = row.id;
                element.querySelector('.date').textContent = shortDate(row.date);
                element.querySelector('.date').title = row.date;
                element.querySelector('.title').textContent = row.title || '';
                element.querySelector('.income').textContent = money(row.income);
                element.querySelector('.expense').textContent = money(row.expense);
                element.querySelector('.category').textContent = row.category || '';
                element.querySelector('.transaction-date').textContent = shortDate(row.transaction_date);
                element.querySelector('.transaction-date').title = row.transaction_date || '';
                element.querySelector('.memo').textContent = row.memo || '';
                resultBody.append(element);
            }
        }
        empty.hidden = !result || result.rows.length > 0;
        empty.textContent = result ? '검색 결과가 없습니다.' : '검색 조건을 입력하고 검색해야 합니다.';
        summary.hidden = !result;
        if (result) {
            const netAmount = BigInt(result.net_amount);
            summaryCount.textContent = `전체 ${money(result.total_count)}건`;
            summaryIncome.textContent = `수입 ${money(result.total_income)}원`;
            summaryExpense.textContent = `지출 ${money(result.total_expense)}원`;
            summaryNet.textContent = `수지차액 ${money(netAmount)}원`;
            summaryNet.classList.toggle('red', netAmount < 0n);
        }
        tagSummary.hidden = !result;
        tagSummaryEmpty.hidden = !result || result.tags.length > 0;
        tagSummaryBody.replaceChildren();
        if (result) {
            for (const tag of result.tags) {
                const row = document.createElement('tr');
                const name = document.createElement('td');
                const button = document.createElement('button');
                button.type = 'button';
                button.textContent = `#${tag.tag}`;
                button.disabled = loading;
                button.onclick = () => {
                    form.elements.namedItem('tag').value = `#${tag.tag}`;
                    runSearch({ ...submitted, tag: tag.tag }, 1);
                };
                name.append(button);
                row.append(name);
                for (const value of [tag.count, tag.income, tag.expense, tag.net]) {
                    const cell = document.createElement('td');
                    cell.className = 'n';
                    cell.textContent = money(value);
                    row.append(cell);
                }
                tagSummaryBody.append(row);
            }
        }
        status.textContent = result ? `${currentPage}페이지 · 현재 ${result.rows.length}건` : '';
        pagination.hidden = !result;
        pageNumber.textContent = result ? `${currentPage}페이지` : '';
        previous.disabled = loading || currentPage === 1;
        next.disabled = loading || !result?.has_more;
        form.querySelector('.go').disabled = loading;
        exportButton.disabled = loading || exporting || !submitted;
        form.querySelector('.go').textContent = loading ? '검색 중...' : '검색하기';
    };
    const runSearch = async (criteria, pageNumberValue) => {
        loading = true;
        error.hidden = true;
        render();
        try {
            result = await requestSearch(criteria, pageNumberValue);
            submitted = criteria;
            currentPage = pageNumberValue;
        } catch (reason) {
            error.textContent = reason.message;
            error.hidden = false;
        } finally {
            loading = false;
            render();
        }
    };

    form.elements.namedItem('dateEnabled').onchange = (event) => {
        form.elements.namedItem('from').disabled = !event.target.checked;
        form.elements.namedItem('to').disabled = !event.target.checked;
    };
    form.onsubmit = (event) => {
        event.preventDefault();
        runSearch(criteriaFromForm(form), 1);
    };
    previous.onclick = () => runSearch(submitted, currentPage - 1);
    next.onclick = () => runSearch(submitted, currentPage + 1);
    exportButton.onclick = async () => {
        if (!submitted || loading || exporting) return;
        exporting = true;
        error.hidden = true;
        render();
        let url;
        let cleanup = () => {};
        try {
            if (!window.ipc?.postMessage) throw Error('CSV 저장 기능을 사용할 수 없습니다.');
            const response = await fetch('/api/ledger/search.csv?' + searchParams(submitted, 1));
            if (!response.ok) {
                const data = await response.json();
                throw Error(data.error || 'CSV를 생성하지 못했습니다.');
            }
            const blob = await response.blob();
            if (!form.isConnected) return;
            url = URL.createObjectURL(blob);
            await new Promise((resolve, reject) => {
                const onReady = () => {
                    const link = document.createElement('a');
                    link.href = url;
                    link.download = 'cashflow-search.csv';
                    link.click();
                };
                const onDone = (event) => {
                    if (event.detail === 'failed') reject(Error('CSV 저장에 실패했습니다.'));
                    else resolve();
                };
                cleanup = () => {
                    window.removeEventListener('cashflow-csv-ready', onReady);
                    window.removeEventListener('cashflow-csv-done', onDone);
                };
                window.addEventListener('cashflow-csv-ready', onReady, { once: true });
                window.addEventListener('cashflow-csv-done', onDone, { once: true });
                try {
                    window.ipc.postMessage('save-search-csv');
                } catch (reason) {
                    cleanup();
                    reject(reason);
                }
            });
        } catch (reason) {
            error.textContent = reason.message;
            error.hidden = false;
        } finally {
            cleanup();
            if (url) URL.revokeObjectURL(url);
            exporting = false;
            render();
        }
    };
    shell('검색', page, version, true);
}
