import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

test('Escape cancels the modal only after IME composition ends', async () => {
    const listeners = {};
    const dialog = { setAttribute() {}, addEventListener(type, listener) { listeners[type] = listener; } };
    const closeButton = { focus() {} };
    const container = { append() {} };
    const element = { hidden: true, querySelector(selector) {
        return selector === '.modal-dialog' ? dialog : selector === '.modal-close' ? closeButton : container;
    } };
    const context = createContext({});
    const source = await readFile(new URL('./modal.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link(() => new SyntheticModule(['cloneTemplate'], function () {
        this.setExport('cloneTemplate', () => ({ firstElementChild: element }));
    }, { context }));
    await module.evaluate();
    const closed = [];
    const modal = module.namespace.createModal({}, {
        trigger: { focus() {} },
        heading: { id: 'title', matches: () => true },
        content: {},
        onClose: (reason) => closed.push(reason),
    });
    modal.open();
    for (const event of [
        { key: 'Escape', isComposing: true },
        { key: 'Escape', isComposing: false, keyCode: 229 },
    ]) {
        event.preventDefault = () => { throw Error('composition key was blocked'); };
        listeners.keydown(event);
        assert.equal(element.hidden, false);
    }
    let prevented = false;
    listeners.keydown({ key: 'Escape', preventDefault() { prevented = true; } });
    assert.equal(prevented, true);
    assert.equal(element.hidden, true);
    assert.deepEqual(closed, ['escape']);
});
