// Like example/index.html, build the view with e(), render() and hookState().
// A new document and Wasm instance per sample keep old subscriptions out of it.
import init, { e, For, hookState, render } from "./chroma.js";

const count = 1000;
const passes = 20;

function check(condition, message) {
    if (!condition) throw new Error(message);
}

function time(action) {
    const start = performance.now();
    action();
    return performance.now() - start;
}

export async function run() {
    const { memory } = await init();
    const root = document.getElementById("app");
    const [rows, setRows] = hookState([]);
    const before = memory.buffer.byteLength;
    const data = Array.from({ length: count }, (_, i) => {
        const id = i + 1;
        const [label, setLabel] = hookState(String(id));
        return { id, label, setLabel };
    });

    render(() => e("div", null, e(For, {
        each: rows,
        key: "id",
        children: row => e("span", { "data-id": row.id }, row.label),
    })), root);

    const create = time(() => setRows(data));
    const nodes = root.querySelectorAll("[data-id]");
    check(nodes.length === count, "initial row count");

    // Amortize the timer resolution. Every pass changes exactly 100 labels.
    const update = time(() => {
        for (let pass = 0; pass < passes; ++pass) {
            for (let i = 9; i < count; i += 10) data[i].setLabel(String(-pass));
        }
    }) / passes;
    for (const [i, node] of nodes.entries()) {
        const expected = (i + 1) % 10 === 0 ? 1 - passes : i + 1;
        check(node.textContent === String(expected), "updated label at " + i);
    }

    const reversed = data.slice().reverse();
    const reorder = time(() => setRows(reversed));
    const moved = root.querySelectorAll("[data-id]");
    check(moved.length === count, "row count after reorder");
    for (const [i, node] of moved.entries()) {
        check(node === nodes[count - 1 - i], "lost DOM identity at " + i);
    }
    const remove = time(() => setRows([]));
    check(!root.querySelector("[data-id]"), "rows left after removal");

    return {
        create_ms: create,
        update_100_ms: update,
        reverse_ms: reorder,
        remove_ms: remove,
        wasm_growth_bytes: memory.buffer.byteLength - before,
    };
}
