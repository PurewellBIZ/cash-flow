import { cloneTemplate } from '../lib.js';

export function attachItemAutocomplete(page, templates, {
    value = '',
    onChange,
    required = false,
}) {
    const container = page.querySelector('#item-autocomplete');
    const component = cloneTemplate(templates, 'item-autocomplete').firstElementChild;
    const input = component.querySelector('.item-autocomplete-input');
    const list = component.querySelector('.item-autocomplete-list');
    let templatesList = [];
    let activeIndex = 0;
    let open = false;

    const suggestions = () => {
        const query = input.value.trim().toLowerCase();
        if (!query) return [];
        return templatesList
            .filter((item) => item.title.toLowerCase().includes(query))
            .sort((a, b) => Number(!a.title.toLowerCase().startsWith(query)) -
                Number(!b.title.toLowerCase().startsWith(query)));
    };
    const render = () => {
        const items = suggestions();
        list.replaceChildren();
        const visible = open && items.length > 0;
        list.hidden = !visible;
        input.setAttribute('aria-expanded', String(visible));
        if (!visible) return;
        items.forEach((item, index) => {
            const option = document.createElement('li');
            option.className = 'item-autocomplete-option';
            option.setAttribute('role', 'option');
            option.setAttribute('aria-selected', String(index === activeIndex));
            option.textContent = item.title;
            option.onmousedown = (event) => event.preventDefault();
            option.onmousemove = () => {
                if (activeIndex === index) return;
                activeIndex = index;
                render();
            };
            option.onclick = () => select(item.title);
            list.append(option);
        });
    };
    const select = (title) => {
        input.value = title;
        onChange(title);
        open = false;
        render();
    };

    input.value = String(value ?? '');
    input.required = required;
    input.oninput = () => {
        activeIndex = 0;
        open = true;
        onChange(input.value);
        render();
    };
    input.onfocus = () => {
        open = Boolean(input.value.trim());
        render();
    };
    input.onblur = () => {
        open = false;
        render();
    };
    input.onkeydown = (event) => {
        if (event.isComposing || event.keyCode === 229) return;
        const items = suggestions();
        if (!open || !items.length) return;
        if (event.key === 'Tab' || event.key === 'Enter') {
            event.preventDefault();
            select(items[activeIndex]?.title || items[0].title);
        } else if (event.key === 'ArrowDown') {
            event.preventDefault();
            activeIndex = Math.min(activeIndex + 1, items.length - 1);
            render();
        } else if (event.key === 'ArrowUp') {
            event.preventDefault();
            activeIndex = Math.max(activeIndex - 1, 0);
            render();
        } else if (event.key === 'Escape') {
            open = false;
            render();
        }
    };
    container.replaceChildren(component);
    return {
        setValue(nextValue) {
            input.value = String(nextValue ?? '');
            render();
        },
        setTemplates(nextTemplates) {
            templatesList = nextTemplates || [];
            render();
        },
        input,
    };
}
