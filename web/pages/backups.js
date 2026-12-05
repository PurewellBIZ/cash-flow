import { api, cloneTemplate, isCurrent, loadTemplates, money, platform, runAction, setNavigationGuard, shell } from '../lib.js';
import { createModal } from '../components/modal.js';

function formatModified(value) {
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) throw Error('수정 시각이 올바르지 않습니다.');
    const pad = (part) => String(part).padStart(2, '0');
    return `${pad(date.getFullYear() % 100)}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

export async function backups(version) {
    const [templates, modalTemplates, files, database] = await Promise.all([
        loadTemplates('backups'), loadTemplates('components/modal'), api('/api/backups/files'), api('/api/backups/database'),
    ]);
    const page = cloneTemplate(templates);
    const body = page.querySelector('tbody');
    page.querySelector('#database-version').textContent = `현재 데이터베이스 버전: ${database.version}`;
    const modified = page.querySelector('#database-modified');
    modified.textContent = `마지막 업데이트: ${formatModified(database.modified)}`;
    modified.title = `DB 및 WAL 파일 수정 시각 기준: ${database.modified}`;
    page.querySelector('.backup-empty').hidden = files.length > 0;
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
        row.querySelector('.version').textContent = file.version === null ? '-' : String(file.version);
        const compatible = row.querySelector('.compatible');
        compatible.textContent = file.compatible ? '호환' : '호환 안 됨';
        compatible.title = file.reason || '현재 스키마와 호환됩니다.';
        const restore = row.querySelector('.restore');
        restore.disabled = !file.compatible || platform() !== 'windows';
        restore.title = !file.compatible ? (file.reason || '호환되지 않는 파일입니다.')
            : platform() !== 'windows' ? '이 플랫폼에서는 복원을 지원하지 않습니다.' : '';
        restore.onclick = () => runAction(async () => {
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
        const remove = row.querySelector('.del');
        remove.onclick = () => {
            if (!window.confirm(`"${file.name}" 백업을 삭제할까?`)) return;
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
    }
    shell('백업관리', page, version);
}
