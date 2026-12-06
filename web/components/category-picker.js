import { api, cloneTemplate, runAction } from '../lib.js';
import { createModal } from './modal.js';

export function requireCategory(form) {
    const code = form.elements.namedItem('category_code').value.trim();
    if (!code) {
        form.querySelector('#category-picker-trigger').focus();
        throw Error('소분류를 선택해야 합니다.');
    }
    return code;
}

function shortcutKey(event) {
    if (event.ctrlKey || event.metaKey || event.altKey) return '';
    if (/^[a-z0-9]$/i.test(event.key)) return event.key.toUpperCase();
    const physicalKey = /^(?:Key([A-Z])|Digit([0-9])|Numpad([0-9]))$/.exec(event.code);
    return physicalKey ? physicalKey[1] || physicalKey[2] || physicalKey[3] : '';
}

export function attachCategoryPicker(page, templates, modalTemplates, categories, selectedCode, onChange, {
    isSelectable = () => true,
    trigger: pickerTrigger = page.querySelector('#category-picker-trigger'),
    input: pickerInput = page.querySelector('input[name="category_code"]'),
    manual = false,
    openOnTab = false,
    onClose,
    onOpenError,
} = {}) {
    const trigger = pickerTrigger;
    const input = pickerInput;
    const picker = cloneTemplate(templates, 'category-picker').firstElementChild;
    const options = picker.querySelector('.category-picker-options');
    const back = picker.querySelector('.category-picker-back');
    const add = picker.querySelector('.category-picker-add');
    const addForm = picker.querySelector('.category-picker-add-form');
    const addCode = addForm.querySelector('.category-picker-add-code');
    const addName = addForm.elements.namedItem('name');
    const addCodeLabel = addForm.querySelector('.category-picker-add-code-label');
    const addNameLabel = addForm.querySelector('.category-picker-add-name-label');
    const addSubmit = addForm.querySelector('.category-picker-add-submit');
    const title = picker.querySelector('#category-picker-title');
    const heading = picker.querySelector('.category-picker-heading');
    const description = heading.querySelector('.category-picker-description');
    const groups = [];
    const byGroup = new Map();
    const selectableCategories = () => categories.filter(isSelectable);
    let groupCode = null;
    let activeIndex = 0;
    let optionButtons = [];
    const modal = createModal(modalTemplates, {
        trigger,
        heading,
        content: picker,
        onClose: (reason) => {
            groupCode = null;
            onClose?.(reason);
        },
    });

    for (const category of categories) {
        const code = String(category.code || '');
        if (!code) continue;
        const first = code.slice(0, 1);
        if (!byGroup.has(first)) {
            const group = { code: first, name: category.group || `대분류 ${first}` };
            byGroup.set(first, group);
            groups.push(group);
        }
    }

    const selected = () => categories.find((category) => category.code === input.value);
    const suggestedCode = () => {
        const addingGroup = groupCode === null;
        const existing = addingGroup
            ? groups.map((group) => group.code)
            : categories
                .filter((category) => String(category.code).startsWith(groupCode))
                .map((category) => String(category.code).slice(1));
        const highestDigit = Math.max(
            addingGroup ? 0 : -1,
            ...existing.filter((code) => /^\d$/.test(code)).map(Number),
        );
        if (highestDigit + 1 < 10 && (!addingGroup || highestDigit + 1 > 0)) {
            const next = String(highestDigit + 1);
            return addingGroup ? next : `${groupCode}${next}`;
        }
        const next = [...'abcdefghijklmnopqrstuvwxyz'].find((code) => !existing.includes(code));
        return next ? (addingGroup ? next : `${groupCode}${next}`) : '';
    };
    const selectableGroups = () => groups.filter((group) => group.added
        ? isSelectable({ code: group.code, name: group.name })
        : selectableCategories().some((category) => String(category.code).startsWith(group.code)));
    const choose = (code) => {
        if (groupCode === null) {
            groupCode = code;
            renderOptions();
            return;
        }
        if (!selectableCategories().some((category) => category.code === code)) return;
        input.value = code;
        const category = selected();
        if (!manual) trigger.textContent = category ? `${category.code} ${category.name}` : '소분류 선택';
        onChange(code);
        modal.close();
    };
    const renderOptions = () => {
        const entries = groupCode === null
            ? selectableGroups()
            : selectableCategories().filter((category) => String(category.code).startsWith(groupCode));
        const addingGroup = groupCode === null;
        const typeName = addingGroup ? '대분류' : '소분류';
        add.setAttribute('aria-label', `${typeName} 추가`);
        addCodeLabel.textContent = `${typeName} 코드`;
        addNameLabel.textContent = `${typeName}명`;
        addSubmit.textContent = `${typeName} 추가`;
        addForm.hidden = true;
        addCode.textContent = '';
        addName.value = '';
        const group = byGroup.get(groupCode);
        title.textContent = addingGroup
            ? '대분류 선택'
            : `소분류 선택: ${group?.name || ''} (${groupCode})`;
        description.textContent = addingGroup
            ? '대분류를 선택하거나 대분류 코드 첫 글자를 입력할 수 있습니다.'
            : `${byGroup.get(groupCode)?.name || groupCode} 대분류의 소분류를 선택할 수 있습니다. 소분류 코드 둘째 글자를 입력하면 바로 선택됩니다.`;
        back.hidden = groupCode === null;
        options.replaceChildren();
        optionButtons = [];
        activeIndex = 0;
        for (const entry of entries) {
            const button = cloneTemplate(templates, 'category-picker-option').firstElementChild;
            button.querySelector('span').textContent = entry.code;
            button.querySelector('strong').textContent = entry.name;
            button.tabIndex = optionButtons.length ? -1 : 0;
            button.onclick = () => choose(entry.code);
            button.onfocus = () => { activeIndex = optionButtons.indexOf(button); };
            optionButtons.push(button);
            options.append(button);
        }
        if (!optionButtons.length) {
            const empty = document.createElement('p');
            empty.textContent = `선택할 수 있는 ${addingGroup ? '대분류' : '소분류'}가 없습니다.`;
            options.append(empty);
        }
        if (!modal.element.hidden) {
            if (!addingGroup && !optionButtons.length) add.click();
            else (optionButtons[0] || add).focus();
        }
    };
    const open = async (requestedGroup = null) => {
        try {
            const data = await api('/api/categories/manage');
            categories.splice(0, categories.length, ...data.groups.flatMap((group) =>
                group.categories.map((category) => ({ ...category, group: group.name }))));
            groups.splice(0, groups.length, ...data.groups.map((group) => ({
                code: group.code,
                name: group.name,
                added: group.categories.length === 0,
            })));
            byGroup.clear();
            for (const group of groups) byGroup.set(group.code, group);
            groupCode = requestedGroup && selectableGroups().some((group) => group.code === requestedGroup)
                ? requestedGroup
                : null;
            modal.open();
            renderOptions();
        } catch (error) {
            await runAction(() => Promise.reject(error));
            onOpenError?.();
        }
    };

    input.value = selectedCode || '';
    if (!manual) {
        if (openOnTab) {
            let tabbing = false;
            trigger.form.addEventListener('keydown', (event) => {
                if (event.key !== 'Tab' || event.defaultPrevented || event.ctrlKey || event.metaKey || event.altKey) return;
                tabbing = true;
                setTimeout(() => { tabbing = false; }, 0);
            });
            trigger.addEventListener('focus', () => {
                if (!tabbing) return;
                tabbing = false;
                open();
            });
        }
        trigger.textContent = selectedCode
            ? `${selected()?.code || selectedCode} ${selected()?.name || ''}`.trim()
            : '계정과목 선택';
        trigger.onclick = () => open();
        trigger.onkeydown = (event) => {
            const key = shortcutKey(event);
            const group = key && selectableGroups().find((entry) => entry.code.toUpperCase() === key);
            if (group) {
                event.preventDefault();
                open(group.code);
            }
        };
    }
    back.onclick = () => { groupCode = null; renderOptions(); };
    add.onclick = () => {
        addForm.hidden = false;
        addCode.textContent = suggestedCode();
        addName.focus();
    };
    addForm.onsubmit = (event) => {
        event.preventDefault();
        const addingGroup = groupCode === null;
        const code = addCode.textContent.trim().toLowerCase();
        const name = addName.value.trim();
        const group = groupCode;
        void runAction(async () => {
            await api('/api/categories/manage', {
                method: 'POST',
                body: JSON.stringify({
                    kind: addingGroup ? 'group' : 'category',
                    ...(addingGroup ? {} : { group_code: group }),
                    code,
                    name,
                }),
            });
            if (addingGroup) {
                const entry = { code, name, added: true };
                groups.push(entry);
                byGroup.set(code, entry);
                if (isSelectable({ code, name })) groupCode = code;
            } else {
                categories.push({ code, name, group: byGroup.get(group)?.name || group });
            }
            renderOptions();
        });
    };
    addForm.querySelector('.category-picker-add-cancel').onclick = () => {
        addForm.hidden = true;
        add.focus();
    };
    modal.dialog.onkeydown = (event) => {
        if (event.isComposing || event.keyCode === 229) return;
        const editing = event.target.closest?.('input, textarea, select');
        if (event.key === 'Backspace' && !addForm.hidden) {
            if (!editing) event.preventDefault();
            return;
        }
        if (event.key === 'Backspace' && groupCode !== null
            && !event.ctrlKey && !event.metaKey && !event.altKey
            && !editing) {
            event.preventDefault();
            groupCode = null;
            renderOptions();
            return;
        }
        if (editing) return;
        if (event.key === '+' || event.code === 'NumpadAdd') {
            event.preventDefault();
            add.click();
        } else if (['ArrowDown', 'ArrowRight', 'ArrowUp', 'ArrowLeft'].includes(event.key) && optionButtons.length) {
            event.preventDefault();
            const direction = event.key === 'ArrowUp' || event.key === 'ArrowLeft' ? -1 : 1;
            activeIndex = (activeIndex + direction + optionButtons.length) % optionButtons.length;
            optionButtons[activeIndex].focus();
        } else {
            const key = shortcutKey(event);
            if (!key) return;
            const entry = groupCode === null
                ? selectableGroups().find((item) => item.code.toUpperCase() === key)
                : selectableCategories().find((item) => String(item.code).startsWith(groupCode) && String(item.code).slice(1).toUpperCase() === key);
            if (entry) {
                event.preventDefault();
                choose(entry.code);
            }
        }
    };
    const setValue = (code) => {
        input.value = code || '';
        const category = selected();
        trigger.textContent = code
            ? `${category?.code || code} ${category?.name || ''}`.trim()
            : '계정과목 선택';
        onChange(input.value);
    };
    page.append(modal.element);
    return { setValue, open, element: modal.element };
}

export function openCategoryPicker(page, templates, modalTemplates, categories, trigger, options = {}) {
    return new Promise((resolve) => {
        let selectedCode = null;
        let picker;
        picker = attachCategoryPicker(
            page,
            templates,
            modalTemplates,
            categories,
            '',
            (code) => { selectedCode = code; },
            {
                ...options,
                trigger,
                input: document.createElement('input'),
                manual: true,
                onClose: () => {
                    picker.element.remove();
                    resolve(selectedCode);
                },
                onOpenError: () => {
                    picker.element.remove();
                    resolve(selectedCode);
                },
            },
        );
        picker.open();
    });
}
