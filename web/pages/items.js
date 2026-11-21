import { api, cloneTemplate, loadTemplates, runAction, shell } from '../lib.js';

export async function items(version) {
    const [templates, itemData, banks] = await Promise.all([
        loadTemplates('items'),
        api('/api/items'),
        api('/api/bank-templates'),
    ]);
    const page = cloneTemplate(templates);
    for (const { id, endpoint, data, label } of [
        { id: 'item-add', endpoint: '/api/items', data: itemData.items, label: '품목' },
        { id: 'bank-template-add', endpoint: '/api/bank-templates', data: banks.templates, label: '금융기관' },
    ]) {
        const form = page.querySelector(`#${id}`);
        form.onsubmit = (event) => {
            event.preventDefault();
            runAction(async () => {
                await api(endpoint, { method: 'POST', body: JSON.stringify({ title: new FormData(form).get('title') }) });
                await items(version);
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
                await api(endpoint, {
                    method: 'PUT',
                    body: JSON.stringify({ id: Number(template.id), title: input.value }),
                });
                await items(version);
            });
            const remove = row.querySelector('.template-delete');
            remove.dataset.id = template.id;
            remove.onclick = () => {
                if (confirm(`${label} 템플릿을 삭제할까?`)) runAction(async () => {
                    await api(`${endpoint}?id=${template.id}`, { method: 'DELETE' });
                    await items(version);
                });
            };
            body.append(row);
        }
    }
    shell('템플릿관리', page, version);
}
