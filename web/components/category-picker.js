import { cloneTemplate } from '../lib.js';
import { createModal } from './modal.js';

export function requireCategory(form) {
    const code = form.elements.namedItem('category_code').value.trim();
    if (!code) {
        form.querySelector('#category-picker-trigger').focus();
        throw Error('계정과목을 선택해 주세요.');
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
} = {}) {
    const trigger = pickerTrigger;
    const input = pickerInput;
    const picker = cloneTemplate(templates, 'category-picker').firstElementChild;
    const options = picker.querySelector('.category-picker-options');
    const back = picker.querySelector('.category-picker-back');
    const title = picker.querySelector('#category-picker-title');
    const heading = picker.querySelector('.category-picker-heading');
    const description = heading.querySelector('p');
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
            const group = { code: first, name: category.group || `분류 ${first}` };
            byGroup.set(first, group);
            groups.push(group);
        }
    }

    const selected = () => categories.find((category) => category.code === input.value);
    const selectableGroups = () => groups.filter((group) =>
        selectableCategories().some((category) => String(category.code).startsWith(group.code)));
    const choose = (code) => {
        if (groupCode === null) {
            groupCode = code;
            renderOptions();
            return;
        }
        if (!selectableCategories().some((category) => category.code === code)) return;
        input.value = code;
        const category = selected();
        if (!manual) trigger.textContent = category ? `${category.code} ${category.name}` : '분류 선택';
        onChange(code);
        modal.close();
    };
    const renderOptions = () => {
        const entries = groupCode === null
            ? selectableGroups()
            : selectableCategories().filter((category) => String(category.code).startsWith(groupCode));
        title.textContent = groupCode === null ? '첫 번째 코드 선택' : '두 번째 코드 선택';
        description.textContent = groupCode === null
            ? '분류 그룹을 선택하거나 코드 첫 글자를 입력하세요.'
            : `${byGroup.get(groupCode)?.name || groupCode}에서 세부 분류를 선택하세요. 코드 둘째 글자를 입력하면 바로 선택됩니다.`;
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
            empty.textContent = '선택할 수 있는 분류가 없습니다.';
            options.append(empty);
        }
        if (!modal.element.hidden) optionButtons[0]?.focus();
    };
    const open = () => {
        groupCode = null;
        modal.open();
        renderOptions();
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
            : '분류 선택';
        trigger.onclick = open;
        trigger.onkeydown = (event) => {
            const key = shortcutKey(event);
            const group = key && selectableGroups().find((entry) => entry.code.toUpperCase() === key);
            if (group) {
                event.preventDefault();
                groupCode = group.code;
                modal.open();
                renderOptions();
            }
        };
    }
    back.onclick = () => { groupCode = null; renderOptions(); };
    modal.dialog.onkeydown = (event) => {
        if (event.key === 'Backspace' && groupCode !== null) {
            event.preventDefault();
            groupCode = null;
            renderOptions();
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
            : '분류 선택';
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
            },
        );
        picker.open();
    });
}
