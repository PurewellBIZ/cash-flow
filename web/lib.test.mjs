import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

test('font sizes apply the selected scale and reject invalid settings', async () => {
    const properties = {};
    const context = createContext({ document: { documentElement: { style: {
        setProperty(name, value) { properties[name] = value; },
    } } } });
    const source = await readFile(new URL('./lib.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link(() => new SyntheticModule(['openCalculator'], function () {
        this.setExport('openCalculator', () => {});
    }, { context }));
    await module.evaluate();
    const { setFontSize } = module.namespace;
    for (const size of ['12', '14', '16', '18']) {
        setFontSize(size);
        assert.equal(Number(properties['--font-scale']), Number(size) / 14);
    }
    assert.throws(() => setFontSize('100'), /글꼴 크기/);
    assert.equal(Number(properties['--font-scale']), 18 / 14);
    setFontSize();
    assert.equal(properties['--font-scale'], '1');
});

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
    const shown = [];
    const navigationDuringAlert = [];
    let beginNavigation;
    const context = createContext({ window: { alert(message) {
        shown.push(message);
        navigationDuringAlert.push(beginNavigation());
    } } });
    const source = await readFile(new URL('./lib.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link(() => new SyntheticModule(['openCalculator'], function () {
        this.setExport('openCalculator', () => {});
    }, { context }));
    await module.evaluate();
    const { showAlert } = module.namespace;
    beginNavigation = module.namespace.beginNavigation;
    const first = showAlert('<b>first</b>');
    const second = showAlert('second');
    assert.equal(beginNavigation(), null);
    await Promise.all([first, second]);
    assert.deepEqual(shown, ['<b>first</b>', 'second']);
    assert.deepEqual(navigationDuringAlert, [null, null]);
    assert.notEqual(beginNavigation(), null);
});

test('a failed alert does not block navigation or later alerts', async () => {
    let fail = true;
    const shown = [];
    const context = createContext({ window: { alert(message) {
        if (fail) throw Error('dialog failed');
        shown.push(message);
    } } });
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
    await showAlert('second');
    assert.deepEqual(shown, ['second']);
    assert.notEqual(beginNavigation(), null);
});
