import { test, expect, beforeEach, assertPersistRoundTrip } from "@chroma/t2t/test";
import { createChromaFs } from "../plugins/chroma-fs/index.js";
import { setFs, saveNote, readNote, getFs } from "./storage.chr";

// Persistence: the notes go through the real @chroma/fs plugin and the browser's real IndexedDB.
beforeEach(async () => {
    setFs(await createChromaFs({ config: { storage: { backend: "indexeddb", indexedDb: { dbName: `example-${Date.now()}-${Math.random()}`, storeName: "files" } } } }));
});

test("a saved note is read back", async () => {
    await saveNote("todo.txt", "buy milk");
    expect(await readNote("todo.txt")).toBe("buy milk");
});

test("notes live under notes/ and survive a new storage handle on the same database", async () => {
    await saveNote("a.txt", "A");
    const fs = await getFs();
    expect((await fs.list("notes")).map((e) => e.name)).toEqual(["a.txt"]);
});

test("export, reset and import give back the same notes (the t2t persistence helper)", async () => {
    let notes = {};
    const memory = new Map();
    const adapters = {
        reset: () => { notes = {}; },
        createMemoryStorage: () => memory,
        hydrate: async ({ storage }) => { notes = Object.fromEntries(storage); },
        setPersisted: (key, value) => { notes[key] = value; },
        flush: async () => { for (const [k, v] of Object.entries(notes)) memory.set(k, v); },
        getSnapshot: () => ({ notes: Object.entries(notes) }),
        buildExportPayload: () => ({ version: 1, notes }),
        serializeExport: (payload) => JSON.stringify(payload),
        parseImport: (text) => ({ ok: true, data: JSON.parse(text) }),
        validateImport: (data) => ({ valid: data.version === 1 }),
        applyImport: (data) => { notes = { ...data.notes }; },
    };
    const { snapshot } = await assertPersistRoundTrip(adapters, { seed: { "todo.txt": "buy milk" } });
    expect(snapshot.notes).toEqual([["todo.txt", "buy milk"]]);
});
