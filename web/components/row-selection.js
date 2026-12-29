import { api, money, primaryModifier, runAction } from '../lib.js';
import { openCategoryPicker } from './category-picker.js';
import { attachItemAutocomplete } from './item-autocomplete.js';
import { createModal } from './modal.js';

export function rangeIndexes(start, end) {
    const first = Math.min(start, end);
    return Array.from({ length: Math.abs(end - start) + 1 }, (_, index) => first + index);
}

export function toggleIndex(selected, index) {
    const next = new Set(selected);
    if (next.has(index)) next.delete(index);
    else next.add(index);
    return next;
}

export function nextSelection(selected, index, anchor, { control = false, shift = false } = {}) {
    if (control) return toggleIndex(selected, index);
    if (shift) return new Set(rangeIndexes(anchor ?? index, index));
    return new Set([index]);
}

function openTextEditor(field, trigger, modalTemplates, itemTemplates, items) {
    return new Promise((resolve) => {
        const labelText = field === 'title' ? '품목' : '메모';
        const heading = document.createElement('h2');
        heading.id = 'bulk-text-title';
        heading.textContent = `${labelText} 한 번에 바꾸기`;
        const form = document.createElement('form');
        form.className = 'box';
        const label = document.createElement('label');
        label.textContent = labelText;
        form.append(label);
        let input;
        if (field === 'title') {
            const container = document.createElement('div');
            container.id = 'item-autocomplete';
            label.append(container);
            const autocomplete = attachItemAutocomplete(form, itemTemplates, {
                required: true,
                onChange: () => input.setCustomValidity(''),
            });
            autocomplete.setTemplates(items);
            input = autocomplete.input;
        } else {
            input = document.createElement('textarea');
            input.rows = 3;
            input.title = '메모에 #해시태그를 쓸 수 있습니다. 예: #여행';
            label.append(input);
        }
        const submit = document.createElement('button');
        submit.className = 'go';
        submit.textContent = '확인';
        form.append(submit);
        let value = null;
        const modal = createModal(modalTemplates, {
            trigger,
            heading,
            content: form,
            onClose: () => {
                modal.element.remove();
                resolve(value);
            },
        });
        form.onsubmit = (event) => {
            event.preventDefault();
            if (field === 'title' && !input.value.trim()) {
                input.setCustomValidity('품목을 입력해야 합니다.');
                input.reportValidity();
                return;
            }
            value = field === 'title' ? input.value.trim() : input.value;
            modal.close();
        };
        document.querySelector('#app').append(modal.element);
        modal.open();
        input.focus();
    });
}

function openCardPicker(cards, trigger, modalTemplates) {
    return new Promise((resolve) => {
        const heading = document.createElement('h2');
        heading.textContent = '결제 카드 선택';
        const form = document.createElement('form');
        form.className = 'box';
        const label = document.createElement('label');
        label.textContent = '카드';
        const select = document.createElement('select');
        select.required = true;
        const placeholder = document.createElement('option');
        placeholder.value = '';
        placeholder.textContent = '카드 선택';
        placeholder.disabled = true;
        placeholder.selected = true;
        select.append(placeholder);
        for (const card of cards) {
            const option = document.createElement('option');
            option.value = String(card.id);
            option.textContent = [card.company, card.name].filter(Boolean).join(' - ');
            select.append(option);
        }
        label.append(select);
        form.append(label);
        const submit = document.createElement('button');
        submit.className = 'go';
        submit.textContent = '메모에 추가';
        form.append(submit);
        let cardId = null;
        const modal = createModal(modalTemplates, {
            trigger,
            heading,
            content: form,
            onClose: () => {
                modal.element.remove();
                resolve(cardId);
            },
        });
        form.onsubmit = (event) => {
            event.preventDefault();
            if (!select.value) {
                select.reportValidity();
                return;
            }
            cardId = select.value;
            modal.close();
        };
        document.querySelector('#app').append(modal.element);
        modal.open();
        select.focus();
    });
}

async function openLinked(screen, link) {
    const focus = { screen, id: link.id, date: link.date };
    globalThis.linkedFocus = focus;
    try {
        await window.go(screen, link.owner || '');
        const row = document.querySelector(`tr.ledger-row[data-id="${focus.id}"]`);
        if (!row) throw Error('대상 거래를 목록에서 찾지 못했습니다.');
        row.scrollIntoView({ block: 'center' });
        row.click();
    } finally {
        if (globalThis.linkedFocus === focus) globalThis.linkedFocus = null;
    }
}

export function attachRowSelection(body, {
    onSingleSelect,
    categories,
    categoryTemplates,
    modalTemplates,
    itemTemplates,
    items,
    kind,
    rowsById,
    ownerId = null,
    onUpdated,
    onSelectionChange = () => {},
    isSelectable,
    contextActions = [],
    onDuplicate = null,
}) {
    const rows = [...body.querySelectorAll('tr.ledger-row')];
    const rowIndexes = new Map(rows.map((row, index) => [row, index]));
    let selected = new Set(rows.flatMap((row, index) => row.classList.contains('selected') ? [index] : []));
    let anchor = selected.values().next().value ?? null;
    let drag = null;
    let suppressClick = false;
    let menuTarget = null;
    const menu = document.createElement('div');
    menu.className = 'bulk-context-menu';
    menu.setAttribute('role', 'menu');
    menu.hidden = true;
    const menuItem = document.createElement('button');
    menuItem.type = 'button';
    menuItem.setAttribute('role', 'menuitem');
    menuItem.textContent = '계정과목 한 번에 바꾸기';
    menu.append(menuItem);
    const textItems = ['memo', 'title'].map((field) => {
        const button = document.createElement('button');
        button.type = 'button';
        button.setAttribute('role', 'menuitem');
        button.textContent = `${field === 'memo' ? '메모' : '품목'} 한 번에 바꾸기`;
        menu.append(button);
        return [field, button];
    });
    const cardMemoItem = ['ledger', 'account_entry'].includes(kind) ? document.createElement('button') : null;
    if (cardMemoItem) {
        cardMemoItem.type = 'button';
        cardMemoItem.setAttribute('role', 'menuitem');
        cardMemoItem.textContent = '메모에 결제 카드 이름 추가';
        menu.append(cardMemoItem);
    }
    const sumOptions = kind === 'card_charge'
        ? [['선택항목 합산', ['amount', 'fee'], []]]
        : kind === 'account_entry'
            ? [['선택한 입금만 합산', ['deposit'], []], ['선택한 출금만 합산', ['withdrawal'], []], ['선택항목 합산', ['deposit'], ['withdrawal']]]
            : [['선택한 수입만 합산', ['income'], []], ['선택한 지출만 합산', ['expense'], []], ['선택항목 합산', ['income'], ['expense']]];
    for (const [label, addFields, subtractFields] of sumOptions) {
        const button = document.createElement('button');
        button.type = 'button';
        button.setAttribute('role', 'menuitem');
        button.textContent = label;
        menu.append(button);
        button.onclick = () => {
            const ids = selectedIds();
            const trigger = menuTarget;
            closeMenu();
            if (!ids.length) return;
            runAction(async () => {
                let total = 0n;
                for (const id of ids) {
                    const row = rowsById.get(id);
                    for (const field of addFields) total += BigInt(row[field]);
                    for (const field of subtractFields) total -= BigInt(row[field]);
                }
                const heading = document.createElement('h2');
                heading.id = 'selection-sum-title';
                heading.textContent = label;
                const content = document.createElement('div');
                const count = document.createElement('p');
                count.textContent = `${ids.length}개 항목`;
                const result = document.createElement('div');
                result.className = 'selection-sum-result';
                const input = document.createElement('input');
                input.type = 'text';
                input.readOnly = true;
                input.value = money(total);
                input.setAttribute('aria-label', '합산 결과');
                const copy = document.createElement('button');
                copy.type = 'button';
                copy.textContent = '복사';
                const message = document.createElement('p');
                message.setAttribute('role', 'status');
                copy.onclick = async () => {
                    try {
                        if (!navigator.clipboard?.writeText) throw Error('클립보드를 사용할 수 없습니다.');
                        await navigator.clipboard.writeText(input.value);
                        message.textContent = '복사했습니다.';
                    } catch (error) {
                        message.textContent = `복사하지 못했습니다: ${error.message}`;
                    }
                };
                result.append(input, copy);
                content.append(count, result, message);
                const modal = createModal(modalTemplates, {
                    trigger,
                    heading,
                    content,
                    onClose: () => modal.element.remove(),
                });
                document.querySelector('#app').append(modal.element);
                modal.open();
            });
        };
    }
    const actionItems = contextActions.map((action) => {
        const button = document.createElement('button');
        button.type = 'button';
        button.setAttribute('role', 'menuitem');
        button.textContent = action.label;
        menu.append(button);
        return { action, button };
    });
    const linkTargets = [['ledger', 'ledger', '가계부로 가기'], ['account', 'accounts', '통장으로 가기'], ['card', 'cards', '카드로 가기']];
    const linkItems = linkTargets.map(([target, screen, label]) => {
        const button = document.createElement('button');
        button.type = 'button';
        button.setAttribute('role', 'menuitem');
        button.textContent = label;
        button.hidden = true;
        menu.append(button);
        button.onclick = () => {
            const ids = selectedIds();
            const link = ids.length === 1 ? rowsById.get(ids[0])?.links?.[target] : null;
            closeMenu();
            if (link) runAction(() => openLinked(screen, link));
        };
        return { target, button };
    });
    const duplicateItem = onDuplicate && document.createElement('button');
    if (duplicateItem) {
        duplicateItem.type = 'button';
        duplicateItem.setAttribute('role', 'menuitem');
        duplicateItem.textContent = '새 거래로 복제';
        menu.append(duplicateItem);
    }
    body.closest('.transaction-wrap').append(menu);

    const selectedIds = () => [...selected].sort((a, b) => a - b).map((index) => rows[index].dataset.id);
    const paint = () => {
        rows.forEach((row, index) => {
            const isSelected = selected.has(index);
            row.classList.toggle('selected', isSelected);
            row.setAttribute('aria-selected', String(isSelected));
        });
        onSelectionChange(selectedIds());
    };
    const closeMenu = () => {
        menu.hidden = true;
        menuTarget = null;
        document.removeEventListener('pointerdown', closeOutside);
        document.removeEventListener('keydown', closeOnEscape);
    };
    const closeOutside = (event) => {
        if (!menu.contains(event.target)) closeMenu();
    };
    const closeOnEscape = (event) => {
        if (event.key === 'Escape') closeMenu();
    };
    const updateCategory = (ids, trigger) => runAction(async () => {
        const code = await openCategoryPicker(
            document.querySelector('#app'),
            categoryTemplates,
            modalTemplates,
            categories,
            trigger,
            { isSelectable },
        );
        if (!code) return;
        const category = categories.find((item) => item.code === code);
        if (!category) throw Error('선택한 계정과목을 찾을 수 없습니다.');
        if (!confirm(`${ids.length}개를 [${category.code} ${category.name}]으로 한 번에 업데이트 할까요?`)) return;
        await api('/api/categories/assign', {
            method: 'PUT',
            body: JSON.stringify({
                kind,
                owner_id: ownerId === null ? null : Number(ownerId),
                ids,
                category_code: code,
            }),
        });
        await onUpdated();
    });

    menuItem.onclick = () => {
        const ids = selectedIds();
        const trigger = menuTarget;
        closeMenu();
        if (ids.length) updateCategory(ids, trigger);
    };
    for (const [field, button] of textItems) {
        button.onclick = () => {
            const ids = selectedIds();
            const trigger = menuTarget;
            closeMenu();
            if (!ids.length) return;
            runAction(async () => {
                const value = await openTextEditor(field, trigger, modalTemplates, itemTemplates, items);
                if (value === null) return;
                const label = field === 'memo' ? '메모를' : '품목을';
                const warning = field === 'memo' && kind === 'ledger'
                    ? '\n기존 메모 전체가 바뀌며 기존 #태그가 삭제될 수 있습니다.' : '';
                if (!confirm(`${ids.length}개의 ${label} [${value || '빈 메모'}]으로 한 번에 업데이트 할까요?${warning}`)) return;
                await api('/api/transactions/assign-text', {
                    method: 'PUT',
                    body: JSON.stringify({
                        kind,
                        owner_id: ownerId === null ? null : Number(ownerId),
                        ids,
                        field,
                        value,
                    }),
                });
                await onUpdated();
            });
        };
    }
    if (cardMemoItem) {
        cardMemoItem.onclick = () => {
            const ids = selectedIds();
            const trigger = menuTarget;
            closeMenu();
            if (!ids.length) return;
            runAction(async () => {
                const cards = await api('/api/cards');
                if (!cards.length) throw Error('등록된 카드가 없습니다.');
                const cardId = await openCardPicker(cards, trigger, modalTemplates);
                if (!cardId) return;
                await api('/api/transactions/add-card-memo', {
                    method: 'PUT',
                    body: JSON.stringify({
                        kind,
                        owner_id: ownerId === null ? null : Number(ownerId),
                        ids,
                        card_id: Number(cardId),
                    }),
                });
                await onUpdated();
            });
        };
    }
    for (const { action, button } of actionItems) {
        button.onclick = () => {
            const ids = selectedIds();
            const trigger = menuTarget;
            closeMenu();
            if (ids.length && action.enabled(ids)) runAction(() => action.run(ids, trigger));
        };
    }
    if (duplicateItem) {
        duplicateItem.onclick = () => {
            const ids = selectedIds();
            closeMenu();
            if (ids.length === 1) onDuplicate(rowsById.get(ids[0]));
        };
    }
    body.addEventListener('click', (event) => {
        const target = event.target instanceof Element ? event.target : event.target.parentElement;
        const row = target?.closest('tr.ledger-row');
        if (!row || !body.contains(row) || target.closest('.del')) return;
        if (suppressClick) {
            event.preventDefault();
            event.stopPropagation();
            suppressClick = false;
            return;
        }
        const index = rowIndexes.get(row);
        const control = primaryModifier(event);
        const shift = event.shiftKey;
        selected = nextSelection(selected, index, anchor, { control, shift });
        anchor = shift ? anchor ?? index : index;
        paint();
        if (!control && !shift) onSingleSelect(row);
    });
    body.addEventListener('pointerdown', (event) => {
        if (event.button !== 0 || event.ctrlKey || event.metaKey || event.shiftKey) return;
        const target = event.target instanceof Element ? event.target : event.target.parentElement;
        if (target?.closest('button, input, select, textarea, a')) return;
        const row = target?.closest('tr.ledger-row');
        const index = rowIndexes.get(row);
        if (index === undefined) return;
        drag = { start: index, pointerId: event.pointerId, moved: false };
        document.addEventListener('pointermove', onPointerMove);
        document.addEventListener('pointerup', finishDrag);
        document.addEventListener('pointercancel', finishDrag);
    });
    const onPointerMove = (event) => {
        if (!drag || event.pointerId !== drag.pointerId) return;
        const row = document.elementFromPoint(event.clientX, event.clientY)?.closest('tr.ledger-row');
        const index = rowIndexes.get(row);
        if (index === undefined || index === drag.start) return;
        drag.moved = true;
        document.body.classList.add('selecting-rows');
        selected = new Set(rangeIndexes(drag.start, index));
        paint();
        event.preventDefault();
    };
    function finishDrag(event) {
        if (!drag || event.pointerId !== drag.pointerId) return;
        const moved = drag.moved;
        drag = null;
        document.removeEventListener('pointermove', onPointerMove);
        document.removeEventListener('pointerup', finishDrag);
        document.removeEventListener('pointercancel', finishDrag);
        document.body.classList.remove('selecting-rows');
        if (moved) {
            suppressClick = true;
            setTimeout(() => { suppressClick = false; }, 0);
        }
    }
    body.addEventListener('contextmenu', (event) => {
        const target = event.target instanceof Element ? event.target : event.target.parentElement;
        const row = target?.closest('tr.ledger-row');
        const index = rowIndexes.get(row);
        if (index === undefined) return;
        event.preventDefault();
        if (!selected.has(index)) {
            selected = new Set([index]);
            anchor = index;
            paint();
        }
        row.tabIndex = -1;
        menuTarget = row;
        for (const { action, button } of actionItems) {
            button.hidden = !action.enabled(selectedIds());
        }
        if (cardMemoItem) {
            const ids = selectedIds();
            cardMemoItem.hidden = !ids.length || ids.some((id) => !rowsById.get(id)?.transaction_date);
        }
        if (duplicateItem) duplicateItem.hidden = selectedIds().length !== 1;
        for (const { target, button } of linkItems) {
            const ids = selectedIds();
            button.hidden = ids.length !== 1 || !rowsById.get(ids[0])?.links?.[target];
        }
        menu.hidden = false;
        const bounds = menu.getBoundingClientRect();
        menu.style.left = `${Math.max(0, Math.min(event.clientX, window.innerWidth - bounds.width))}px`;
        menu.style.top = `${Math.max(0, Math.min(event.clientY, window.innerHeight - bounds.height))}px`;
        document.addEventListener('pointerdown', closeOutside);
        document.addEventListener('keydown', closeOnEscape);
        menuItem.focus();
    });
    paint();
}
