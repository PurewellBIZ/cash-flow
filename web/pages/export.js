import { api, cloneTemplate, isCurrent, loadTemplates, shell, showAlert } from '../lib.js';

let active = false;
let statusElement = null;
let startButton = null;
let progressElement = null;
let progressLabel = null;

export async function databaseExportPage(version) {
    const [templates, data] = await Promise.all([
        loadTemplates('export'),
        api('/api/export/tables'),
    ]);
    if (!Array.isArray(data.tables) || data.tables.some((table) =>
        !table || typeof table.name !== 'string' || typeof table.purpose !== 'string')) {
        throw Error('내보낼 테이블 목록이 올바르지 않습니다.');
    }
    const page = cloneTemplate(templates);
    const list = page.querySelector('#export-tables');
    const selectAll = page.querySelector('#export-select-all');
    const formatSelect = page.querySelector('#export-format');
    const checkboxes = () => [...list.querySelectorAll('input[type="checkbox"]')];
    statusElement = page.querySelector('#export-status');
    startButton = page.querySelector('#export-start');
    progressElement = page.querySelector('#export-progress');
    progressLabel = page.querySelector('#export-progress-label');
    for (const table of data.tables) {
        const checkbox = document.createElement('input');
        checkbox.type = 'checkbox';
        checkbox.value = table.name;
        checkbox.checked = true;
        checkbox.addEventListener('change', () => {
            selectAll.checked = checkboxes().every((item) => item.checked);
        });
        const row = document.createElement('tr');
        const selection = document.createElement('td');
        const name = document.createElement('td');
        const purpose = document.createElement('td');
        name.textContent = table.name;
        purpose.textContent = table.purpose;
        selection.append(checkbox);
        row.append(selection, name, purpose);
        list.append(row);
    }
    selectAll.addEventListener('change', () => {
        for (const checkbox of checkboxes()) {
            checkbox.checked = selectAll.checked;
        }
    });
    startButton.disabled = data.tables.length === 0;
    startButton.onclick = () => {
        if (active) return;
        const tables = checkboxes().filter((checkbox) => checkbox.checked).map((checkbox) => checkbox.value);
        if (tables.length === 0) {
            statusElement.textContent = '내보낼 테이블을 하나 이상 선택해야 합니다.';
            statusElement.hidden = false;
            return;
        }
        if (!window.ipc?.postMessage) {
            statusElement.textContent = '내보내기 폴더 선택 창을 열 수 없습니다.';
            statusElement.hidden = false;
            return;
        }
        active = true;
        startButton.disabled = true;
        progressElement.max = tables.length + 1;
        progressElement.value = 0;
        progressElement.hidden = true;
        progressLabel.hidden = true;
        statusElement.textContent = '내보내기 폴더를 선택해 주세요.';
        statusElement.hidden = false;
        try {
            window.ipc.postMessage(`database-export:${JSON.stringify({
                tables,
                format: formatSelect.value,
            })}`);
        } catch (error) {
            active = false;
            startButton.disabled = false;
            statusElement.textContent = `내보내기 요청에 실패했습니다: ${String(error)}`;
        }
    };
    if (isCurrent(version)) shell('내보내기', page, version);
}

export function databaseExportStarted() {
    if (!active || !statusElement || !progressElement || !progressLabel) return;
    statusElement.textContent = '데이터를 내보내는 중입니다.';
    progressElement.hidden = false;
    progressLabel.textContent = `0/${progressElement.max}`;
    progressLabel.hidden = false;
}

export function databaseExportProgress(completed, total) {
    if (!active || !progressElement || !progressLabel) return;
    progressElement.max = total;
    progressElement.value = completed;
    progressLabel.textContent = `${completed}/${total}`;
}

export function databaseExportFinished(result) {
    if (!statusElement || !startButton) {
        active = false;
        return;
    }
    active = false;
    startButton.disabled = false;
    progressElement.hidden = true;
    progressLabel.hidden = true;
    if (result.cancelled) {
        statusElement.textContent = '내보내기를 취소했습니다.';
    } else if (result.error) {
        statusElement.textContent = `내보내기 실패: ${result.error}`;
    } else {
        statusElement.textContent = `${result.tables}개 테이블 파일과 README를 저장했습니다: ${result.directory}`;
        showAlert(`내보내기가 완료되었습니다.\n${result.tables}개 테이블 파일과 README를 저장했습니다.\n${result.directory}`)
            .catch((error) => console.error('내보내기 완료 메시지를 표시하지 못했습니다.', error));
    }
    statusElement.hidden = false;
}

export function isDatabaseExportActive() {
    return active;
}
