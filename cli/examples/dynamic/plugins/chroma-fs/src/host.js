/**
 * The browser window the library talks to. In a page this is simply `window`; tests (and hosts that embed the library in
 * something that is not a window) can point it elsewhere with `useHostWindow`, because the real `window` cannot be replaced.
 * Not part of the public API (not exported from `index.js`).
 */
let override;

/** The window in use, or `undefined` when there is none (workers, build tools). */
export function hostWindow() {
    if (override !== undefined) return override ?? undefined;
    return typeof window === "undefined" ? undefined : window;
}

/**
 * Use `target` as the window (`null` = no window at all). Returns a function that puts the previous one back.
 * @param {object | null} target
 */
export function useHostWindow(target) {
    const previous = override;
    override = target;
    return () => {
        override = previous;
    };
}
