// Engine benchmarks. Runs in the page opened by run.mjs; `?engine=` picks the build to measure.
const engineUrl = new URLSearchParams(location.search).get("engine") || "/pkg/chroma.js";
const chroma = await import(engineUrl);
const { e, hookState, useMemo, For, render } = chroma;

const host = document.getElementById("host");
const nextTurn = () => new Promise((resolve) => setTimeout(resolve));
const median = (list) => [...list].sort((a, b) => a - b)[Math.floor(list.length / 2)];
const rowsOf = (count, from = 0) => Array.from({ length: count }, (_, i) => ({ id: from + i, label: `row ${from + i}` }));

/** Mounts `App` alone in the page and returns the function that takes it out. */
function mount(App) {
    const box = document.createElement("div");
    host.appendChild(box);
    render(App, box);
    return () => box.remove();
}

/** Median time of `run`, with `setup` and `teardown` outside the clock. */
async function measure(times, setup, run) {
    const samples = [];
    for (let i = 0; i < times + 2; i += 1) {
        const ctx = setup(i);
        await nextTurn();
        const start = performance.now();
        run(ctx);
        const spent = performance.now() - start;
        ctx.done?.();
        if (i >= 2) samples.push(spent); // the first two warm the JIT up
    }
    return median(samples);
}

function list({ count, keyed, initial = true }) {
    const [rows, setRows] = hookState(initial ? rowsOf(count) : []);
    const [selected, setSelected] = hookState(-1);
    const done = mount(() =>
        e("div", null, e(For, { each: rows, ...(keyed ? { key: "id" } : {}) }, (row) =>
            e("p", { class: () => (selected() === row.id ? "on" : "off"), "data-id": row.id }, e("b", null, row.label), () => `${row.id}${selected() === row.id ? "*" : ""}`),
        )),
    );
    return { rows, setRows, setSelected, done: () => (setRows([]), done()) };
}

const shuffled = (items) => {
    const out = [...items];
    let seed = 7;
    for (let i = out.length - 1; i > 0; i -= 1) {
        seed = (seed * 16807) % 2147483647;
        const j = seed % (i + 1);
        [out[i], out[j]] = [out[j], out[i]];
    }
    return out;
};

const benches = {
    "create 1000 rows": () => measure(9, () => list({ count: 1000, initial: false }), (l) => l.setRows(rowsOf(1000))),
    "create 1000 rows, keyed": () => measure(9, () => list({ count: 1000, keyed: true, initial: false }), (l) => l.setRows(rowsOf(1000))),
    "append 1 to 1000, keyed": () => measure(9, () => list({ count: 1000, keyed: true }), (l) => l.setRows((r) => [...r, { id: 5000, label: "new" }])),
    "remove 1 of 1000, keyed": () => measure(9, () => list({ count: 1000, keyed: true }), (l) => l.setRows((r) => r.slice(1))),
    "swap 2 of 1000, keyed": () =>
        measure(9, () => list({ count: 1000, keyed: true }), (l) => l.setRows((r) => [r[0], r[998], ...r.slice(2, 998), r[1], r[999]])),
    "shuffle 1000, keyed": () => measure(9, () => list({ count: 1000, keyed: true }), (l) => l.setRows(shuffled)),
    "select among 1000 rows": () => measure(9, () => list({ count: 1000 }), (l) => l.setSelected(500)),
    "clear 1000 rows": () => measure(9, () => list({ count: 1000 }), (l) => l.setRows([])),
    // what a long session does: the list was replaced 20 times before the write
    "select after 20 list changes": () =>
        measure(3, () => {
            const l = list({ count: 200 });
            for (let i = 1; i <= 20; i += 1) l.setRows(rowsOf(200));
            return l;
        }, (l) => l.setSelected(50)),
    "write after 300 redraws of a page": () =>
        measure(3, () => {
            const [page, setPage] = hookState(0);
            const [value, setValue] = hookState(0);
            const done = mount(() => e("div", null, () => (page(), e("section", { title: () => value() }, ...Array.from({ length: 20 }, () => e("i", null, value))))));
            for (let i = 1; i <= 300; i += 1) setPage(i);
            return { setValue, done };
        }, (c) => c.setValue(1)),
    "10000 text updates": () =>
        measure(7, () => {
            const [value, setValue] = hookState(0);
            return { setValue, done: mount(() => e("p", null, value)) };
        }, (c) => {
            for (let i = 1; i <= 10000; i += 1) c.setValue(i);
        }),
};

/** How many times an effect-like child runs for one write that reaches it through 4 memos. Ideal: 1. */
function diamondRuns() {
    const [n, setN] = hookState(1);
    const memos = [1, 2, 3, 4].map((k) => useMemo(() => n() * k));
    let runs = 0;
    const done = mount(() => e("p", null, () => ((runs += 1), memos.reduce((sum, memo) => sum + memo(), 0))));
    runs = 0;
    setN(2);
    done();
    return runs;
}

globalThis.__bench = (async () => {
    const out = {};
    for (const [name, run] of Object.entries(benches)) {
        out[name] = Number((await run()).toFixed(2));
        host.textContent = "";
    }
    return { ms: out, diamondRuns: diamondRuns() };
})();
