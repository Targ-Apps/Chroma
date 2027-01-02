#!/usr/bin/env node
// Engine benchmarks in headless Firefox (never Chromium). Needs Node 22+ and Firefox; no packages.
//
//   node bench/run.mjs                        measures pkg/
//   node bench/run.mjs --engine <dir>         measures the build in <dir> (a copy of another pkg/)
//   node bench/run.mjs --compare <dir>        measures <dir> and pkg/, and prints both
//   --rounds <n>                              fresh pages per build, alternated (default 3); the best of them counts
//   --out <file>                              also writes the result as JSON
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const here = import.meta.dirname;
const current = path.resolve(here, "..", "pkg");
const builds = flag("compare") ? { before: path.resolve(flag("compare")), after: current } : { engine: path.resolve(flag("engine", current)) };

const TYPES = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };
const server = createServer(async (req, res) => {
    const [, first, ...rest] = new URL(req.url, "http://x").pathname.split("/");
    const root = first === "bench" ? here : builds[first];
    const file = root && path.join(root, path.basename(rest.join("/")));
    try {
        const body = await readFile(file);
        res.writeHead(200, { "Content-Type": TYPES[path.extname(file)] ?? "text/plain", "Cache-Control": "no-store" }).end(body);
    } catch {
        res.writeHead(404).end();
    }
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const origin = `http://127.0.0.1:${server.address().port}`;

const profile = await mkdtemp(path.join(tmpdir(), "chroma-bench-"));
await writeFile(path.join(profile, "user.js"), 'user_pref("privacy.reduceTimerPrecision", false);\n'); // without it the clock only counts whole milliseconds
const port = 9300 + Math.floor(Math.random() * 600);
const firefox = spawn(process.env.FIREFOX_BIN || "firefox", ["--headless", "--no-remote", "--remote-debugging-port", String(port), "--profile", profile], { stdio: "ignore" });

async function connect() {
    for (let i = 0; i < 80; i += 1) {
        try {
            return await new Promise((resolve, reject) => {
                const ws = new WebSocket(`ws://127.0.0.1:${port}/session`);
                ws.onopen = () => resolve(ws);
                ws.onerror = reject;
            });
        } catch {
            await new Promise((resolve) => setTimeout(resolve, 250));
        }
    }
    throw new Error("Firefox did not answer");
}

try {
    const ws = await connect();
    const pending = new Map();
    let id = 0;
    ws.onmessage = ({ data }) => {
        const message = JSON.parse(data);
        const waiting = pending.get(message.id);
        if (!waiting) return;
        pending.delete(message.id);
        if (message.type === "error") waiting.reject(new Error(message.message));
        else waiting.resolve(message.result);
    };
    const send = (method, params = {}) =>
        new Promise((resolve, reject) => {
            pending.set((id += 1), { resolve, reject });
            ws.send(JSON.stringify({ id, method, params }));
        });
    await send("session.new", { capabilities: {} });

    const results = Object.fromEntries(Object.keys(builds).map((name) => [name, []]));
    for (let round = 0; round < Number(flag("rounds", 3)); round += 1) {
        for (const name of Object.keys(builds)) {
            const { context } = await send("browsingContext.create", { type: "tab" });
            await send("browsingContext.navigate", { context, url: `${origin}/bench/index.html?engine=/${name}/chroma.js`, wait: "complete" });
            const answer = await send("script.evaluate", {
                expression: "(async () => { while (!globalThis.__bench) await new Promise((r) => setTimeout(r, 50)); return JSON.stringify(await globalThis.__bench); })()",
                target: { context },
                awaitPromise: true,
            });
            if (answer.type === "exception") throw new Error(answer.exceptionDetails.text);
            results[name].push(JSON.parse(answer.result.value));
            await send("browsingContext.close", { context });
        }
    }
    const summary = {};
    for (const [name, rounds] of Object.entries(results)) {
        const ms = Object.fromEntries(Object.keys(rounds[0].ms).map((bench) => [bench, Math.min(...rounds.map((r) => r.ms[bench]))]));
        summary[name] = { ms, diamondRuns: rounds[0].diamondRuns };
    }
    const names = Object.keys(summary);
    for (const bench of Object.keys(summary[names[0]].ms)) console.log(bench.padEnd(36), ...names.map((name) => `${summary[name].ms[bench].toFixed(2).padStart(10)} ms`));
    console.log("runs for one write through 4 memos".padEnd(36), ...names.map((name) => `${String(summary[name].diamondRuns).padStart(10)}   `));
    if (flag("out")) await writeFile(flag("out"), `${JSON.stringify(summary, null, 2)}\n`);
    ws.close();
} finally {
    firefox.kill("SIGTERM");
    server.close();
    server.closeAllConnections();
    await new Promise((resolve) => setTimeout(resolve, 400));
    firefox.kill("SIGKILL");
    await rm(profile, { recursive: true, force: true, maxRetries: 3 }).catch(() => {});
}
