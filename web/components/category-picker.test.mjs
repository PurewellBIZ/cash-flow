import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { SourceTextModule, SyntheticModule } from 'node:vm';

test('required category rejects missing values and focuses the picker', async () => {
    const source = await readFile(new URL('./category-picker.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source);
    await module.link((specifier) => new SyntheticModule(
        specifier === '../lib.js' ? ['cloneTemplate', 'api', 'runAction'] : ['createModal'],
        function () {},
    ));
    await module.evaluate();
    const { requireCategory } = module.namespace;
    const input = { value: '' };
    let focused = 0;
    const form = {
        elements: { namedItem: () => input },
        querySelector: () => ({ focus: () => { focused++; } }),
    };
    for (const value of ['', '  ']) {
        input.value = value;
        assert.throws(() => requireCategory(form), /소분류를 선택/);
    }
    assert.equal(focused, 2);
    input.value = '11';
    assert.equal(requireCategory(form), '11');
    assert.equal(focused, 2);
});

test('tab focus opens the picker once without reopening on focus restoration', async () => {
    let keydown;
    let focus;
    const form = { addEventListener(type, handler) { if (type === 'keydown') keydown = handler; } };
    const trigger = {
        form,
        addEventListener(type, handler) { if (type === 'focus') focus = handler; },
        focus() { focus(); },
    };
    const input = { value: '' };
    const options = { replaceChildren() {}, append() {} };
    const heading = { querySelector: () => ({}) };
    const elements = {
        '.category-picker-options': options,
        '.category-picker-back': {},
        '.category-picker-add': { setAttribute() {}, focus() {} },
        '.category-picker-add-form': {
            hidden: true,
            elements: { namedItem: () => ({ value: '', focus() {} }) },
            querySelector: () => ({ onclick: null }),
        },
        '#category-picker-title': { textContent: '' },
        '.category-picker-heading': heading,
    };
    const picker = { querySelector: (selector) => elements[selector] };
    let opens = 0;
    let modal;
    const source = await readFile(new URL('./category-picker.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source);
    await module.link((specifier) => new SyntheticModule(
        specifier === '../lib.js' ? ['cloneTemplate', 'api', 'runAction'] : ['createModal'],
        function () {
            if (specifier === '../lib.js') {
                this.setExport('cloneTemplate', () => ({ firstElementChild: picker }));
                this.setExport('api', async () => ({ groups: [] }));
                this.setExport('runAction', (action) => action());
            }
            else this.setExport('createModal', () => {
                modal = {
                    element: { hidden: true },
                    dialog: {},
                    open() { this.element.hidden = false; opens++; },
                    close() { this.element.hidden = true; trigger.focus(); },
                };
                return modal;
            });
        },
    ));
    await module.evaluate();
    const page = {
        querySelector: (selector) => selector === '#category-picker-trigger' ? trigger : input,
        append() {},
    };
    const previousDocument = globalThis.document;
    globalThis.document = { createElement: () => ({}) };
    try {
        module.namespace.attachCategoryPicker(page, {}, {}, [], '', () => {}, { openOnTab: true });
        trigger.focus();
        assert.equal(opens, 0);
        keydown({ key: 'Tab' });
        trigger.focus();
        await new Promise((resolve) => setTimeout(resolve, 0));
        assert.equal(opens, 1);
        modal.close();
        assert.equal(opens, 1);
        keydown({ key: 'Tab', shiftKey: true });
        trigger.focus();
        await new Promise((resolve) => setTimeout(resolve, 0));
        assert.equal(opens, 2);
        modal.close();
        keydown({ key: 'Tab', defaultPrevented: true });
        trigger.focus();
        assert.equal(opens, 2);
        keydown({ key: 'Tab' });
        await new Promise((resolve) => setTimeout(resolve, 5));
        trigger.focus();
        await new Promise((resolve) => setTimeout(resolve, 0));
        assert.equal(opens, 2);
    } finally {
        globalThis.document = previousDocument;
    }
});

test('dynamic selectable categories update the available picker groups and options', async () => {
    let expenseOnly = false;
    let focused;
    const trigger = { addEventListener() {} };
    const input = { value: '' };
    const options = {
        children: [],
        replaceChildren() { this.children = []; },
        append(button) { this.children.push(button); },
    };
    const heading = { querySelector: () => ({}) };
    const elements = {
        '.category-picker-options': options,
        '.category-picker-back': { onclick: null },
        '.category-picker-add': { setAttribute() {}, focus() { focused = this; }, click() { this.onclick?.(); } },
        '.category-picker-add-form': {
            hidden: true,
            elements: {
                namedItem() {
                    return this.name;
                },
                name: { value: '', focusCount: 0, focus() { focused = this; this.focusCount++; }, closest() { return this; } },
            },
            querySelector(selector) {
                return this[selector] ||= {};
            },
            '.category-picker-add-code': { textContent: '' },
            '.category-picker-add-code-label': {},
            '.category-picker-add-name-label': {},
            '.category-picker-add-submit': {},
        },
        '#category-picker-title': {},
        '.category-picker-heading': heading,
    };
    const picker = { querySelector: (selector) => elements[selector] };
    const categories = [
        { code: '01', group: '수입', name: '급여' },
        { code: '11', group: '지출', name: '식비' },
    ];
    const requests = [];
    const serverGroups = [
        { code: '0', name: '수입', categories: [{ code: '01', name: '급여' }] },
        { code: '1', name: '지출', categories: [{ code: '11', name: '식비' }] },
    ];
    let dialog;
    const source = await readFile(new URL('./category-picker.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source);
    await module.link((specifier) => new SyntheticModule(
        specifier === '../lib.js' ? ['cloneTemplate', 'api', 'runAction'] : ['createModal'],
        function () {
            if (specifier === '../lib.js') {
                this.setExport('cloneTemplate', (_templates, name) => ({
                    firstElementChild: name === 'category-picker'
                        ? picker
                        : (() => {
                            const children = { span: {}, strong: {} };
                            return { querySelector: (selector) => children[selector], focus() { focused = this; } };
                        })(),
                }));
                this.setExport('api', async (_url, request) => {
                    if (request?.method !== 'POST') return { groups: serverGroups };
                    const body = JSON.parse(request.body);
                    requests.push(body);
                    if (body.kind === 'group') {
                        serverGroups.push({ code: body.code, name: body.name, categories: [] });
                    } else {
                        serverGroups.find((group) => group.code === body.group_code)
                            .categories.push({ code: body.code, name: body.name });
                    }
                    return {};
                });
                this.setExport('runAction', (action) => action());
            } else {
                dialog = {};
                this.setExport('createModal', () => ({
                    element: { hidden: true },
                    dialog,
                    open() { this.element.hidden = false; },
                    close() { this.element.hidden = true; },
                }));
            }
        },
    ));
    await module.evaluate();
    const page = {
        querySelector: (selector) => selector === '#category-picker-trigger' ? trigger : input,
        append() {},
    };
    const categoryPicker = module.namespace.attachCategoryPicker(page, {}, {}, categories, '', () => {}, {
        isSelectable: (category) => !expenseOnly || category.code[0] !== '0',
    });

    await trigger.onclick();
    assert.deepEqual(options.children.map((button) => button.querySelector('span').textContent), ['0', '1']);
    expenseOnly = true;
    await trigger.onclick();
    assert.deepEqual(options.children.map((button) => button.querySelector('span').textContent), ['1']);
    options.children[0].onclick();
    assert.equal(elements['#category-picker-title'].textContent, '소분류 선택: 지출 (1)');
    assert.deepEqual(options.children.map((button) => button.querySelector('span').textContent), ['11']);

    let returned = false;
    dialog.onkeydown({ key: 'Backspace', target: focused, preventDefault() { returned = true; } });
    assert.equal(returned, true);
    assert.equal(elements['#category-picker-title'].textContent, '대분류 선택');
    const previousDocument = globalThis.document;
    globalThis.document = { createElement: () => ({}) };
    try {
        let prevented = false;
        dialog.onkeydown({ key: '+', code: 'Equal', target: {}, preventDefault() { prevented = true; } });
        assert.equal(prevented, true);
        assert.equal(elements['.category-picker-add-form'].hidden, false);
        assert.equal(elements['.category-picker-add-form']['.category-picker-add-code'].textContent, '2');
        assert.equal(elements['.category-picker-add-form'].elements.name.focusCount, 1);
        elements['.category-picker-add-form'].elements.name.value = '기타';
        elements['.category-picker-add-form'].onsubmit({ preventDefault() {} });
        await new Promise((resolve) => setTimeout(resolve, 0));
        assert.deepEqual(requests[0], { kind: 'group', code: '2', name: '기타' });
        assert.equal(options.children[0].textContent, '선택할 수 있는 소분류가 없습니다.');
        assert.equal(elements['.category-picker-add-form'].hidden, false);
        assert.equal(elements['.category-picker-add-form']['.category-picker-add-code'].textContent, '20');
        assert.equal(elements['.category-picker-add-form'].elements.name.focusCount, 2);
        assert.equal(focused, elements['.category-picker-add-form'].elements.name);
        const name = elements['.category-picker-add-form'].elements.name;
        const backspace = (extra = {}) => {
            prevented = false;
            dialog.onkeydown({ key: 'Backspace', target: name, preventDefault() { prevented = true; }, ...extra });
            return prevented;
        };
        name.value = '기타 지출';
        assert.equal(backspace(), false);
        assert.equal(name.value, '기타 지출');
        name.value = '';
        assert.equal(backspace({ isComposing: true }), false);
        assert.equal(backspace({ keyCode: 229 }), false);
        assert.equal(backspace({ ctrlKey: true }), false);
        assert.equal(backspace(), false);
        assert.equal(elements['#category-picker-title'].textContent, '소분류 선택: 기타 (2)');
        assert.equal(backspace({ target: elements['.category-picker-add'] }), true);
        assert.equal(elements['#category-picker-title'].textContent, '소분류 선택: 기타 (2)');
        elements['.category-picker-add-form']['.category-picker-add-cancel'].onclick();
        assert.equal(backspace({ target: focused }), true);
        assert.equal(elements['#category-picker-title'].textContent, '대분류 선택');
        assert.equal(elements['.category-picker-add-form'].hidden, true);
        options.children[1].onclick();
        assert.equal(elements['.category-picker-add-form'].hidden, false);
        assert.equal(focused, name);
        name.value = '기타 지출';
        elements['.category-picker-add-form'].onsubmit({ preventDefault() {} });
        await new Promise((resolve) => setTimeout(resolve, 0));
        assert.deepEqual(requests[1], { kind: 'category', group_code: '2', code: '20', name: '기타 지출' });
        assert.deepEqual(options.children.map((button) => button.querySelector('span').textContent), ['20']);
        elements['.category-picker-back'].onclick();
        assert.deepEqual(options.children.map((button) => button.querySelector('span').textContent), ['1', '2']);
        serverGroups.push({ code: '3', name: '다른 화면에서 추가', categories: [] });
        await trigger.onclick();
        assert.deepEqual(options.children.map((button) => button.querySelector('span').textContent), ['1', '2', '3']);
        options.children[2].onclick();
        assert.equal(elements['.category-picker-add-form'].hidden, false);
        assert.equal(elements['.category-picker-add-form']['.category-picker-add-code'].textContent, '30');
        assert.equal(focused, name);
        elements['.category-picker-add-form']['.category-picker-add-cancel'].onclick();
        assert.equal(focused, elements['.category-picker-add']);
        prevented = false;
        dialog.onkeydown({ key: '+', code: 'NumpadAdd', target: focused, preventDefault() { prevented = true; } });
        assert.equal(prevented, true);
        assert.equal(elements['.category-picker-add-form']['.category-picker-add-code'].textContent, '30');
        assert.equal(focused, elements['.category-picker-add-form'].elements.name);
        elements['.category-picker-add-form']['.category-picker-add-cancel'].onclick();
        assert.equal(focused, elements['.category-picker-add']);
        assert.equal(backspace({ target: focused }), true);
        assert.equal(elements['#category-picker-title'].textContent, '대분류 선택');
        options.children[0].onclick();
        elements['.category-picker-add'].onclick();
        assert.equal(elements['.category-picker-add-form']['.category-picker-add-code'].textContent, '12');
        assert.equal(elements['.category-picker-add-form'].elements.name.focusCount, 6);
        await categoryPicker.open('3');
        assert.equal(elements['.category-picker-add-form'].hidden, false);
        assert.equal(elements['.category-picker-add-form']['.category-picker-add-code'].textContent, '30');
        assert.equal(focused, name);
    } finally {
        globalThis.document = previousDocument;
    }
});
