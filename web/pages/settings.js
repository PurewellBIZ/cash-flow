import { api, calculatorMode, cloneTemplate, loadTemplates, money, platform, runAction, setFontFamily, setFontSize, shell } from '../lib.js';

export async function settings(version) {
    const [templates, data, paths] = await Promise.all([
        loadTemplates('settings'), api('/api/settings'), api('/api/storage-paths'),
    ]);
    const page = cloneTemplate(templates);
    for (const kind of ['data', 'backup']) {
        const path = paths[kind];
        const input = page.querySelector(`#${kind}-path`);
        input.value = path;
        input.title = path;
        page.querySelector(`#open-${kind}-path`).onclick = () => runAction(async () => {
            if (!window.ipc?.postMessage) throw Error('폴더를 열 수 없습니다.');
            window.ipc.postMessage(`open-${kind}-directory`);
        });
    }
    const day = page.querySelector('#settle-day');
    const password = page.querySelector('#app-password');
    const calculator = page.querySelector('#calculator-mode');
    const fontFamily = page.querySelector('#font-family');
    const fontSize = page.querySelector('#font-size');
    const confirmExit = page.querySelector('#confirm-exit');
    const windowMode = page.querySelector('#window-mode');
    const backupRetention = page.querySelector('#backup-retention-days');
    const manualBackup = page.querySelector('#manual-backup');
    const backupStatus = page.querySelector('#manual-backup-status');
    const backupError = page.querySelector('#manual-backup-error');
    manualBackup.onclick = async () => {
        if (manualBackup.disabled) return;
        manualBackup.disabled = true;
        backupStatus.textContent = '백업 중...';
        backupError.hidden = true;
        try {
            const result = await api('/api/backups/manual', { method: 'POST' });
            backupStatus.textContent = `백업 완료: ${result.path}`;
        } catch (error) {
            backupStatus.textContent = '';
            backupError.textContent = `백업 실패: ${error.message}`;
            backupError.hidden = false;
        } finally {
            manualBackup.disabled = false;
        }
    };
    const backupSelection = page.querySelector('#backup-selection');
    const refreshBackups = page.querySelector('#refresh-backups');
    const validateBackup = page.querySelector('#validate-backup');
    const prepareRestore = page.querySelector('#prepare-restore');
    const validationStatus = page.querySelector('#backup-validation-status');
    const validationError = page.querySelector('#backup-validation-error');
    refreshBackups.onclick = async () => {
        refreshBackups.disabled = true;
        backupSelection.disabled = true;
        validateBackup.disabled = true;
        prepareRestore.disabled = true;
        validationError.hidden = true;
        validationStatus.textContent = '백업 목록을 불러오는 중...';
        try {
            const entries = await api('/api/backups');
            backupSelection.replaceChildren();
            const placeholder = document.createElement('option');
            placeholder.value = '';
            placeholder.textContent = entries.length ? '백업을 선택하세요' : '백업 파일이 없습니다';
            backupSelection.append(placeholder);
            for (const entry of entries) {
                const option = document.createElement('option');
                option.value = entry.name;
                option.textContent = `${entry.name} · ${new Date(entry.modified).toLocaleString('ko-KR')} · ${money(entry.size)} bytes`;
                backupSelection.append(option);
            }
            backupSelection.value = '';
            backupSelection.disabled = entries.length === 0;
            validationStatus.textContent = '';
        } catch (error) {
            validationStatus.textContent = '';
            validationError.textContent = `백업 목록 오류: ${error.message}`;
            validationError.hidden = false;
        } finally {
            refreshBackups.disabled = false;
        }
    };
    backupSelection.onchange = () => {
        validateBackup.disabled = !backupSelection.value;
        prepareRestore.disabled = true;
        validationStatus.textContent = '';
        validationError.hidden = true;
    };
    validateBackup.onclick = async () => {
        if (!backupSelection.value || validateBackup.disabled) return;
        const name = backupSelection.value;
        backupSelection.disabled = true;
        refreshBackups.disabled = true;
        validateBackup.disabled = true;
        prepareRestore.disabled = true;
        validationStatus.textContent = '백업 검증 중...';
        validationError.hidden = true;
        try {
            await api('/api/backups/validate', { method: 'POST', body: JSON.stringify({ name }) });
            validationStatus.textContent = `${name}: 사전 검증 통과. 실제 복원은 제공하지 않습니다.`;
            prepareRestore.disabled = false;
        } catch (error) {
            validationStatus.textContent = '';
            validationError.textContent = `백업 검증 오류: ${error.message}`;
            validationError.hidden = false;
        } finally {
            backupSelection.disabled = false;
            refreshBackups.disabled = false;
            validateBackup.disabled = false;
        }
    };
    prepareRestore.onclick = async () => {
        if (!backupSelection.value || prepareRestore.disabled) return;
        const name = backupSelection.value;
        backupSelection.disabled = true;
        refreshBackups.disabled = true;
        validateBackup.disabled = true;
        prepareRestore.disabled = true;
        validationError.hidden = true;
        validationStatus.textContent = '대상 데이터베이스 확인 중...';
        let cancelled = false;
        try {
            const { database } = await api('/api/backups/restore-target');
            const message = `선택한 백업: ${name}\n대상 데이터베이스: ${database}\n\n` +
                '향후 실제 복원 시 기존 데이터 전체가 교체되며 설정과 화면 잠금 비밀번호도 바뀔 수 있습니다.\n' +
                '지금은 복원하지 않고 현재 데이터의 안전 스냅샷만 만듭니다. 실제 복원 직전에는 다시 확인하고 백업해야 합니다.\n\n안전 스냅샷을 만들겠습니까?';
            if (!window.confirm(message)) {
                cancelled = true;
                validationStatus.textContent = '복원 준비를 취소했습니다.';
                return;
            }
            validationStatus.textContent = '안전 스냅샷 생성 중...';
            const result = await api('/api/backups/prepare-restore', {
                method: 'POST', body: JSON.stringify({ name, database }),
            });
            validationStatus.textContent = `안전 스냅샷 생성: ${result.snapshot}. 실제 복원 전 다시 확인하고 백업해야 합니다.`;
        } catch (error) {
            validationStatus.textContent = '';
            validationError.textContent = `복원 준비 오류: ${error.message}`;
            validationError.hidden = false;
        } finally {
            backupSelection.disabled = false;
            refreshBackups.disabled = false;
            validateBackup.disabled = false;
            prepareRestore.disabled = !cancelled;
        }
    };
    day.value = data.settle_day || '';
    const storedFont = data.font_family ?? 'Malgun Gothic';
    if (platform() !== 'windows') {
        for (const option of [...fontFamily.options]) {
            if (option.value !== 'system-ui') option.remove();
        }
        if (storedFont !== 'system-ui') {
            const note = page.querySelector('#font-platform-note');
            note.textContent = 'Windows 글꼴 설정은 유지하며 이 플랫폼에서는 시스템 글꼴을 사용합니다.';
            note.hidden = false;
        }
    }
    calculator.value = calculatorMode(data.calculator_mode);
    fontFamily.value = platform() !== 'windows' ? 'system-ui' : storedFont;
    setFontFamily(storedFont);
    fontSize.value = data.font_size ?? '14';
    setFontSize(fontSize.value);
    confirmExit.value = data.confirm_exit ?? 'yes';
    windowMode.value = data.window_mode ?? 'normal';
    backupRetention.value = data.backup_retention_days;
    const passwordStatus = page.querySelector('#password-status');
    const clearPassword = page.querySelector('#clear-password');
    const updatePasswordStatus = (hasPassword) => {
        passwordStatus.textContent = hasPassword
            ? '현재 비밀번호가 설정되어 있습니다.' : '비밀번호가 설정되지 않았습니다.';
        clearPassword.hidden = !hasPassword;
    };
    updatePasswordStatus(Boolean(data.app_password));

    const saveOnChange = (control, key, { beforeSave = () => {}, afterSave = () => {}, secret = false } = {}) => {
        let savedValue = control.value;
        let pending = Promise.resolve();
        let revision = 0;
        const save = (value) => {
            const current = ++revision;
            const action = pending.then(async () => {
                try {
                    beforeSave();
                    await api('/api/settings', { method: 'PUT', body: JSON.stringify({ key, value }) });
                } catch (error) {
                    if (revision === current && control.value === value) control.value = savedValue;
                    throw error;
                }
                savedValue = secret ? '' : value;
                if (secret && revision === current && control.value === value) control.value = '';
                afterSave(value);
            });
            pending = action.catch(() => {});
            return runAction(() => action);
        };
        control.onchange = () => save(control.value);
        return save;
    };

    saveOnChange(day, 'settle_day');
    const savePassword = saveOnChange(password, 'app_password', {
        secret: true, afterSave: (value) => updatePasswordStatus(Boolean(value)),
    });
    clearPassword.onclick = () => {
        password.value = '';
        return savePassword('');
    };
    saveOnChange(calculator, 'calculator_mode');
    saveOnChange(fontFamily, 'font_family', { afterSave: setFontFamily });
    saveOnChange(fontSize, 'font_size', { afterSave: setFontSize });
    saveOnChange(confirmExit, 'confirm_exit');
    saveOnChange(windowMode, 'window_mode', {
        beforeSave: () => { if (!window.ipc?.postMessage) throw Error('창 모드를 변경할 수 없습니다.'); },
        afterSave: (value) => window.ipc.postMessage(`window-mode:${value}`),
    });
    saveOnChange(backupRetention, 'backup_retention_days');
    for (const input of [day, password, backupRetention]) {
        input.onkeydown = (event) => {
            if (event.key === 'Enter' && !event.isComposing && event.keyCode !== 229) {
                event.preventDefault();
                input.blur();
            }
        };
    }
    shell('설정', page, version);
}
