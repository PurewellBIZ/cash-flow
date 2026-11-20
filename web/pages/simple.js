import { api, cloneTemplate, loadTemplates, shell } from '../lib.js';
import { attachPaymentMethodManager } from '../components/payment-method-manager.js';

export async function simple(version, title, url, columns, managerType = '') {
    const requests = [loadTemplates('simple'), api(url)];
    if (managerType) {
        requests.push(loadTemplates('components/payment-method-manager'));
        requests.push(loadTemplates('components/amount-input'));
        requests.push(loadTemplates('components/modal'));
        if (managerType === 'cards') requests.push(api('/api/accounts'));
    }
    const [templates, rows, managerTemplates, amountTemplates, modalTemplates, accountRows] = await Promise.all(requests);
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
        const options = rows.map((row) => ({
            id: String(row.id),
            label: managerType === 'accounts' ? `${row.bank} - ${row.name}` : `${row.company} - ${row.name}`,
        }));
        attachPaymentMethodManager(page, managerTemplates, {
            type: managerType,
            selectedId: options[0]?.id || '',
            options: managerType === 'cards' ? Object.assign(options, { accounts: accountRows }) : options,
            amountTemplates,
            modalTemplates,
            onChanged: async (selectedId) => {
                await simple(version, title, url, columns, managerType);
                return selectedId;
            },
        });
    }
    shell(title, page, version);
}
