import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { SourceTextModule, SyntheticModule } from 'node:vm';

test('required category rejects missing values and focuses the picker', async () => {
    const source = await readFile(new URL('./category-picker.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source);
    await module.link((specifier) => new SyntheticModule(
        specifier === '../lib.js' ? ['cloneTemplate'] : ['createModal'],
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
        assert.throws(() => requireCategory(form), /계정과목을 선택/);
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
        '#category-picker-title': {},
        '.category-picker-heading': heading,
    };
    const picker = { querySelector: (selector) => elements[selector] };
    let opens = 0;
    let modal;
    const source = await readFile(new URL('./category-picker.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source);
    await module.link((specifier) => new SyntheticModule(
        specifier === '../lib.js' ? ['cloneTemplate'] : ['createModal'],
        function () {
            if (specifier === '../lib.js') this.setExport('cloneTemplate', () => ({ firstElementChild: picker }));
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
        assert.equal(opens, 1);
        modal.close();
        assert.equal(opens, 1);
        keydown({ key: 'Tab', shiftKey: true });
        trigger.focus();
        assert.equal(opens, 2);
        modal.close();
        keydown({ key: 'Tab', defaultPrevented: true });
        trigger.focus();
        assert.equal(opens, 2);
        keydown({ key: 'Tab' });
        await new Promise((resolve) => setTimeout(resolve, 5));
        trigger.focus();
        assert.equal(opens, 2);
    } finally {
        globalThis.document = previousDocument;
    }
});

test('dynamic selectable categories update the available picker groups and options', async () => {
    let expenseOnly = false;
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
        '.category-picker-back': {},
        '#category-picker-title': {},
        '.category-picker-heading': heading,
    };
    const picker = { querySelector: (selector) => elements[selector] };
    const categories = [
        { code: '01', group: '수입', name: '급여' },
        { code: '11', group: '지출', name: '식비' },
    ];
    const source = await readFile(new URL('./category-picker.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source);
    await module.link((specifier) => new SyntheticModule(
        specifier === '../lib.js' ? ['cloneTemplate'] : ['createModal'],
        function () {
            if (specifier === '../lib.js') {
                this.setExport('cloneTemplate', (_templates, name) => ({
                    firstElementChild: name === 'category-picker'
                        ? picker
                        : (() => {
                            const children = { span: {}, strong: {} };
                            return { querySelector: (selector) => children[selector], focus() {} };
                        })(),
                }));
            } else {
                this.setExport('createModal', () => ({
                    element: { hidden: true },
                    dialog: {},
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
    module.namespace.attachCategoryPicker(page, {}, {}, categories, '', () => {}, {
        isSelectable: (category) => !expenseOnly || category.code[0] !== '0',
    });

    trigger.onclick();
    assert.deepEqual(options.children.map((button) => button.querySelector('span').textContent), ['0', '1']);
    expenseOnly = true;
    trigger.onclick();
    assert.deepEqual(options.children.map((button) => button.querySelector('span').textContent), ['1']);
    options.children[0].onclick();
    assert.deepEqual(options.children.map((button) => button.querySelector('span').textContent), ['11']);
});
