#!/usr/bin/env node
/**
 * Runs the host Chroma app's Node test suite (node --test).
 *
 * Usage (from project root with vendored plugin):
 *   node plugins/chroma-t2t/node/run-tests.mjs
 *
 * Usage from the canonical source: set CHROMA_T2T_PROJECT_ROOT to the app root.
 *   node Chroma-t2t/node/run-tests.mjs
 *
 * Set CHROMA_T2T_PROJECT_ROOT to override the detected project root.
 */
import { spawn } from "node:child_process";
import { join, resolve, parse } from "node:path";
import { existsSync } from "node:fs";

function findProjectRoot(start) {
    let current = resolve(start);
    while (true) {
        if (existsSync(join(current, "chroma.json"))) {
            return current;
        }
        if (existsSync(join(current, ".git"))) return null;
        const parent = parse(current).root === current ? current : resolve(current, "..");
        if (parent === current) return null;
        current = parent;
    }
}

const discoveredRoot = process.env.CHROMA_T2T_PROJECT_ROOT ?? findProjectRoot(process.cwd());
if (!discoveredRoot || !existsSync(join(discoveredRoot, "chroma.json"))) {
    console.error("[chroma-t2t] No se encontrÃ³ chroma.json; define CHROMA_T2T_PROJECT_ROOT apuntando a una app Chroma.");
    process.exit(2);
}
const projectRoot = resolve(discoveredRoot);
const testCommand = process.env.CHROMA_T2T_TEST_COMMAND;
const testDirs = ["test", "tests"].filter((name) => existsSync(join(projectRoot, name)));
if (testDirs.length === 0) {
    console.error("[chroma-t2t] No se encontrÃ³ test/ ni tests/ en la app.");
    process.exit(2);
}
function splitCommand(command) {
    const parts = [];
    let part = "";
    let quote = null;
    let started = false;

    for (let index = 0; index < command.length; index += 1) {
        const character = command[index];
        if (quote) {
            if (character === quote) {
                quote = null;
            } else if (character === "\\" && index + 1 < command.length &&
                (command[index + 1] === quote || command[index + 1] === "\\")) {
                part += command[++index];
            } else {
                part += character;
            }
            started = true;
        } else if (character === "'" || character === '"') {
            quote = character;
            started = true;
        } else if (/\s/.test(character)) {
            if (started) {
                parts.push(part);
                part = "";
                started = false;
            }
        } else if (character === "\\" && index + 1 < command.length &&
            (/\s/.test(command[index + 1]) || command[index + 1] === "'" || command[index + 1] === '"')) {
            part += command[++index];
            started = true;
        } else {
            part += character;
            started = true;
        }
    }

    if (quote) throw new Error("Unclosed quote in CHROMA_T2T_TEST_COMMAND");
    if (started) parts.push(part);
    return parts;
}

let commandParts;
try {
    commandParts = testCommand ? splitCommand(testCommand) : [process.execPath, "--test", "--test-concurrency=1"];
} catch (error) {
    console.error(`[chroma-t2t] ${error.message}`);
    process.exit(2);
}
if (commandParts.length === 0) {
    console.error("[chroma-t2t] CHROMA_T2T_TEST_COMMAND no puede estar vacÃ­o.");
    process.exit(2);
}
const [bin, ...args] = commandParts;

const child = spawn(bin, args, {
    cwd: projectRoot,
    stdio: "inherit",
    shell: false,
});

child.on("error", (error) => { console.error(`[chroma-t2t] ${error.message}`); process.exit(1); });
child.on("exit", (code) => {
    process.exit(code ?? 1);
});
