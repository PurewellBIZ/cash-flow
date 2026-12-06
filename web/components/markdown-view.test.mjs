import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule } from 'node:vm';

test('markdown view delays scrolling, preserves fractional movement, and stops on interaction', async () => {
    let timeout;
    let delay;
    let frame;
    let position = 0;
    const listeners = new Map();
    const documentListeners = new Map();
    const document = {
        hidden: false,
        addEventListener: (name, handler) => documentListeners.set(name, handler),
        removeEventListener: (name) => documentListeners.delete(name),
    };
    const view = {
        scrollHeight: 1000, clientHeight: 100,
        get scrollTop() { return position; },
        set scrollTop(value) { position = Math.round(value); },
        addEventListener: (name, handler) => listeners.set(name, handler),
        removeEventListener: (name) => listeners.delete(name),
    };
    const context = createContext({
        document,
        setTimeout: (callback, ms) => { timeout = callback; delay = ms; return 1; },
        clearTimeout: () => { timeout = undefined; },
        requestAnimationFrame: (callback) => { frame = callback; return 2; },
        cancelAnimationFrame: () => { frame = undefined; },
        getComputedStyle: () => ({ lineHeight: '20px' }),
    });
    const module = new SourceTextModule(await readFile(new URL('./markdown-view.js', import.meta.url), 'utf8'), { context });
    await module.link(() => {});
    await module.evaluate();
    const { initMarkdownView } = module.namespace;
    initMarkdownView(view);
    assert.equal(timeout, undefined);
    initMarkdownView(view, { initialDelayMs: 5000, linesPerSecond: 0.5 });
    assert.equal(delay, 5000);
    assert.equal(position, 0);
    timeout();
    frame(5000);
    for (let time = 5010; time <= 6000; time += 10) frame(time);
    assert.equal(position, 10);
    document.hidden = true;
    documentListeners.get('visibilitychange')();
    document.hidden = false;
    documentListeners.get('visibilitychange')();
    frame(16000);
    assert.equal(position, 10);
    listeners.get('wheel')();
    assert.equal(frame, undefined);
    assert.equal(listeners.size, 0);
    assert.equal(documentListeners.size, 0);
});
