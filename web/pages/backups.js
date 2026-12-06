import { api, cloneTemplate, isCurrent, loadTemplates, money, platform, runAction, setNavigationGuard, shell } from '../lib.js';
import { createModal } from '../components/modal.js';

function formatModified(value) {
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) throw Error('수정 시각이 올바르지 않습니다.');
    const pad = (part) => String(part).padStart(2, '0');
    return `${pad(date.getFullYear() % 100)}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

function loadingOverlay() {
    const overlay = document.createElement('div');
    overlay.className = 'modal-backdrop';
    const dialog = document.createElement('section');
    dialog.className = 'modal-dialog backup-loading-dialog';
    dialog.setAttribute('role', 'dialog');
    dialog.setAttribute('aria-modal', 'true');
    const message = document.createElement('p');
    message.id = 'backup-loading-message';
    message.textContent = '백업 파일 확인 중...';
    dialog.setAttribute('aria-labelledby', message.id);
    dialog.append(message);
    overlay.append(dialog);
    return overlay;
}

export async function backups(version) {
    const loading = loadingOverlay();
    document.body.append(loading);
    try {
        const [templates, modalTemplates, files, database, settings] = await Promise.all([
            loadTemplates('backups'), loadTemplates('components/modal'), api('/api/backups/files'),
            api('/api/backups/database'), api('/api/settings'),
        ]);
        const page = cloneTemplate(templates);
        const body = page.querySelector('tbody');
        const retention = page.querySelector('#backup-retention-days');
        retention.value = settings.backup_retention_days;
        let savedRetention = retention.value;
        let pendingRetentionSave = Promise.resolve();
        let retentionRevision = 0;
        retention.onchange = () => {
            const value = retention.value;
            const current = ++retentionRevision;
            const action = pendingRetentionSave.then(async () => {
                try {
                    await api('/api/settings', {
                        method: 'PUT',
                        body: JSON.stringify({ key: 'backup_retention_days', value }),
                    });
                } catch (error) {
                    if (retentionRevision === current && retention.value === value) retention.value = savedRetention;
                    throw error;
                }
                savedRetention = value;
            });
            pendingRetentionSave = action.catch(() => {});
            return runAction(() => action);
        };
        retention.onkeydown = (event) => {
            if (event.key === 'Enter' && !event.isComposing && event.keyCode !== 229) {
                event.preventDefault();
                retention.blur();
            }
        };
        for (const kind of ['data', 'backup']) {
            page.querySelector(`#open-${kind}-path`).onclick = () => runAction(async () => {
                if (!window.ipc?.postMessage) throw Error('폴더를 열 수 없습니다.');
                window.ipc.postMessage(`open-${kind}-directory`);
            });
        }
        page.querySelector('#database-version').textContent = `현재 데이터베이스 버전: ${database.version}`;
        const modified = page.querySelector('#database-modified');
        modified.textContent = `마지막 업데이트: ${formatModified(database.modified)}`;
        modified.title = `DB 및 WAL 파일 수정 시각 기준: ${database.modified}`;
        page.querySelector('.backup-empty').hidden = files.length > 0;

        const items = [];
        const restoreFile = (item) => runAction(async () => {
            const { file, restore } = item;
            restore.disabled = true;
            try {
                const { database } = await api('/api/backups/restore-target');
                if (!isCurrent(version) || !restore.isConnected) return;
                const content = cloneTemplate(templates, 'restore-dialog').firstElementChild;
                content.querySelector('.restore-name').textContent = file.name;
                content.querySelector('.restore-target').textContent = database;
                const error = content.querySelector('.restore-error');
                const status = content.querySelector('.restore-status');
                const confirm = content.querySelector('.restore-confirm');
                const cancel = content.querySelector('.restore-cancel');
                let saving = false;
                const onError = (event) => {
                    saving = false;
                    confirm.disabled = false;
                    cancel.disabled = false;
                    status.textContent = '';
                    error.textContent = `복원 실패: ${event.detail}`;
                    error.hidden = false;
                };
                const modal = createModal(modalTemplates, {
                    trigger: restore, heading: content.querySelector('.restore-heading'), content,
                    beforeClose: () => !saving,
                    onClose: () => {
                        window.removeEventListener('cashflow-restore-error', onError);
                        setNavigationGuard(null);
                        modal.element.remove();
                    },
                });
                window.addEventListener('cashflow-restore-error', onError);
                setNavigationGuard(() => false);
                cancel.onclick = () => modal.close();
                confirm.onclick = () => {
                    if (saving) return;
                    if (!window.ipc?.postMessage) {
                        onError({ detail: '복원 요청을 전달할 수 없습니다.' });
                        return;
                    }
                    saving = true;
                    confirm.disabled = true;
                    cancel.disabled = true;
                    error.hidden = true;
                    status.textContent = '복원 준비 중...';
                    try {
                        window.ipc.postMessage('restore-backup:' + JSON.stringify({
                            file: { name: file.name, modified: file.modified, size: file.size }, database,
                        }));
                    } catch (error) {
                        onError({ detail: error.message });
                    }
                };
                document.querySelector('#app').append(modal.element);
                modal.open();
            } finally {
                restore.disabled = false;
            }
        });
        const updateItem = (item) => {
            const { file, version: versionCell, compatible, restore } = item;
            versionCell.textContent = file.version === null ? '-' : String(file.version);
            compatible.textContent = file.compatible === null ? '확인 전'
                : file.compatible ? '호환' : '호환 안 됨';
            compatible.title = file.reason || (file.compatible === null
                ? '백업 파일을 아직 확인하지 않았습니다.' : '현재 스키마와 호환됩니다.');
            if (file.compatible === null) {
                restore.textContent = '확인';
                restore.disabled = false;
                restore.title = '백업 파일 확인';
                restore.onclick = () => runAction(async () => {
                    restore.disabled = true;
                    restore.textContent = '확인 중...';
                    try {
                        const result = await api('/api/backups/files/validate', {
                            method: 'POST',
                            body: JSON.stringify({
                                name: file.name, modified: file.modified, size: file.size,
                            }),
                        });
                        if (!isCurrent(version) || !restore.isConnected) return;
                        Object.assign(file, result);
                        updateItem(item);
                    } finally {
                        if (restore.isConnected && file.compatible === null) {
                            restore.disabled = false;
                            restore.textContent = '확인';
                        }
                    }
                });
                return;
            }
            restore.textContent = '복원';
            restore.disabled = !file.compatible || platform() !== 'windows';
            restore.title = !file.compatible ? (file.reason || '호환되지 않는 파일입니다.')
                : platform() !== 'windows' ? '이 플랫폼에서는 복원을 지원하지 않습니다.' : '';
            restore.onclick = () => restoreFile(item);
        };

        for (const file of files) {
            const row = cloneTemplate(templates, 'row').firstElementChild;
            row.querySelector('.modified').textContent = formatModified(file.modified);
            row.querySelector('.modified').title = file.modified;
            row.querySelector('.name').textContent = file.name;
            const size = row.querySelector('.size');
            size.textContent = file.size >= 1024 * 1024
                ? `${(file.size / (1024 * 1024)).toFixed(2)} MiB`
                : `${(file.size / 1024).toFixed(2)} KiB`;
            size.title = `${money(file.size)} bytes`;
            const item = {
                file,
                version: row.querySelector('.version'),
                compatible: row.querySelector('.compatible'),
                restore: row.querySelector('.restore'),
            };
            updateItem(item);
            const remove = row.querySelector('.del');
            remove.onclick = () => {
                if (!window.confirm(`"${file.name}" 백업을 삭제할까요?`)) return;
                runAction(async () => {
                    remove.disabled = true;
                    try {
                        await api('/api/backups/files', {
                            method: 'DELETE',
                            body: JSON.stringify({ name: file.name, modified: file.modified, size: file.size }),
                        });
                        await backups(version);
                    } finally {
                        remove.disabled = false;
                    }
                });
            };
            body.append(row);
            items.push(item);
        }
        shell('백업관리', page, version);
        if (!isCurrent(version)) return;
        await Promise.all(items.slice(0, 5)
            .filter(({ file }) => file.compatible === null)
            .map(({ restore }) => restore.onclick()));
    } finally {
        loading.remove();
    }
}
