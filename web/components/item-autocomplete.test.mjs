import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

async function setup(items) {
    const input = { value: '', setAttribute() {} };
    const list = {
        children: [],
        renders: 0,
        replaceChildren() { this.children = []; this.renders += 1; },
        append(option) { this.children.push(option); },
    };
    const component = { querySelector(selector) {
        return selector === '.item-autocomplete-input' ? input : list;
    } };
    const container = { replaceChildren() {} };
    const context = createContext({
        document: { createElement: () => ({ setAttribute() {} }) },
    });
    const source = await readFile(new URL('./item-autocomplete.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link(() => new SyntheticModule(['cloneTemplate'], function () {
        this.setExport('cloneTemplate', () => ({ firstElementChild: component }));
    }, { context }));
    await module.evaluate();
    const changes = [];
    const autocomplete = module.namespace.attachItemAutocomplete(
        { querySelector: () => container }, {}, { onChange: (next) => changes.push(next) },
    );
    autocomplete.setTemplates(items);
    return { input, list, changes };
}

test('hovering the active suggestion keeps it clickable', async () => {
    const { input, list, changes } = await setup([{ title: 'coffee' }, { title: 'coffee beans' }]);
    input.value = 'coffee';
    input.oninput();
    let option = list.children[0];
    const renders = list.renders;
    option.onmousemove();
    assert.equal(list.renders, renders);
    assert.equal(list.children[0], option);
    list.children[1].onmousemove();
    option = list.children[1];
    const nextRenders = list.renders;
    option.onmousemove();
    assert.equal(list.renders, nextRenders);
    option.onclick();
    assert.equal(changes.at(-1), 'coffee beans');
});

test('IME composition does not select a suggestion or block composition keys', async () => {
    const { input, changes } = await setup([{ title: '커피' }]);
    input.value = '커';
    input.oninput();
    for (const event of [
        { key: 'Enter', isComposing: true },
        { key: 'ArrowDown', isComposing: true },
        { key: 'Enter', isComposing: false, keyCode: 229 },
    ]) {
        event.preventDefault = () => { throw Error('composition key was blocked'); };
        input.onkeydown(event);
        assert.equal(input.value, '커');
        assert.deepEqual(changes, ['커']);
    }
    let prevented = false;
    input.onkeydown({ key: 'Enter', preventDefault() { prevented = true; } });
    assert.equal(prevented, true);
    assert.equal(input.value, '커피');
});
