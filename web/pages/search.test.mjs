import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

test('CSV export uses the last successful search and handles cancel and errors', async () => {
    const node = () => ({
        children: [],
        value: '', checked: false, disabled: false, hidden: false, isConnected: true,
        textContent: '', classList: { toggle() {} },
        append(...children) { this.children.push(...children); },
        replaceChildren(...children) { this.children = children; },
    });
    const fields = Object.fromEntries(['dateEnabled', 'from', 'to', 'title', 'codes', 'memo',
        'tag', 'sort', 'direction', 'type', 'comparison', 'amount'].map((name) => [name, node()]));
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
    let searchUrl;
    let fail = false;
    let shortcutsEnabled = false;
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
        document: { createElement: () => ({ ...node(), click() { downloadClicked = true; } }) },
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
            api: async (url) => {
                if (url === '/api/categories') return [];
                searchUrl = url;
                return {
                    rows: [], total_count: 1, total_income: '9007199254740993', total_expense: '1', net_amount: '9007199254740992', has_more: false,
                    tags: [{ tag: '여행', count: 1, income: '9007199254740993', expense: '1', net: '9007199254740992' }],
                };
            },
            cloneTemplate: () => page, loadTemplates: async () => ({}), money: String,
            shell(_title, _body, _version, shortcuts) { shortcutsEnabled = shortcuts; }, shortDate: String,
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
    assert.equal(shortcutsEnabled, true);
    assert.equal(nodes.get('#amount-input .amount-input-field').title,
        '금액을 입력한 경우에만 적용하며, 실제 수입 또는 지출이 있는 내역을 검색합니다.');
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
    const tagRow = nodes.get('#tag-summary-body').children[0];
    assert.equal(tagRow.children[1].textContent, '1');
    assert.equal(tagRow.children[2].textContent, '9007199254740993');
    tagRow.children[0].children[0].onclick();
    await new Promise(setImmediate);
    assert.equal(fields.tag.value, '#여행');
    assert.equal(new URLSearchParams(searchUrl.split('?')[1]).get('tag'), '여행');
    fail = false;
    const taggedExport = button.onclick();
    await new Promise(setImmediate);
    assert.equal(new URLSearchParams(fetchUrl.split('?')[1]).get('tag'), '여행');
    listeners.get('cashflow-csv-done')({ detail: 'cancelled' });
    await taggedExport;
});
