import { api, calculatorMode, cloneTemplate, loadTemplates, platform, runAction, setFontFamily, setFontSize, shell } from '../lib.js';

const formatHolidayUpdateTimestamp = (timestamp) => {
    if (!timestamp) return '';
    const match = String(timestamp).match(/^(\d{4}-\d{2}-\d{2})[ T](\d{2}:\d{2})/);
    return match ? `${match[1]} ${match[2]} (KST)` : String(timestamp);
};

export async function settings(version) {
    const [templates, data] = await Promise.all([loadTemplates('settings'), api('/api/settings')]);
    const page = cloneTemplate(templates);
    const day = page.querySelector('#settle-day');
    const startPage = page.querySelector('#start-page');
    const password = page.querySelector('#app-password');
    const calculator = page.querySelector('#calculator-mode');
    const fontFamily = page.querySelector('#font-family');
    const fontSize = page.querySelector('#font-size');
    const confirmExit = page.querySelector('#confirm-exit');
    const windowMode = page.querySelector('#window-mode');
    const holidayApiKey = page.querySelector('#holiday-api-key');
    const holidayApiStatus = page.querySelector('#holiday-api-status');
    day.value = data.settle_day || '';
    startPage.value = data.start_page ?? 'dashboard';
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
    let hasHolidayApiKey = Boolean(data.holiday_api_key);
    let lastHolidayUpdate = formatHolidayUpdateTimestamp(data.holiday_last_updated);
    const updateHolidayApiStatus = () => {
        holidayApiStatus.textContent = hasHolidayApiKey
            ? 'API Key가 설정되어 있습니다.' : 'API Key가 설정되지 않았습니다.';
        if (lastHolidayUpdate) {
            holidayApiStatus.textContent += ` · 마지막 업데이트: ${lastHolidayUpdate}`;
        }
    };
    updateHolidayApiStatus();
    if (hasHolidayApiKey) holidayApiKey.placeholder = '(설정됨)';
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
    saveOnChange(startPage, 'start_page');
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
    page.querySelector('#calendar-update-button').onclick = () => runAction(async () => {
        const key = holidayApiKey.value.trim();
        if (key) {
            await api('/api/settings', {
                method: 'PUT',
                body: JSON.stringify({ key: 'holiday_api_key', value: key }),
            });
            holidayApiKey.value = '';
            holidayApiKey.placeholder = '(설정됨)';
            hasHolidayApiKey = true;
            updateHolidayApiStatus();
        } else if (!hasHolidayApiKey) {
            throw Error('공공데이터포털 API Key를 입력해 주세요.');
        }
        window.startCalendarUpdate();
    });
    for (const input of [day, password]) {
        input.onkeydown = (event) => {
            if (event.key === 'Enter' && !event.isComposing && event.keyCode !== 229) {
                event.preventDefault();
                input.blur();
            }
        };
    }
    shell('설정', page, version);
}
