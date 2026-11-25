import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

async function setup(data = {}, { mutate = false } = {}) {
    const document = { activeElement: null };
    let displayed;
    let action;
    let postGate = Promise.resolve();
    let current = true;
    const calls = [];
    const makePage = () => {
        const forms = {};
        for (const id of ['item-add', 'bank-template-add', 'card-company-template-add']) {
            const input = { value: '', focus() { document.activeElement = input; } };
            const button = {};
            const rows = [];
            const section = { rows, querySelector(selector) {
                return selector === 'tbody' ? { append(row) { rows.push(row); } } : {};
            } };
            forms[id] = {
                id, input, button, parentElement: section,
                contains(element) { return element === input || element === button; },
            };
        }
        const counts = Object.fromEntries(
            ['item-template-count', 'bank-template-count', 'card-company-template-count'].map((id) => [id, {}]),
        );
        return { forms, counts, querySelector(selector) {
            const id = selector.split(' ')[0].slice(1);
            return counts[id] || (selector.includes(' ') ? forms[id].input : forms[id]);
        } };
    };
    const context = createContext({
        document,
        confirm: () => true,
        FormData: class { constructor(form) { this.form = form; } get() { return this.form.input.value; } },
    });
    const source = await readFile(new URL('./items.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link(() => new SyntheticModule(['api', 'cloneTemplate', 'loadTemplates', 'runAction', 'shell'], function () {
        this.setExport('api', async (url, options) => {
            if (options?.method === 'POST') {
                const title = JSON.parse(options.body).title;
                calls.push([url, title]);
                await postGate;
                if (mutate) {
                    const key = url === '/api/items' ? 'items' : url === '/api/bank-templates' ? 'banks' : 'cardCompanies';
                    (data[key] ??= []).push({ id: 100, title });
                }
                return {};
            }
            if (options?.method === 'PUT') {
                calls.push([url, JSON.parse(options.body)]);
                return {};
            }
            if (options?.method === 'DELETE') {
                if (mutate) {
                    const [endpoint, id] = url.split('?id=');
                    const key = endpoint === '/api/items' ? 'items' : endpoint === '/api/bank-templates' ? 'banks' : 'cardCompanies';
                    data[key] = data[key].filter((entry) => String(entry.id) !== id);
                }
                return {};
            }
            if (url === '/api/items') return { items: data.items ?? [] };
            return { templates: url === '/api/bank-templates' ? data.banks ?? [] : data.cardCompanies ?? [] };
        });
        this.setExport('cloneTemplate', (templates, name) => {
            if (name !== 'row') return makePage();
            const fields = {
                '.template-title': { dataset: {} },
                '.template-save': { dataset: {} },
                '.template-delete': { dataset: {} },
            };
            return { firstElementChild: { querySelector: (selector) => fields[selector] } };
        });
        this.setExport('loadTemplates', async () => ({}));
        this.setExport('runAction', (fn) => { action = fn(); return action; });
        this.setExport('shell', (title, page) => {
            if (!current) return false;
            if (displayed && Object.values(displayed.forms).some((form) => form.contains(document.activeElement))) {
                document.activeElement = null;
            }
            displayed = page;
            return true;
        });
    }, { context }));
    await module.evaluate();
    await module.namespace.items(1);
    return {
        document, calls,
        get page() { return displayed; },
        get action() { return action; },
        set postGate(value) { postGate = value; },
        set current(value) { current = value; },
    };
}

test('summary counts refresh after adding and deleting templates', async () => {
    const app = await setup({
        items: [{ id: 1, title: '품목' }, { id: 2, title: '품목2' }],
        banks: [{ id: 3, title: '은행' }],
        cardCompanies: [],
    }, { mutate: true });
    const summary = () => Object.values(app.page.counts).map((count) => count.textContent);
    assert.deepEqual(summary(), ['품목: 2건', '금융기관: 1건', '카드사: 0건']);

    const form = app.page.forms['card-company-template-add'];
    form.input.value = '카드사';
    form.onsubmit({ preventDefault() {} });
    await app.action;
    assert.deepEqual(summary(), ['품목: 2건', '금융기관: 1건', '카드사: 1건']);

    const row = app.page.forms['item-add'].parentElement.rows[0];
    row.querySelector('.template-delete').onclick();
    await app.action;
    assert.deepEqual(summary(), ['품목: 1건', '금융기관: 1건', '카드사: 1건']);
});

test('adding a template returns focus to its cleared input', async () => {
    const app = await setup();
    for (const [id, endpoint] of [
        ['item-add', '/api/items'],
        ['bank-template-add', '/api/bank-templates'],
        ['card-company-template-add', '/api/card-company-templates'],
    ]) {
        const form = app.page.forms[id];
        form.input.value = '새 템플릿';
        form.input.focus();
        form.onsubmit({ preventDefault() {} });
        await app.action;
        assert.deepEqual(app.calls.at(-1), [endpoint, '새 템플릿']);
        assert.equal(app.document.activeElement, app.page.forms[id].input);
        assert.equal(app.page.forms[id].input.value, '');
    }
});

test('adding a template does not steal focus after the user moves or navigates', async () => {
    const app = await setup();
    let finish;
    app.postGate = new Promise((resolve) => { finish = resolve; });
    const form = app.page.forms['item-add'];
    form.input.focus();
    form.onsubmit({ preventDefault() {} });
    const other = {};
    app.document.activeElement = other;
    finish();
    await app.action;
    assert.equal(app.document.activeElement, other);

    app.page.forms['item-add'].input.focus();
    app.page.forms['item-add'].onsubmit({ preventDefault() {} });
    app.current = false;
    await app.action;
    assert.equal(app.document.activeElement, app.page.forms['item-add'].input);
});

test('saving a financial institution sends its id in the query', async () => {
    const app = await setup({ banks: [{ id: 7, title: '기존' }] });
    const row = app.page.forms['bank-template-add'].parentElement.rows[0];
    row.querySelector('.template-title').value = '변경';
    row.querySelector('.template-save').onclick();
    await app.action;
    assert.equal(app.calls.at(-1)[0], '/api/bank-templates?id=7');
    assert.equal(app.calls.at(-1)[1].title, '변경');
});

test('saving a card company sends its id and title', async () => {
    const app = await setup({ cardCompanies: [{ id: 8, title: '기존' }] });
    const row = app.page.forms['card-company-template-add'].parentElement.rows[0];
    row.querySelector('.template-title').value = '변경';
    row.querySelector('.template-save').onclick();
    await app.action;
    assert.equal(app.calls.at(-1)[0], '/api/card-company-templates?id=8');
    assert.equal(app.calls.at(-1)[1].title, '변경');
});
