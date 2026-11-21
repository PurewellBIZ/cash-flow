import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

test('navigation guard keeps the current page when navigation is denied', async () => {
    const source = await readFile(new URL('./lib.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source);
    await module.link(() => new SyntheticModule(['openCalculator'], function () {
        this.setExport('openCalculator', () => {});
    }));
    await module.evaluate();
    const { beginNavigation, isCurrent, setNavigationGuard } = module.namespace;
    const current = beginNavigation();
    let allow = false;
    setNavigationGuard(() => allow);

    assert.equal(beginNavigation(), null);
    assert.equal(isCurrent(current), true);
    assert.equal(beginNavigation(), null);

    allow = true;
    const next = beginNavigation();
    assert.equal(isCurrent(current), false);
    assert.equal(isCurrent(next), true);
    assert.equal(beginNavigation(), next + 1);
});

test('alerts are queued, block navigation, and preserve text', async () => {
    const message = { textContent: '' };
    const shown = [];
    let onClose;
    const dialog = {
        querySelector() { return message; },
        addEventListener(type, listener) { onClose = listener; },
        removeEventListener() { onClose = null; },
        showModal() { shown.push(message.textContent); },
        close() { const listener = onClose; onClose = null; listener(); },
    };
    const context = createContext({ document: { querySelector: () => dialog } });
    const source = await readFile(new URL('./lib.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link(() => new SyntheticModule(['openCalculator'], function () {
        this.setExport('openCalculator', () => {});
    }, { context }));
    await module.evaluate();
    const { beginNavigation, showAlert } = module.namespace;
    const first = showAlert('<b>first</b>');
    const second = showAlert('second');
    assert.equal(beginNavigation(), null);
    await new Promise(setImmediate);
    assert.deepEqual(shown, ['<b>first</b>']);
    dialog.close();
    await new Promise(setImmediate);
    assert.deepEqual(shown, ['<b>first</b>', 'second']);
    assert.equal(beginNavigation(), null);
    dialog.close();
    await Promise.all([first, second]);
    assert.notEqual(beginNavigation(), null);
});

test('a failed alert does not block navigation or later alerts', async () => {
    const message = {};
    let onClose;
    let fail = true;
    const dialog = {
        querySelector() { return message; },
        addEventListener(type, listener) { onClose = listener; },
        removeEventListener() { onClose = null; },
        showModal() { if (fail) throw Error('dialog failed'); },
        close() { onClose(); },
    };
    const context = createContext({ document: { querySelector: () => dialog } });
    const source = await readFile(new URL('./lib.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link(() => new SyntheticModule(['openCalculator'], function () {
        this.setExport('openCalculator', () => {});
    }, { context }));
    await module.evaluate();
    const { beginNavigation, showAlert } = module.namespace;
    await assert.rejects(showAlert('first'), /dialog failed/);
    assert.notEqual(beginNavigation(), null);
    fail = false;
    const next = showAlert('second');
    await new Promise(setImmediate);
    assert.equal(message.textContent, 'second');
    dialog.close();
    await next;
    assert.notEqual(beginNavigation(), null);
});
