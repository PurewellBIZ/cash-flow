import { api, cloneTemplate, loadTemplates, runAction, shell, showError } from '../lib.js';

export async function categories(version) {
    try {
        const templates = await loadTemplates('categories');
        let data = await api('/api/categories/manage');
        let selected = '';

        const reload = async (keepSelected = selected) => {
            data = await api('/api/categories/manage');
            selected = data.groups.some((group) => group.code === keepSelected)
                ? keepSelected
                : '';
            render();
        };
        const render = () => {
            const page = cloneTemplate(templates);
            const group = data.groups.find((item) => item.code === selected);
            const groupForm = page.querySelector('#group-form');
            groupForm.elements.namedItem('code').value = group?.code || '';
            groupForm.elements.namedItem('code').readOnly = group?.code === '0';
            groupForm.elements.namedItem('name').value = group?.name || '';
            page.querySelector('.group-code-note').hidden = group?.code !== '0';
            page.querySelector('.group-form-heading').textContent = group ? '대분류 수정' : '대분류 추가';
            page.querySelector('.group-submit').textContent = group ? '대분류 저장' : '대분류 추가';
            const newGroup = page.querySelector('.group-new');
            newGroup.hidden = !group;
            newGroup.onclick = () => {
                selected = '';
                render();
            };
            groupForm.onsubmit = (event) => {
                event.preventDefault();
                runAction(async () => {
                    const form = new FormData(groupForm);
                    await api('/api/categories/manage', {
                        method: group ? 'PUT' : 'POST',
                        body: JSON.stringify({
                            kind: 'group',
                            ...(group ? { old_code: group.code } : {}),
                            code: form.get('code'),
                            name: form.get('name'),
                        }),
                    });
                    await reload(String(form.get('code')).trim().toLowerCase());
                });
            };
            const list = page.querySelector('.category-group-list');
            for (const group of data.groups) {
                const button = cloneTemplate(templates, 'group-button').firstElementChild;
                button.classList.toggle('selected', group.code === selected);
                button.setAttribute('aria-pressed', String(group.code === selected));
                button.querySelector('.category-group-code').textContent = group.code;
                button.querySelector('strong').textContent = group.name;
                button.querySelector('small').textContent = `${group.categories.length}개`;
                button.onclick = () => {
                    selected = group.code;
                    render();
                };
                list.append(button);
            }
            const detail = page.querySelector('.category-subcategory-detail');
            if (!group) {
                detail.append(cloneTemplate(templates, 'empty'));
                shell('계정코드', page, version);
                return;
            }
            const content = cloneTemplate(templates, 'group');
            content.querySelector('h2').textContent = `${group.code} ${group.name} 소분류`;
            const body = content.querySelector('tbody');
            for (const category of group.categories) {
                const row = cloneTemplate(templates, 'category-row').firstElementChild;
                const code = row.querySelector('.cat-code');
                const name = row.querySelector('.cat-name');
                code.value = category.code;
                name.value = category.name;
                row.querySelector('.usage').textContent = `${category.usage_count}건`;
                row.querySelector('.cat-save').onclick = () => runAction(async () => {
                    await api('/api/categories/manage', {
                        method: 'PUT',
                        body: JSON.stringify({
                            kind: 'category',
                            old_code: category.code,
                            code: code.value,
                            name: name.value,
                        }),
                    });
                    await reload(group.code);
                });
                body.append(row);
            }
            const addCategory = content.querySelector('#cat-add');
            addCategory.onsubmit = (event) => {
                event.preventDefault();
                runAction(async () => {
                    const form = new FormData(addCategory);
                    await api('/api/categories/manage', {
                        method: 'POST',
                        body: JSON.stringify({
                            kind: 'category',
                            group_code: group.code,
                            code: form.get('code'),
                            name: form.get('name'),
                        }),
                    });
                    await reload(group.code);
                });
            };
            detail.append(content);
            shell('계정코드', page, version);
        };
        render();
    } catch (error) {
        showError(error, version, '계정코드');
    }
}
