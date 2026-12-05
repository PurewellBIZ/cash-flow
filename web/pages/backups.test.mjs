import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { createContext, SourceTextModule, SyntheticModule } from 'node:vm';

test('backup table shows metadata and deletes only after confirmation', async () => {
    const files = [
        { name: '<backup>.sqlite', modified: '2026-12-05T11:22:00+09:00', size: 1048576 },
        { name: 'notes.txt', modified: '2026-12-05T11:21:00+09:00', size: 512 },
        ...['third', 'fourth', 'fifth', 'sixth', 'seventh'].map((name, index) => ({
            name: `${name}.sqlite`, modified: `2026-12-05T11:${20 - index}:00+09:00`, size: 1024,
        })),
    ].map((file) => ({
        ...file, version: null, compatible: null, reason: null,
    }));
    const elements = [];
    const rows = [];
    const body = { append: (row) => rows.push(row) };
    const empty = { hidden: true };
    const summary = { '#database-version': {}, '#database-modified': {} };
    const retention = { value: '', blur() {} };
    const pathButtons = { '#open-data-path': {}, '#open-backup-path': {} };
    const page = {
        querySelector: (selector) => selector === 'tbody' ? body
            : selector === '#backup-retention-days' ? retention
                : pathButtons[selector] || summary[selector] || empty,
    };
    let confirmed = false;
    let action;
    let failRetentionSave = false;
    const calls = [];
    const listeners = new Map();
    const ipc = [];
    const modalElements = Object.fromEntries(
        ['restore-name', 'restore-target', 'restore-error', 'restore-status', 'restore-confirm', 'restore-cancel', 'restore-heading']
            .map((key) => [key, {}]),
    );
    const content = { querySelector: (selector) => modalElements[selector.slice(1)] };
    const app = { append() {} };
    const loadingDialogs = [];
    const documentBody = { append: (element) => loadingDialogs.push(element) };
    const createElement = (tag) => ({
        tag, children: [], attributes: {},
        setAttribute(name, value) { this.attributes[name] = value; },
        append(element) { this.children.push(element); },
        remove() { this.removed = true; },
    });
    let guard;
    let modalOptions;
    let opened = false;
    const context = createContext({
        Date, document: { body: documentBody, createElement, querySelector: () => app },
        window: {
            confirm: () => confirmed,
            ipc: { postMessage: (message) => ipc.push(message) },
            addEventListener: (name, callback) => listeners.set(name, callback),
            removeEventListener: (name) => listeners.delete(name),
        },
    });
    const module = new SourceTextModule(await readFile(new URL('./backups.js', import.meta.url), 'utf8'), { context });
    await module.link((specifier) => specifier === '../components/modal.js'
        ? new SyntheticModule(['createModal'], function () {
            this.setExport('createModal', (_templates, options) => {
                modalOptions = options;
                return { element: { remove() {} }, open() { opened = true; }, close() { options.onClose(); } };
            });
        }, { context })
        : new SyntheticModule(
        ['api', 'cloneTemplate', 'isCurrent', 'loadTemplates', 'money', 'platform', 'runAction', 'setNavigationGuard', 'shell'],
        function () {
            this.setExport('api', async (url, options) => {
                calls.push([url, options]);
                if (url === '/api/backups/restore-target') return { database: 'C:\\data\\cashflow.sqlite' };
                if (url === '/api/backups/database') return { version: 3, modified: '2026-12-05T11:22:00+09:00' };
                if (url === '/api/settings' && !options) return { backup_retention_days: '15' };
                if (url === '/api/backups/files/validate') {
                    const { name } = JSON.parse(options.body);
                    return name === 'notes.txt'
                        ? { version: null, compatible: false, reason: '파일 오류' }
                        : { version: 1, compatible: true, reason: null };
                }
                if (url === '/api/settings' && options?.method === 'PUT' && failRetentionSave) {
                    throw Error('보관 설정 저장 실패');
                }
                if (url === '/api/backups/files' && !options) return files;
                return options ? { ok: true } : files;
            });
            this.setExport('loadTemplates', async () => ({}));
            this.setExport('cloneTemplate', (_templates, id) => {
                if (!id) return page;
                if (id === 'restore-dialog') return { firstElementChild: content };
                const cells = Object.fromEntries(['modified', 'name', 'size', 'version', 'compatible', 'del', 'restore'].map((key) => [key, { isConnected: true }]));
                elements.push(cells);
                return { firstElementChild: { querySelector: (selector) => cells[selector.slice(1)] } };
            });
            this.setExport('isCurrent', (version) => version === 1);
            this.setExport('money', (n) => Number(n).toLocaleString('ko-KR'));
            this.setExport('platform', () => 'windows');
            this.setExport('runAction', (fn) => { action = fn(); return action; });
            this.setExport('setNavigationGuard', (value) => { guard = value; });
            this.setExport('shell', () => true);
        }, { context },
    ));
    await module.evaluate();
    const loadingTask = module.namespace.backups(1);
    assert.equal(loadingDialogs.length, 1);
    assert.equal(loadingDialogs[0].children[0].children[0].textContent, '백업 파일 확인 중...');
    await loadingTask;
    assert.equal(loadingDialogs[0].removed, true);
    assert.equal(rows.length, 7);
    assert.equal(empty.hidden, true);
    assert.equal(summary['#database-version'].textContent, '현재 데이터베이스 버전: 3');
    assert.equal(retention.value, '15');
    for (const kind of ['data', 'backup']) {
        pathButtons[`#open-${kind}-path`].onclick();
        await action;
    }
    assert.deepEqual(ipc, ['open-data-directory', 'open-backup-directory']);
    ipc.length = 0;
    retention.value = '30';
    await retention.onchange();
    const savedRetention = calls.find(([url, options]) => url === '/api/settings' && options?.method === 'PUT');
    assert.deepEqual(JSON.parse(savedRetention[1].body), { key: 'backup_retention_days', value: '30' });
    retention.value = '31';
    failRetentionSave = true;
    await assert.rejects(retention.onchange(), /보관 설정 저장 실패/);
    assert.equal(retention.value, '30');
    let blurred = 0;
    retention.blur = () => { blurred++; };
    retention.onkeydown({ key: 'Enter', isComposing: true, keyCode: 13, preventDefault() {} });
    assert.equal(blurred, 0);
    retention.onkeydown({ key: 'Enter', isComposing: false, keyCode: 13, preventDefault() {} });
    assert.equal(blurred, 1);
    assert.match(summary['#database-modified'].textContent, /^마지막 업데이트: \d{2}-\d{2}-\d{2} \d{2}:\d{2}$/);
    assert.match(summary['#database-modified'].title, /DB 및 WAL/);
    assert.equal(summary['#database-modified'].textContent.slice('마지막 업데이트: '.length), elements[0].modified.textContent);
    assert.equal(elements[0].name.textContent, '<backup>.sqlite');
    assert.equal(elements[0].size.textContent, '1.00 MiB');
    assert.equal(elements[0].size.title, '1,048,576 bytes');
    assert.equal(elements[0].version.textContent, '1');
    assert.equal(elements[0].compatible.textContent, '호환');
    assert.deepEqual(
        calls.filter(([url]) => url === '/api/backups/files/validate')
            .map(([, options]) => JSON.parse(options.body).name),
        files.slice(0, 5).map(({ name }) => name),
    );
    assert.match(elements[0].modified.textContent, /^\d{2}-\d{2}-\d{2} \d{2}:\d{2}$/);
    assert.equal(elements[1].size.textContent, '0.50 KiB');
    assert.equal(elements[1].version.textContent, '-');
    assert.equal(elements[1].compatible.title, '파일 오류');
    assert.equal(elements[1].restore.textContent, '복원');
    assert.equal(elements[1].restore.disabled, true);
    assert.equal(elements[5].compatible.textContent, '확인 전');
    assert.equal(elements[5].restore.textContent, '확인');
    elements[5].restore.onclick();
    await action;
    assert.equal(elements[5].compatible.textContent, '호환');
    assert.equal(elements[5].restore.textContent, '복원');
    elements[0].restore.onclick();
    await action;
    assert.equal(opened, true);
    assert.equal(modalElements['restore-name'].textContent, files[0].name);
    assert.equal(modalElements['restore-target'].textContent, 'C:\\data\\cashflow.sqlite');
    assert.equal(guard(), false);
    assert.equal(ipc.length, 0);
    modalElements['restore-confirm'].onclick();
    assert.equal(modalOptions.beforeClose(), false);
    assert.deepEqual(JSON.parse(ipc[0].slice('restore-backup:'.length)), {
        file: { name: files[0].name, modified: files[0].modified, size: files[0].size },
        database: 'C:\\data\\cashflow.sqlite',
    });
    listeners.get('cashflow-restore-error')({ detail: '검증 실패' });
    assert.equal(modalElements['restore-error'].textContent, '복원 실패: 검증 실패');
    assert.equal(modalOptions.beforeClose(), true);
    modalElements['restore-cancel'].onclick();
    assert.equal(guard, null);
    elements[0].del.onclick();
    assert.equal(calls.filter(([, options]) => options?.method === 'DELETE').length, 0);
    confirmed = true;
    elements[0].del.onclick();
    await action;
    const deleteCall = calls.find(([url, options]) => url === '/api/backups/files' && options?.method === 'DELETE');
    assert.equal(deleteCall[1].body, JSON.stringify({
        name: files[0].name, modified: files[0].modified, size: files[0].size,
    }));
    assert.equal(calls.filter(([url, options]) => url === '/api/backups/files' && !options).length, 2);
    assert.equal(calls.filter(([url]) => url === '/api/backups/database').length, 2);
    context.window.ipc = null;
    pathButtons['#open-data-path'].onclick();
    await assert.rejects(action, /폴더를 열 수 없습니다/);
});
