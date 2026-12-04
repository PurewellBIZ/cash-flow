import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

test('CSV export uses the last successful search and handles cancel and errors', async () => {
    const node = () => ({
        value: '', checked: false, disabled: false, hidden: false, isConnected: true,
        textContent: '', classList: { toggle() {} }, append() {}, replaceChildren() {},
    });
    const fields = Object.fromEntries(['dateEnabled', 'from', 'to', 'title', 'codes', 'memo',
        'sort', 'direction', 'type', 'comparison', 'amount'].map((name) => [name, node()]));
    const controls = new Map();
    const form = {
        isConnected: true, elements: { namedItem: (name) => fields[name] },
        querySelector(selector) {
            if (!controls.has(selector)) controls.set(selector, node());
            return controls.get(selector);
        },
    };
    const nodes = new Map([['.search-form', form]]);
    const page = {
        querySelector(selector) {
            if (!nodes.has(selector)) nodes.set(selector, node());
            return nodes.get(selector);
        },
    };
    const listeners = new Map();
    let downloadClicked = false;
    let posted;
    let fetchUrl;
    let fail = false;
    const window = {
        ipc: { postMessage(value) { posted = value; } },
        addEventListener(name, callback) { listeners.set(name, callback); },
        removeEventListener(name) { listeners.delete(name); },
    };
    class Params extends URLSearchParams {}
    Params.createObjectURL = () => 'blob:test';
    Params.revokeObjectURL = () => {};
    const context = createContext({
        URLSearchParams: Params, URL: Params, window,
        document: { createElement: () => ({ click() { downloadClicked = true; } }) },
        FormData: class {
            get(name) { return name === 'dateEnabled' ? (fields[name].checked ? 'on' : null) : fields[name].value; }
        },
        fetch: async (url) => {
            fetchUrl = url;
            return fail ? { ok: false, json: async () => ({ error: '생성 실패' }) }
                : { ok: true, blob: async () => ({}) };
        },
    });
    const source = await readFile(new URL('./search.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    const deps = {
        '../lib.js': {
            api: async (url) => url === '/api/categories' ? [] : {
                rows: [], total_count: 0, total_income: '0', total_expense: '0', net_amount: '0', has_more: false,
            },
            cloneTemplate: () => page, loadTemplates: async () => ({}), money: String, shell() {}, shortDate: String,
        },
        '../components/amount-input.js': { attachAmountInput() {} },
        '../components/category-picker.js': { attachCategoryPicker() {} },
    };
    await module.link((specifier) => new SyntheticModule(Object.keys(deps[specifier]), function () {
        for (const [name, value] of Object.entries(deps[specifier])) this.setExport(name, value);
    }, { context }));
    await module.evaluate();
    nodes.set('#export-search', { ...node(), disabled: true });
    await module.namespace.search(1);
    const button = nodes.get('#export-search');
    assert.equal(button.disabled, true);
    fields.title.value = '실행한 검색';
    form.onsubmit({ preventDefault() {} });
    await new Promise(setImmediate);
    assert.equal(button.disabled, false);
    fields.title.value = '수정만 한 검색';
    const exporting = button.onclick();
    await new Promise(setImmediate);
    assert.match(fetchUrl, /title=%EC%8B%A4%ED%96%89%ED%95%9C/);
    assert.equal(posted, 'save-search-csv');
    assert.equal(button.disabled, true);
    listeners.get('cashflow-csv-done')({ detail: 'cancelled' });
    await exporting;
    assert.equal(downloadClicked, false);
    assert.equal(button.disabled, false);
    const saved = button.onclick();
    await new Promise(setImmediate);
    listeners.get('cashflow-csv-ready')();
    assert.equal(downloadClicked, true);
    listeners.get('cashflow-csv-done')({ detail: 'saved' });
    await saved;
    assert.equal(button.disabled, false);
    const failed = button.onclick();
    await new Promise(setImmediate);
    listeners.get('cashflow-csv-done')({ detail: 'failed' });
    await failed;
    assert.equal(nodes.get('#search-error').textContent, 'CSV 저장에 실패했습니다.');
    fail = true;
    await button.onclick();
    assert.equal(nodes.get('#search-error').textContent, '생성 실패');
    assert.equal(nodes.get('#search-error').hidden, false);
});
