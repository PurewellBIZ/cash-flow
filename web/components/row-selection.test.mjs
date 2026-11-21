import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { SourceTextModule, SyntheticModule } from 'node:vm';

async function loadSelection() {
    const source = await readFile(new URL('./row-selection.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source);
    await module.link((specifier) => new SyntheticModule(
        specifier === '../lib.js' ? ['api', 'runAction'] :
            specifier === './category-picker.js' ? ['openCategoryPicker'] :
                specifier === './item-autocomplete.js' ? ['attachItemAutocomplete'] : ['createModal'],
        function () {},
    ));
    await module.evaluate();
    return module.namespace;
}

test('row selection supports modifier toggles and inclusive shift ranges', async () => {
    const { nextSelection } = await loadSelection();
    const selected = new Set([1]);

    assert.deepEqual([...nextSelection(selected, 3, 1, { shift: true })], [1, 2, 3]);
    assert.deepEqual([...nextSelection(selected, 1, 1, { control: true })], []);
    assert.deepEqual([...nextSelection(selected, 4, 1, { shift: true })], [1, 2, 3, 4]);
    assert.deepEqual([...nextSelection(new Set([4]), 1, 4, { shift: true })], [1, 2, 3, 4]);
    assert.deepEqual([...selected], [1]);
});
