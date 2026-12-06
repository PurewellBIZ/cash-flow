export function initMarkdownView(view, { initialDelayMs = 0, linesPerSecond = 0 } = {}) {
    if (linesPerSecond <= 0) return () => {};

    let timer;
    let frame;
    let previousTime;
    let position = view.scrollTop;
    const resetTime = () => { previousTime = undefined; };
    const stop = () => {
        clearTimeout(timer);
        cancelAnimationFrame(frame);
        document.removeEventListener('visibilitychange', resetTime);
        for (const event of ['wheel', 'touchstart', 'pointerdown', 'keydown']) {
            view.removeEventListener(event, stop);
        }
    };
    const scroll = (time) => {
        if (previousTime !== undefined && !document.hidden) {
            const lineHeight = parseFloat(getComputedStyle(view).lineHeight);
            position += lineHeight * linesPerSecond * (time - previousTime) / 1000;
            view.scrollTop = position;
            if (position >= view.scrollHeight - view.clientHeight) {
                stop();
                return;
            }
        }
        previousTime = document.hidden ? undefined : time;
        frame = requestAnimationFrame(scroll);
    };
    for (const event of ['wheel', 'touchstart', 'pointerdown', 'keydown']) {
        view.addEventListener(event, stop);
    }
    document.addEventListener('visibilitychange', resetTime);
    timer = setTimeout(() => { frame = requestAnimationFrame(scroll); }, initialDelayMs);
    return stop;
}
