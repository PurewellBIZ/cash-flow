import { api, cloneTemplate, loadTemplates, runAction, shell } from '../lib.js';

export async function settings(version) {
    const [templates, data] = await Promise.all([loadTemplates('settings'), api('/api/settings')]);
    const page = cloneTemplate(templates);
    const day = page.querySelector('#settle-day');
    const password = page.querySelector('#app-password');
    const calculator = page.querySelector('#calculator-mode');
    const confirmExit = page.querySelector('#confirm-exit');
    day.value = data.settle_day || '';
    calculator.value = data.calculator_mode ?? 'windows';
    confirmExit.value = data.confirm_exit ?? 'yes';
    page.querySelector('p').textContent = data.app_password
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
    page.querySelector('#save-confirm-exit').onclick = () => runAction(async () => {
        await api('/api/settings', { method: 'PUT', body: JSON.stringify({ key: 'confirm_exit', value: confirmExit.value }) });
        await settings(version);
    });
    shell('설정', page, version);
}
