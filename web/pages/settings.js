import { api, cloneTemplate, loadTemplates, runAction, setFontFamily, setFontSize, shell } from '../lib.js';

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
    day.value = data.settle_day || '';
    calculator.value = data.calculator_mode ?? 'windows';
    fontFamily.value = data.font_family ?? 'Malgun Gothic';
    setFontFamily(fontFamily.value);
    fontSize.value = data.font_size ?? '14';
    setFontSize(fontSize.value);
    confirmExit.value = data.confirm_exit ?? 'yes';
    windowMode.value = data.window_mode ?? 'normal';
    backupRetention.value = data.backup_retention_days;
    page.querySelector('#password-status').textContent = data.app_password
        ? '현재 비밀번호가 설정되어 있습니다.' : '비밀번호가 설정되지 않았습니다.';
    page.querySelector('#save-settle').onclick = () => runAction(async () => {
        await api('/api/settings', { method: 'PUT', body: JSON.stringify({ key: 'settle_day', value: day.value }) });
        await settings(version);
    });
    page.querySelector('#save-password').onclick = () => runAction(async () => {
        await api('/api/settings', { method: 'PUT', body: JSON.stringify({ key: 'app_password', value: password.value }) });
        await settings(version);
    });
    page.querySelector('#save-calculator').onclick = () => runAction(async () => {
        await api('/api/settings', { method: 'PUT', body: JSON.stringify({ key: 'calculator_mode', value: calculator.value }) });
        await settings(version);
    });
    page.querySelector('#save-font-family').onclick = () => runAction(async () => {
        await api('/api/settings', { method: 'PUT', body: JSON.stringify({ key: 'font_family', value: fontFamily.value }) });
        setFontFamily(fontFamily.value);
        await settings(version);
    });
    page.querySelector('#save-font-size').onclick = () => runAction(async () => {
        await api('/api/settings', { method: 'PUT', body: JSON.stringify({ key: 'font_size', value: fontSize.value }) });
        setFontSize(fontSize.value);
        await settings(version);
    });
    page.querySelector('#save-confirm-exit').onclick = () => runAction(async () => {
        await api('/api/settings', { method: 'PUT', body: JSON.stringify({ key: 'confirm_exit', value: confirmExit.value }) });
        await settings(version);
    });
    page.querySelector('#save-window-mode').onclick = () => runAction(async () => {
        if (!window.ipc?.postMessage) throw Error('창 모드를 변경할 수 없습니다.');
        await api('/api/settings', { method: 'PUT', body: JSON.stringify({ key: 'window_mode', value: windowMode.value }) });
        window.ipc.postMessage(`window-mode:${windowMode.value}`);
        await settings(version);
    });
    page.querySelector('#save-backup-retention').onclick = () => runAction(async () => {
        await api('/api/settings', { method: 'PUT', body: JSON.stringify({ key: 'backup_retention_days', value: backupRetention.value }) });
        await settings(version);
    });
    shell('설정', page, version);
}
