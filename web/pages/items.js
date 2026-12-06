import { api, cloneTemplate, loadTemplates, runAction, shell } from '../lib.js';

export async function items(version, previousForm = null) {
    const [templates, itemData, banks, cardCompanies] = await Promise.all([
        loadTemplates('items'),
        api('/api/items'),
        api('/api/bank-templates'),
        api('/api/card-company-templates'),
    ]);
    const page = cloneTemplate(templates);
    page.querySelector('#item-template-count').textContent = `품목: ${itemData.items.length}건`;
    page.querySelector('#bank-template-count').textContent = `금융기관: ${banks.templates.length}건`;
    page.querySelector('#card-company-template-count').textContent = `카드사: ${cardCompanies.templates.length}건`;
    for (const { id, endpoint, data, label } of [
        { id: 'item-add', endpoint: '/api/items', data: itemData.items, label: '품목' },
        { id: 'bank-template-add', endpoint: '/api/bank-templates', data: banks.templates, label: '금융기관' },
        { id: 'card-company-template-add', endpoint: '/api/card-company-templates', data: cardCompanies.templates, label: '카드사' },
    ]) {
        const form = page.querySelector(`#${id}`);
        form.onsubmit = (event) => {
            event.preventDefault();
            runAction(async () => {
                await api(endpoint, { method: 'POST', body: JSON.stringify({ title: new FormData(form).get('title') }) });
                await items(version, form);
            });
        };
        const body = form.parentElement.querySelector('tbody');
        const empty = form.parentElement.querySelector('.items-empty');
        empty.hidden = data.length !== 0;
        for (const template of data) {
            const row = cloneTemplate(templates, 'row').firstElementChild;
            const input = row.querySelector('.template-title');
            input.dataset.id = template.id;
            input.value = template.title;
            const save = row.querySelector('.template-save');
            save.dataset.id = template.id;
            save.onclick = () => runAction(async () => {
                const updateEndpoint = id === 'item-add' ? endpoint : `${endpoint}?id=${template.id}`;
                await api(updateEndpoint, {
                    method: 'PUT',
                    body: JSON.stringify({ id: Number(template.id), title: input.value }),
                });
                await items(version);
            });
            const remove = row.querySelector('.template-delete');
            remove.dataset.id = template.id;
            remove.onclick = () => {
                if (confirm(`${label} 템플릿을 삭제할까요?`)) runAction(async () => {
                    await api(`${endpoint}?id=${template.id}`, { method: 'DELETE' });
                    await items(version);
                });
            };
            body.append(row);
        }
    }
    const focusInput = previousForm?.contains(document.activeElement)
        ? page.querySelector(`#${previousForm.id} input[name="title"]`)
        : null;
    if (shell('템플릿관리', page, version)) focusInput?.focus();
}
