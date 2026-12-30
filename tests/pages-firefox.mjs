// Run from the engine root after building the web package (see CONTRIBUTING.md).
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";
import { createInterface } from "node:readline";
import test from "node:test";

test("pages navigates across real Firefox documents", { timeout: 60_000 }, async (t) => {
  const pkg = process.argv[2] ?? "pkg";
  const html = await readFile(new URL("./pages.html", import.meta.url));
  const js = await readFile(join(pkg, "chroma.js"));
  const wasm = await readFile(join(pkg, "chroma_bg.wasm"));
  const documents = [];
  const server = createServer((req, res) => {
    if (req.method === "POST" && req.url === "/mounted") {
      let state = "";
      req.setEncoding("utf8");
      req.on("data", chunk => { state += chunk; });
      req.on("end", () => {
        res.writeHead(204).end();
        server.emit("mounted", state);
      });
      return;
    }
    if (req.url === "/chroma.js") return res.writeHead(200, { "Content-Type": "text/javascript" }).end(js);
    if (req.url === "/chroma_bg.wasm") return res.writeHead(200, { "Content-Type": "application/wasm" }).end(wasm);
    if (req.headers["sec-fetch-dest"] !== "document") return res.writeHead(404).end();
    documents.push(req.url);
    res.writeHead(200, { "Content-Type": "text/html", "Cache-Control": "no-store" }).end(html);
  });
  server.listen(0, "127.0.0.1");
  t.after(() => server.close());
  await once(server, "listening");

  const driver = spawn(process.env.GECKODRIVER || "geckodriver", ["--port", "0"], {
    stdio: ["ignore", "pipe", "inherit"], windowsHide: true,
  });
  t.after(() => driver.kill());
  await once(driver, "spawn");
  const output = createInterface({ input: driver.stdout });
  const [line] = await once(output, "line");
  const [, port] = /Listening on 127\.0\.0\.1:(\d+)/.exec(line) ?? [];
  assert.ok(port, "geckodriver failed to start: " + line);

  async function command(path, body) {
    const response = await fetch(`http://127.0.0.1:${port}/session${path}`, {
      method: body ? "POST" : "DELETE",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(30_000),
    });
    const { value } = await response.json();
    assert.ok(response.ok, value?.message);
    return value;
  }

  const firefox = { args: ["-headless"], binary: process.env.FIREFOX_BIN };
  const { sessionId } = await command("", {
    capabilities: { alwaysMatch: { "moz:firefoxOptions": firefox } },
  });
  const session = "/" + sessionId;
  try {
    async function navigate(id) {
      if (!id) {
        return command(session + "/url", { url: `http://127.0.0.1:${server.address().port}/` });
      }
      const element = await command(session + "/element", { using: "css selector", value: "#" + id });
      const key = element["element-6066-11e4-a52e-4f735466cecf"]; // W3C WebDriver element identifier
      return command(session + "/element/" + key + "/click", {});
    }

    async function visit(id, path, screen = path, params = {}, query = {}, hash = "") {
      const [[body]] = await Promise.all([
        once(server, "mounted", { signal: AbortSignal.timeout(10_000) }),
        navigate(id),
      ]);
      const state = JSON.parse(body);
      assert.equal(state.error, undefined, state.error);
      const { length, ...actual } = state;
      const props = { path, params, query, hash };
      assert.deepEqual(actual, { ...props, mounted: [props], screen });
      return length;
    }

    await visit(null, "/");
    const length = await visit("simple", "/about");
    assert.equal(await visit("nested", "/docs/api"), length, "replace must preserve history length");
    await visit("dynamic", "/blog/hello", "/blog/:slug", { slug: "hello" }, { from: "api docs" }, "#comments");
    await visit("link", "/contact");
    await visit("fragment", "/contact", "/contact", {}, {}, "#comments");
    assert.deepEqual(documents, ["/", "/about", "/docs/api", "/blog/hello?from=api+docs", "/contact", "/contact"]);
  } finally {
    await command(session);
  }
});
