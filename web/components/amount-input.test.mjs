import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { SourceTextModule, SyntheticModule } from 'node:vm';

test('optional amounts can be cleared and invalid values block submission', async () => {
    const input = {
        value: '', selectionStart: 0,
        setCustomValidity(message) { this.validationMessage = message; },
        setSelectionRange() {},
    };
    const error = {};
    const actions = {};
    const component = {
        querySelector(selector) {
            return {
                '.amount-input-label': {},
                '.amount-input-field': input,
                '.amount-input-actions': actions,
                '.search-error': error,
            }[selector];
        },
        querySelectorAll() { return []; },
    };
    const source = await readFile(new URL('./amount-input.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source);
    await module.link(() => new SyntheticModule(['cloneTemplate'], function () {
        this.setExport('cloneTemplate', () => ({ firstElementChild: component }));
    }));
    await module.evaluate();
    const changes = [];
    const amount = module.namespace.attachAmountInput({}, {}, {
        container: { replaceChildren() {} },
        label: '한도',
        value: '100',
        onChange: (value) => changes.push(value),
    });

    input.value = '';
    input.oninput({ target: input });
    assert.deepEqual(changes, ['']);
    assert.equal(input.validationMessage, '');
    assert.equal(actions.hidden, true);

    input.value = '9223372036854775808';
    input.oninput({ target: input });
    assert.notEqual(input.validationMessage, '');
    assert.deepEqual(changes, ['']);

    amount.setValue('200');
    assert.equal(input.validationMessage, '');
    assert.equal(input.value, '200');

    module.namespace.attachAmountInput({}, {}, {
        container: { replaceChildren() {} },
        label: '한도',
        onChange() {},
        showActions: true,
    });
    assert.equal(actions.hidden, false);
});
