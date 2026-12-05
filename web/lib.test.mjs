import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

test('summary shortcut keeps the dashboard navigation target', async () => {
    const app = { replaceChildren(...children) { this.children = children; } };
    const document = {
        createElement: () => ({
            classList: { add() {} },
            children: [],
            setAttribute() {},
            append(child) { this.children.push(child); },
        }),
        querySelector: () => app,
    };
    const visited = [];
    const context = createContext({ document, window: { go: (page) => visited.push(page) } });
    const source = await readFile(new URL('./lib.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link(() => new SyntheticModule(['openCalculator'], function () {
        this.setExport('openCalculator', () => {});
    }, { context }));
    await module.evaluate();
    const version = module.namespace.beginNavigation();
    module.namespace.shell('가계부', {}, version, true);
    const shortcut = app.children[0].children[0].children[0];
    assert.equal(shortcut.textContent, '요약');
    shortcut.onclick();
    assert.deepEqual(visited, ['dashboard']);
});

test('platform shortcuts and stored font fallback follow the actual OS', async () => {
    const document = { documentElement: { dataset: { platform: 'windows' } }, body: { style: {} } };
    const context = createContext({ document });
    const source = await readFile(new URL('./lib.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link(() => new SyntheticModule(['openCalculator'], function () {
        this.setExport('openCalculator', () => {});
    }, { context }));
    await module.evaluate();
    const { primaryModifier, monthShortcutTitle, setFontFamily } = module.namespace;
    for (const os of ['windows', 'linux', 'macos']) {
        document.documentElement.dataset.platform = os;
        const mac = os === 'macos';
        assert.equal(Boolean(primaryModifier({ ctrlKey: !mac, metaKey: mac })), true);
        assert.equal(Boolean(primaryModifier({ ctrlKey: mac, metaKey: !mac })), false);
        assert.equal(monthShortcutTitle(-1), `${mac ? '⌘' : 'Ctrl'}+,`);
        setFontFamily('Gulim');
        assert.equal(document.body.style.fontFamily.startsWith(mac || os === 'linux' ? 'system-ui' : '"Gulim"'), true);
    }
    assert.throws(() => setFontFamily('invalid'), /글꼴/);
});

test('wheel changes the hovered select once per event and stops at the ends', async () => {
    const source = await readFile(new URL('./lib.js', import.meta.url), 'utf8');
    const context = createContext({ Event: class { constructor(type, options) { this.type = type; this.bubbles = options.bubbles; } } });
    const module = new SourceTextModule(source, { context });
    await module.link(() => new SyntheticModule(['openCalculator'], function () {
        this.setExport('openCalculator', () => {});
    }, { context }));
    await module.evaluate();
    let handler;
    let changes = 0;
    const select = {
        selectedIndex: 1, options: [{}, {}, {}],
        addEventListener(type, callback, options) {
            assert.equal(type, 'wheel');
            assert.equal(options.passive, false);
            handler = callback;
        },
        dispatchEvent(event) {
            assert.equal(event.type, 'change');
            assert.equal(event.bubbles, true);
            changes++;
        },
    };
    module.namespace.attachSelectWheel(select);
    const wheel = (deltaY, extra = {}) => {
        const event = { deltaY, preventDefault() { this.prevented = true; }, ...extra };
        handler(event);
        return event.prevented;
    };
    assert.equal(wheel(120), true);
    assert.equal(select.selectedIndex, 2);
    assert.equal(changes, 1);
    assert.equal(wheel(120), true);
    assert.equal(changes, 1);
    assert.equal(wheel(-30), true);
    assert.equal(select.selectedIndex, 1);
    assert.equal(changes, 2);
    assert.equal(wheel(0), undefined);
    assert.equal(wheel(-1, { ctrlKey: true }), undefined);
    select.disabled = true;
    assert.equal(wheel(-1), undefined);
    assert.equal(changes, 2);
});

test('entry Enter navigation respects composition, autocomplete, and native controls', async () => {
    const source = await readFile(new URL('./lib.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source);
    await module.link(() => new SyntheticModule(['openCalculator'], function () {
        this.setExport('openCalculator', () => {});
    }));
    await module.evaluate();
    let handler;
    let focused = '';
    let opens = 0;
    const control = (name, kind, visible = true, disabled = false) => ({
        tabIndex: 0,
        matches(selector) {
            if (selector === ':disabled') return disabled;
            if (selector === '.category-picker-trigger') return kind === 'category';
            return kind === 'input';
        },
        getClientRects() { return visible ? [1] : []; },
        focus() { focused = name; },
    });
    const date = control('date', 'input');
    const hidden = control('hidden', 'input', false);
    const item = control('item', 'input');
    const category = control('category', 'category');
    const disabled = control('disabled', 'input', true, true);
    const amount = control('amount', 'input');
    const memo = control('memo', 'textarea');
    const save = control('save', 'button');
    const code = { value: '' };
    const form = {
        elements: { namedItem: () => code },
        querySelectorAll: () => [date, hidden, item, category, disabled, amount, memo, save],
        addEventListener: (_, listener) => { handler = listener; },
    };
    module.namespace.attachEnterNavigation(form, { open() { opens++; } });
    const press = (target, properties = {}) => {
        const event = {
            key: 'Enter', target, defaultPrevented: false,
            preventDefault() { this.defaultPrevented = true; },
            ...properties,
        };
        handler(event);
        return event.defaultPrevented;
    };

    assert.equal(press(date), true);
    assert.equal(focused, 'item');
    for (const properties of [{ isComposing: true }, { keyCode: 229 }, { defaultPrevented: true }, { ctrlKey: true }]) {
        focused = '';
        press(item, properties);
        assert.equal(focused, '');
    }
    assert.equal(press(item), true);
    assert.equal(focused, 'category');
    assert.equal(opens, 1);
    assert.equal(press(category), false);
    code.value = '11';
    assert.equal(press(category), true);
    assert.equal(focused, 'amount');
    assert.equal(press(amount), true);
    assert.equal(focused, 'memo');
    assert.equal(press(memo), false);
    assert.equal(press(save), false);
});

test('transfer Enter navigation advances select controls when enabled', async () => {
    const source = await readFile(new URL('./lib.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source);
    await module.link(() => new SyntheticModule(['openCalculator'], function () {
        this.setExport('openCalculator', () => {});
    }));
    await module.evaluate();
    let handler;
    let focused = false;
    const select = {
        tabIndex: 0,
        matches: (selector) => selector === 'select',
        getClientRects: () => [1],
    };
    const next = {
        tabIndex: 0,
        matches: () => false,
        getClientRects: () => [1],
        focus: () => { focused = true; },
    };
    const form = {
        addEventListener: (_, listener) => { handler = listener; },
        querySelectorAll: () => [select, next],
    };
    module.namespace.attachEnterNavigation(form, null, { includeSelect: true });
    const event = { key: 'Enter', target: select, preventDefault() { this.defaultPrevented = true; } };
    handler(event);
    assert.equal(event.defaultPrevented, true);
    assert.equal(focused, true);
});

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
