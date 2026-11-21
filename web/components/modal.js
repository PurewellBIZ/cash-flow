import { cloneTemplate } from '../lib.js';

export function createModal(templates, { trigger, heading, content, beforeClose, onClose }) {
    const element = cloneTemplate(templates, 'modal').firstElementChild;
    const dialog = element.querySelector('.modal-dialog');
    const closeButton = element.querySelector('.modal-close');
    const title = heading.matches('h2') ? heading : heading.querySelector('h2');
    dialog.setAttribute('aria-labelledby', title.id);
    element.querySelector('.modal-heading').append(heading);
    element.querySelector('.modal-content').append(content);
    let lastFocused = closeButton;

    const close = (reason = 'action') => {
        if (beforeClose && !beforeClose(reason)) return;
        element.hidden = true;
        onClose?.(reason);
        trigger.focus();
    };
    closeButton.onclick = () => close('button');
    element.onmousedown = (event) => {
        if (event.target === element) event.preventDefault();
    };
    dialog.addEventListener('focusin', (event) => { lastFocused = event.target; });
    dialog.addEventListener('click', () => {
        if (!element.hidden && !dialog.contains(document.activeElement)) {
            (dialog.contains(lastFocused) ? lastFocused : closeButton).focus();
        }
    });
    dialog.addEventListener('keydown', (event) => {
        if (event.isComposing || event.keyCode === 229) return;
        if (event.key === 'Escape') {
            event.preventDefault();
            close('escape');
        } else if (event.key === 'Tab') {
            const focusable = [...dialog.querySelectorAll('button, input, select, textarea, a[href], [tabindex]')]
                .filter((item) => item.tabIndex >= 0 && !item.matches(':disabled') && item.getClientRects().length);
            if (!focusable.length) {
                event.preventDefault();
                return;
            }
            const index = focusable.indexOf(document.activeElement);
            if (event.shiftKey && index <= 0) {
                event.preventDefault();
                focusable[focusable.length - 1].focus();
            } else if (!event.shiftKey && (index === -1 || index === focusable.length - 1)) {
                event.preventDefault();
                focusable[0].focus();
            }
        }
    });

    return {
        element,
        dialog,
        open() {
            element.hidden = false;
            closeButton.focus();
        },
        close,
    };
}
