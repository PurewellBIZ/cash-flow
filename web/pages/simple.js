import { api, cloneTemplate, loadTemplates, shell } from '../lib.js';

export async function simple(version, title, url, columns, managerType = '') {
    const [templates, rows] = await Promise.all([loadTemplates('simple'), api(url)]);
    const page = cloneTemplate(templates);
    const headings = page.querySelector('thead tr');
    const body = page.querySelector('tbody');
    for (const column of columns) {
        const heading = cloneTemplate(templates, 'heading').firstElementChild;
        heading.textContent = column[1];
        headings.append(heading);
    }
    for (const row of rows) {
        const element = cloneTemplate(templates, 'row').firstElementChild;
        for (const column of columns) {
            const cell = cloneTemplate(templates, 'cell').firstElementChild;
            cell.classList.toggle('n', column[0].includes('balance'));
            cell.textContent = String(row[column[0]] ?? '');
            element.append(cell);
        }
        body.append(element);
    }
    if (managerType) {
        const button = document.createElement('button');
        button.textContent = `${managerType === 'accounts' ? '통장' : '카드'} 관리`;
        button.onclick = () => window.go(`${managerType}-manage`, String(rows[0]?.id || ''));
        page.querySelector('#payment-method-manager').append(button);
    }
    shell(title, page, version);
}
