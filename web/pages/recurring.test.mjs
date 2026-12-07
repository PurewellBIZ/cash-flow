import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

test('recurring rules remain usable after the template is rendered', async () => {
    class Element {
        constructor() {
            this.value = '';
            this.textContent = '';
            this.children = [];
            this.dataset = {};
            this.firstChild = { textContent: '' };
        }
        append(...children) { this.children.push(...children); }
        replaceChildren(...children) { this.children = children; }
        querySelectorAll(selector) { return selector === 'tr' ? this.children : []; }
        reportValidity() { return true; }
    }
    const makeFields = (selectors) => {
        const fields = new Map(selectors.map((selector) => [selector, new Element()]));
        return { fields, dataset: {}, querySelector: (selector) => fields.get(selector) ?? null };
    };
    const names = ['target_type', 'target_id', 'category_code', 'execution_day', 'frequency',
        'execution_type', 'execution_week', 'execution_weekday', 'business_day_adjustment', 'anchor_date', 'anchor_month',
        'end_month', 'sync_ledger', 'active', 'memo'];
    const inputs = new Map(names.map((name) => [name, new Element()]));
    const formFields = makeFields(['.recurring-type-field', '.recurring-day-field',
        '.recurring-weekday-fields', '.recurring-week-ordinal-field', '.recurring-anchor-date-field',
        '.recurring-form-title', '.go', '.recurring-cancel', '.recurring-delete', '.amount-input-field']);
    const form = {
        ...formFields,
        elements: { namedItem: (name) => inputs.get(name) },
        reset() {
            for (const input of inputs.values()) {
                input.value = '';
                input.checked = false;
            }
            inputs.get('target_type').value = 'ledger';
            inputs.get('business_day_adjustment').value = 'none';
        },
    };
    const root = makeFields(['.recurring-month', '.recurring-application-table tbody',
        '.recurring-rules-table tbody', '.recurring-error', '.recurring-form-error',
        '.recurring-target-id-label', '.recurring-sync-ledger', '.recurring-target-filter',
        '.recurring-active-filter', '.recurring-rules-empty', '.recurring-selected-count',
        '.recurring-income', '.recurring-expense', '.recurring-apply', '.recurring-skip',
        '.recurring-application-empty', '.recurring-prev', '.recurring-next', '.recurring-query',
        '.recurring-cancel', '.recurring-delete']);
    root.fields.set('.recurring-form', form);
    let rendered = false;
    const page = { querySelector: (selector) => !rendered && selector === '.recurring-page' ? root : null };
    const item = { value: '' };
    const data = { choices: { items: [], categories: [], accounts: [], cards: [] }, rules: [] };
    const errors = [];
    const writes = [];
    let action;
    let failSave = true;
    let shortcutsEnabled = false;
    const context = createContext({
        document: { createElement: () => new Element() },
        confirm: () => true,
        Date: class extends Date {
            constructor(...args) { super(...(args.length ? args : [2026, 9, 30])); }
        },
    });
    const source = await readFile(new URL('./recurring.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link((specifier) => {
        let exports;
        if (specifier === '../lib.js') {
            exports = {
                api: async (url, options) => {
                    if (options) {
                        if (failSave) throw Error('저장 실패');
                        const body = JSON.parse(options.body);
                        writes.push({ url, method: options.method, body });
                        if (url === '/api/recurring/apply') {
                            data.rules[0].occurrences[0].status = 'applied';
                            data.rules[0].occurrences[0].scheduled_date = body.items[0].date;
                            return {};
                        }
                        data.rules = [{
                            ...body, id: 1, target_name: '가계부', category_name: '급여',
                            latest_applied_month: null, has_history: false,
                            occurrences: [{ occurrence_date: '2026-11-01', scheduled_date: '2026-10-30', status: 'pending' }],
                        }];
                    }
                    return data;
                },
                attachEnterNavigation() {},
                cloneTemplate: (_, id) => {
                    if (!id) return page;
                    const row = makeFields(id === 'rule-row'
                        ? ['.recurring-rule-active', '.recurring-rule-frequency', '.recurring-rule-day',
                            '.recurring-rule-target', '.recurring-rule-title', '.recurring-rule-category',
                            '.recurring-rule-amount', '.recurring-rule-latest', '.recurring-edit', '.recurring-remove']
                        : ['.recurring-select', '.recurring-date', '.recurring-amount', '.recurring-memo',
                            '.recurring-target', '.recurring-kind', '.recurring-title', '.recurring-category',
                            '.recurring-status']);
                    return { firstElementChild: row };
                },
                loadTemplates: async () => ({}),
                money: (value) => BigInt(value).toLocaleString('ko-KR'),
                runAction: (fn) => {
                    action = fn().catch((error) => { errors.push(error.message); });
                    return action;
                },
                shell: (_title, _body, _version, shortcuts) => {
                    shortcutsEnabled = shortcuts;
                    rendered = true;
                },
            };
        } else if (specifier.endsWith('amount-input.js')) {
            exports = { attachAmountInput: () => ({
                setValue: (value) => { formFields.fields.get('.amount-input-field').value = value; },
                setLabel() {},
            }) };
        } else if (specifier.endsWith('category-picker.js')) {
            exports = {
                attachCategoryPicker: () => ({ setValue: (value) => { inputs.get('category_code').value = value; } }),
                requireCategory: () => inputs.get('category_code').value,
            };
        } else if (specifier.endsWith('item-autocomplete.js')) {
            exports = { attachItemAutocomplete: () => ({
                input: item, setValue: (value) => { item.value = value; }, setTemplates() {},
            }) };
        } else {
            exports = { shiftMonth: () => '2026-01' };
        }
        return new SyntheticModule(Object.keys(exports), function () {
            for (const [name, value] of Object.entries(exports)) this.setExport(name, value);
        }, { context });
    });
    await module.evaluate();
    await module.namespace.recurring(1);
    assert.equal(shortcutsEnabled, true);

    item.value = '월급';
    inputs.get('category_code').value = '01';
    inputs.get('memo').value = '#월급';
    inputs.get('business_day_adjustment').value = 'previous';
    formFields.fields.get('.amount-input-field').value = '1000';
    form.onsubmit({ preventDefault() {} });
    await action;
    assert.deepEqual(errors, ['저장 실패']);
    assert.equal(item.value, '월급');
    assert.equal(inputs.get('memo').value, '#월급');

    failSave = false;
    form.onsubmit({ preventDefault() {} });
    await action;
    assert.deepEqual(errors, ['저장 실패']);
    assert.equal(writes.length, 1);
    assert.equal(writes[0].method, 'POST');
    assert.equal(writes[0].body.memo, '#월급');
    assert.equal(writes[0].body.business_day_adjustment, 'previous');
    assert.equal(item.value, '');
    assert.equal(root.fields.get('.recurring-rules-empty').hidden, true);
    assert.equal(root.fields.get('.recurring-rules-table tbody').children.length, 1);
    assert.equal(root.fields.get('.recurring-application-empty').hidden, true);
    assert.equal(root.fields.get('.recurring-income').textContent, '예상 수입 1,000원');
    let application = root.fields.get('.recurring-application-table tbody').children[0];
    assert.equal(application.querySelector('.recurring-select').checked, true);
    assert.equal(application.querySelector('.recurring-date').value, '2026-10-30');
    assert.equal(application.querySelector('.recurring-date').title, '기준일: 2026-11-01');

    root.fields.get('.recurring-target-filter').value = 'card';
    root.fields.get('.recurring-target-filter').onchange();
    assert.equal(root.fields.get('.recurring-rules-empty').hidden, false);
    root.fields.get('.recurring-target-filter').value = '';
    root.fields.get('.recurring-target-filter').onchange();
    root.fields.get('.recurring-rules-table tbody').children[0].querySelector('.recurring-edit').onclick();
    assert.equal(inputs.get('business_day_adjustment').value, 'previous');
    inputs.get('memo').value = '#수정';
    form.onsubmit({ preventDefault() {} });
    await action;
    assert.equal(writes[1].method, 'PUT');
    assert.equal(writes[1].body.memo, '#수정');
    assert.deepEqual(errors, ['저장 실패']);

    application = root.fields.get('.recurring-application-table tbody').children[0];
    application.querySelector('.recurring-date').value = '2026-10-29';
    root.fields.get('.recurring-apply').onclick();
    await action;
    assert.equal(writes[2].body.items[0].occurrence_date, '2026-11-01');
    assert.equal(writes[2].body.items[0].date, '2026-10-29');
    assert.equal(root.fields.get('.recurring-application-table tbody').children[0]
        .querySelector('.recurring-status').textContent, '반영됨');

    root.fields.get('.recurring-query').onclick();
    await action;
    assert.deepEqual(errors, ['저장 실패']);
});
