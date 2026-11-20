import { api, cloneTemplate, loadTemplates, runAction, shell } from '../lib.js';

export async function items(version) {
    const [templates, data] = await Promise.all([loadTemplates('items'), api('/api/items')]);
    const page = cloneTemplate(templates);
    const form = page.querySelector('#item-add');
    form.onsubmit = (event) => {
        event.preventDefault();
        runAction(async () => {
            await api('/api/items', { method: 'POST', body: JSON.stringify({ title: new FormData(form).get('title') }) });
            await items(version);
        });
    };
    const body = page.querySelector('tbody');
    for (const item of data.items) {
        const row = cloneTemplate(templates, 'row').firstElementChild;
        const input = row.querySelector('.item-title');
        input.dataset.id = item.id;
        input.value = item.title;
        const save = row.querySelector('.item-save');
        save.dataset.id = item.id;
        save.onclick = () => runAction(async () => {
            await api('/api/items', { method: 'PUT', body: JSON.stringify({ id: Number(item.id), title: input.value }) });
            await items(version);
        });
        const remove = row.querySelector('.item-delete');
        remove.dataset.id = item.id;
        remove.onclick = () => {
            if (confirm('삭제할까요?')) runAction(async () => {
                await api('/api/items?id=' + item.id, { method: 'DELETE' });
                await items(version);
            });
        };
        body.append(row);
    }
    shell('품목관리', page, version);
}
