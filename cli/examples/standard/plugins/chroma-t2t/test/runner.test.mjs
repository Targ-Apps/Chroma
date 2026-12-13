import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, writeFileSync, mkdtempSync, copyFileSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { spawn } from "node:child_process";

const fixtureDirectory = resolve(import.meta.dirname, "..", "..", "..", ".local");
mkdirSync(fixtureDirectory, { recursive: true });
const ancestor = resolve(import.meta.dirname, "..", "..", "..");
const noProjectDirectory = existsSync(join(ancestor, "chroma.json"))
    ? resolve(ancestor, "..", ".local")
    : fixtureDirectory;
mkdirSync(noProjectDirectory, { recursive: true });
const root = mkdtempSync(join(fixtureDirectory, "t2t runner "));
const runner = resolve(import.meta.dirname, "..", "node", "run-tests.mjs");
mkdirSync(join(root, "test"), { recursive: true });
writeFileSync(join(root, "chroma.json"), '{"name":"runner-fixture"}\n');
writeFileSync(join(root, "test", "pass.test.mjs"), "import test from 'node:test'; test('fixture',()=>{});\n");

function run(env = {}, cwd = root) {
    return new Promise((resolveRun) => {
        const cleanEnv = { ...process.env };
        delete cleanEnv.CHROMA_T2T_PROJECT_ROOT;
        delete cleanEnv.CHROMA_T2T_TEST_COMMAND;
        const child = spawn(process.execPath, [runner], { cwd, env: { ...cleanEnv, ...env }, stdio: "ignore" });
        child.on("error", (error) => resolveRun({ error }));
        child.on("exit", (code) => resolveRun({ code }));
    });
}

test("runs from an app root with one test worker", async () => {
    const result = await run();
    assert.equal(result.code, 0);
});

test("canonical source accepts an explicit app root", async () => {
    const result = await run({ CHROMA_T2T_PROJECT_ROOT: root }, resolve(import.meta.dirname, ".."));
    assert.equal(result.code, 0);
});

test("fails clearly when no app root is available", async () => {
    const result = await run({}, noProjectDirectory);
    assert.equal(result.code, 2);
});

test("propagates a failing test command", async () => {
    const result = await run({ CHROMA_T2T_TEST_COMMAND: "node -e process.exit(7)" });
    assert.equal(result.code, 7);
});

test("preserves quoted command and argument paths containing spaces", async () => {
    const scriptPath = join(root, "test", "command with spaces.mjs");
    writeFileSync(scriptPath, "if (process.argv[2] !== 'argument with spaces') process.exit(8);\n");
    const result = await run({ CHROMA_T2T_TEST_COMMAND: `node "${scriptPath}" "argument with spaces"` });
    assert.equal(result.code, 0);
});

test("fixture is inside the bounded workspace", () => {
    assert.equal(existsSync(join(root, "chroma.json")), true);
});

test("installed runner finds the app from its plugin directory with spaces", async () => {
    const pluginDirectory = join(root, "plugins", "chroma-t2t", "node");
    mkdirSync(pluginDirectory, { recursive: true });
    const installed = join(pluginDirectory, "run-tests.mjs");
    copyFileSync(runner, installed);
    try {
        const result = await new Promise((resolveRun) => {
            const env = { ...process.env };
            delete env.CHROMA_T2T_PROJECT_ROOT;
            delete env.CHROMA_T2T_TEST_COMMAND;
            const child = spawn(process.execPath, [installed], { cwd: pluginDirectory, env, stdio: "ignore" });
            child.on("error", (error) => resolveRun({ error }));
            child.on("exit", (code) => resolveRun({ code }));
        });
        assert.equal(result.code, 0);
    } finally {
        rmSync(root, { recursive: true, force: true });
    }
});
