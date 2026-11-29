import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

test('path rows are read-only and appear below editable settings with a gap', async () => {
    const html = await readFile(new URL('./settings.html', import.meta.url), 'utf8');
    assert.match(html, /id="data-path"[^>]*readonly/);
    assert.match(html, /id="backup-path"[^>]*readonly/);
    assert.ok(html.indexOf('id="data-path"') < html.indexOf('id="backup-path"'));
    assert.ok(html.indexOf('id="backup-retention-days"') < html.indexOf('id="data-path"'));
    assert.match(html, /class="settings-spacer"[^>]*aria-hidden="true"/);
});

test('settings displays both paths and opens only the selected directory', async () => {
    const ids = [
        'data-path', 'backup-path', 'open-data-path', 'open-backup-path',
        'settle-day', 'app-password', 'calculator-mode', 'font-family', 'font-size',
        'confirm-exit', 'window-mode', 'backup-retention-days', 'password-status', 'save-settle', 'save-password',
        'save-calculator', 'save-font-family', 'save-font-size', 'save-confirm-exit', 'save-window-mode',
        'save-backup-retention',
    ];
    const elements = Object.fromEntries(ids.map((id) => [id, {}]));
    const page = { querySelector: (selector) => elements[selector.slice(1)] };
    const messages = [];
    const calls = [];
    let action;
    const context = createContext({ window: { ipc: { postMessage: (message) => messages.push(message) } } });
    const source = await readFile(new URL('./settings.js', import.meta.url), 'utf8');
    const module = new SourceTextModule(source, { context });
    await module.link(() => new SyntheticModule(
        ['api', 'cloneTemplate', 'loadTemplates', 'runAction', 'setFontFamily', 'setFontSize', 'shell'],
        function () {
            this.setExport('api', async (url, options) => {
                calls.push([url, options]);
                return url === '/api/storage-paths'
                    ? { data: 'C:\\custom data', backup: 'D:\\backup' }
                    : { backup_retention_days: '15' };
            });
            this.setExport('cloneTemplate', () => page);
            this.setExport('loadTemplates', async () => ({}));
            this.setExport('runAction', (fn) => { action = fn(); return action; });
            this.setExport('setFontFamily', () => {});
            this.setExport('setFontSize', () => {});
            this.setExport('shell', () => {});
        }, { context },
    ));
    await module.evaluate();
    await module.namespace.settings(1);
    assert.equal(elements['data-path'].value, 'C:\\custom data');
    assert.equal(elements['backup-path'].value, 'D:\\backup');
    assert.equal(elements['backup-retention-days'].value, '15');
    for (const kind of ['data', 'backup']) {
        elements[`open-${kind}-path`].onclick();
        await action;
    }
    assert.deepEqual(messages, ['open-data-directory', 'open-backup-directory']);
    assert.equal(calls.filter(([, options]) => options?.method).length, 0);
    elements['backup-retention-days'].value = '30';
    elements['save-backup-retention'].onclick();
    await action;
    const saved = calls.find(([url, options]) => url === '/api/settings' && options?.method === 'PUT');
    assert.equal(saved[1].body, JSON.stringify({ key: 'backup_retention_days', value: '30' }));
    context.window.ipc = null;
    elements['open-data-path'].onclick();
    await assert.rejects(action, /폴더를 열 수 없습니다/);
});
