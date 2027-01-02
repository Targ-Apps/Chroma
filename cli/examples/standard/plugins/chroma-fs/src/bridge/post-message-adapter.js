import { hostWindow } from "../host.js";
const CHANNEL = "chroma-fs";
let requestCounter = 0;
const bridgeStates = new WeakMap();
function nextId() {
    requestCounter += 1;
    return `${Date.now()}-${requestCounter}`;
}
function bytesToBase64(bytes) {
    let binary = "";
    for (const byte of bytes) {
        binary += String.fromCharCode(byte);
    }
    return btoa(binary);
}
function base64ToBytes(base64) {
    const binary = atob(base64);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i += 1) {
        bytes[i] = binary.charCodeAt(i);
    }
    return bytes;
}
function getTargetWindow() {
    const win = hostWindow();
    if (!win) {
        throw new Error("postMessage bridge requires a browser environment.");
    }
    return win.parent;
}
function getBridgeState(sourceWindow) {
    const existing = bridgeStates.get(sourceWindow);
    if (existing)
        return existing;
    const state = { pending: new Map() };
    sourceWindow.addEventListener("message", (event) => {
        if (event.source !== sourceWindow.parent)
            return;
        const data = event.data;
        if (!data ||
            data.channel !== CHANNEL ||
            typeof data.id !== "string" ||
            data.id.length === 0 ||
            typeof data.ok !== "boolean") {
            return;
        }
        const request = state.pending.get(data.id);
        if (!request || (request.targetOrigin !== "*" && event.origin !== request.targetOrigin)) {
            return;
        }
        state.pending.delete(data.id);
        clearTimeout(request.timeout);
        if (data.ok) {
            request.resolve(data.result);
        }
        else {
            request.reject(new Error(data.error ?? "Chroma-Fs bridge request failed."));
        }
    });
    bridgeStates.set(sourceWindow, state);
    return state;
}
export function createPostMessageAdapter(options = {}) {
    const { targetOrigin = "*", timeoutMs = 10_000 } = options;
    if (!Number.isFinite(timeoutMs) || timeoutMs <= 0) {
        throw new RangeError("postMessage bridge timeoutMs must be a finite number greater than 0.");
    }
    const sourceWindow = hostWindow() ?? null;
    const state = sourceWindow ? getBridgeState(sourceWindow) : null;
    function send(op, args = {}) {
        const id = nextId();
        const message = { channel: CHANNEL, id, op, args };
        return new Promise((resolve, reject) => {
            const timeout = setTimeout(() => {
                if (!state?.pending.delete(id))
                    return;
                reject(new Error(`Chroma-Fs bridge request timed out after ${timeoutMs} ms (${op}).`));
            }, timeoutMs);
            state?.pending.set(id, {
                resolve: (value) => resolve(value),
                reject,
                targetOrigin,
                timeout,
            });
            try {
                getTargetWindow().postMessage(message, targetOrigin);
            }
            catch (error) {
                state?.pending.delete(id);
                clearTimeout(timeout);
                reject(error instanceof Error ? error : new Error(String(error)));
            }
        });
    }
    return {
        async readFile(path) {
            const base64 = await send("readFile", { path });
            return base64ToBytes(base64);
        },
        async readTextFile(path) {
            return send("readTextFile", { path });
        },
        async writeFile(path, data) {
            await send("writeFile", { path, data: bytesToBase64(data) });
        },
        async writeTextFile(path, data) {
            await send("writeTextFile", { path, data });
        },
        async remove(path, options) {
            await send("remove", {
                path,
                recursive: options?.recursive ?? false,
            });
        },
        async exists(path) {
            return send("exists", { path });
        },
        async readDir(path) {
            return send("readDir", { path });
        },
        async mkdir(path, options) {
            await send("mkdir", {
                path,
                recursive: options?.recursive ?? false,
            });
        },
        async stat(path) {
            return send("stat", { path });
        },
    };
}
export function isInIframe() {
    const win = hostWindow();
    if (!win) {
        return false;
    }
    try {
        return win.parent !== win;
    }
    catch {
        return true;
    }
}
export function hasTauriRuntime() {
    const globals = hostWindow();
    if (!globals) {
        return false;
    }
    return Boolean(globals.__TAURI__ || globals.__TAURI_INTERNALS__);
}
