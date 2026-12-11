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
        const classes = new Set();
        return {
            fields, dataset: {},
            classList: {
                toggle: (name, enabled) => enabled ? classes.add(name) : classes.delete(name),
                contains: (name) => classes.has(name),
            },
            querySelector: (selector) => fields.get(selector) ?? null,
        };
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
        '.recurring-applications', '.recurring-management', '.recurring-manage', '.recurring-return',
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
    let heading;
    const navigation = [];
    const context = createContext({
        document: { createElement: () => new Element() },
        window: { go: (...args) => navigation.push(args) },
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
                shell: (title, _body, _version, shortcuts) => {
                    heading = title;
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
    assert.equal(heading, '고정 거래');
    assert.equal(root.fields.get('.recurring-applications').hidden, false);
    assert.equal(root.fields.get('.recurring-management').hidden, true);
    root.fields.get('.recurring-manage').onclick();
    assert.deepEqual(navigation.pop(), ['recurring-manage', '', '2026-10']);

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
    assert.equal(application.classList.contains('disabled'), false);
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
    assert.equal(root.fields.get('.recurring-application-table tbody').children[0]
        .classList.contains('disabled'), true);

    root.fields.get('.recurring-query').onclick();
    await action;
    assert.deepEqual(errors, ['저장 실패']);

    const makeRule = (id, active, target_name, title, scheduledDate) => ({
        id, active, target_name, title,
        frequency: 'monthly', execution_type: 'day', execution_day: 1,
        category_code: '01', category_name: '급여', amount: '1000',
        latest_applied_month: null, has_history: false,
        occurrences: [{
            occurrence_date: scheduledDate, scheduled_date: scheduledDate, status: 'pending',
        }],
    });
    data.rules = [
        makeRule(1, false, '가계부', '가', '2026-10-03'),
        makeRule(2, true, '통장', '가', '2026-10-01'),
        makeRule(3, true, '가계부', '다', '2026-10-01'),
        makeRule(4, true, '가계부', '가', '2026-10-01'),
    ];
    data.rules[0].occurrences[0].status = 'inactive';
    data.rules[1].occurrences[0].status = 'skipped';
    root.fields.get('.recurring-query').onclick();
    await action;
    const applicationTargets = root.fields.get('.recurring-application-table tbody').children
        .map((row) => `${row.querySelector('.recurring-target').textContent}:${row.querySelector('.recurring-title').textContent}`);
    assert.deepEqual(applicationTargets, ['가계부:가', '가계부:다', '통장:가', '가계부:가']);
    assert.deepEqual(root.fields.get('.recurring-application-table tbody').children
        .map((row) => row.classList.contains('disabled')), [false, false, false, false]);
    const ruleRows = root.fields.get('.recurring-rules-table tbody').children;
    assert.deepEqual(ruleRows.map((row) => row.classList.contains('disabled')), [false, false, false, true]);
    ruleRows[3].querySelector('.recurring-edit').onclick();
    assert.equal(inputs.get('active').checked, false);
    assert.equal(item.value, '가');
    assert.deepEqual(ruleRows.map((row) => [
        row.querySelector('.recurring-rule-active').textContent,
        row.querySelector('.recurring-rule-target').textContent,
        row.querySelector('.recurring-rule-title').textContent,
    ]), [
        ['사용중', '가계부', '가'],
        ['사용중', '가계부', '다'],
        ['사용중', '통장', '가'],
        ['중지', '가계부', '가'],
    ]);

    root.fields.get('.recurring-month').value = '2026-09';
    root.fields.get('.recurring-month').onchange();
    await action;
    root.fields.get('.recurring-manage').onclick();
    assert.deepEqual(navigation.pop(), ['recurring-manage', '', '2026-09']);

    rendered = false;
    await module.namespace.recurring(2, '2026-09', true);
    assert.equal(heading, '고정 거래 관리');
    assert.equal(shortcutsEnabled, false);
    assert.equal(root.fields.get('.recurring-applications').hidden, true);
    assert.equal(root.fields.get('.recurring-management').hidden, false);
    assert.equal(root.fields.get('.recurring-month').value, '2026-09');
    assert.equal(inputs.get('anchor_month').value, '2026-09');
    root.fields.get('.recurring-return').onclick();
    assert.deepEqual(navigation.pop(), ['recurring', '', '2026-09']);
});
