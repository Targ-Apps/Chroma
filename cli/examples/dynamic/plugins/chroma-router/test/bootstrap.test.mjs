import test from "node:test";
import assert from "node:assert/strict";
import { bootstrapRouter, createRouter, filePathToRoute, parseRoutesManifest } from "../index.js";

const moduleUrl = `data:text/javascript,${encodeURIComponent(`
  export async function GET(req) {
    return { status: 200, params: req.params, query: req.query };
  }
  export async function POST(req) {
    return { status: 201, body: req.body, query: req.query };
  }
  export async function CUSTOM(req, operation) {
    return { status: 200, operation, body: req.body };
  }
`)}`;

function withWindow(fetchImpl, callback) {
  const previousWindow = globalThis.window;
  globalThis.window = {
    location: { origin: "http://localhost" },
    fetch: fetchImpl,
  };
  return Promise.resolve()
    .then(callback)
    .finally(() => {
      if (previousWindow === undefined) delete globalThis.window;
      else globalThis.window = previousWindow;
    });
}

const manifest = {
  routes: [{ path: "/users/:id", module: moduleUrl }],
};

test("bootstrapRouter hijacks API fetch and passes other paths to native fetch", async () => {
  const nativeCalls = [];
  await withWindow(async (input, init) => {
    nativeCalls.push([input, init]);
    return new Response("native");
  }, async () => {
    const router = await bootstrapRouter({ manifest });
    assert.equal(router.routes.length, 1);

    const response = await window.fetch("/api/users/42?active=yes");
    assert.equal(response.status, 200);
    assert.deepEqual(await response.json(), {
      status: 200,
      params: { id: "42" },
      query: { active: "yes" },
    });

    const nativeResponse = await window.fetch("/assets/app.js");
    assert.equal(await nativeResponse.text(), "native");
    assert.equal(nativeCalls.length, 1);
    assert.equal(nativeCalls[0][0], "/assets/app.js");
  });
});

test("bootstrapRouter leaves fetch untouched when hijackFetch is false", async () => {
  const nativeFetch = async () => new Response("native");
  await withWindow(nativeFetch, async () => {
    const router = await bootstrapRouter({ manifest, hijackFetch: false });
    assert.equal(router.routes.length, 1);
    assert.equal(window.fetch, nativeFetch);
  });
});

test("hijackFetch is idempotent and dispose restores the exact fetch function", async () => {
  await withWindow(async () => new Response("native"), async () => {
    const originalFetch = window.fetch;
    const router = createRouter();
    router.registerRoute("/api/items", { GET: async () => ({ source: "router" }) });

    router.hijackFetch();
    const wrapper = window.fetch;
    router.hijackFetch();
    assert.equal(window.fetch, wrapper);
    assert.equal((await window.fetch("/api/items")).status, 200);

    router.dispose();
    assert.equal(window.fetch, originalFetch);
    router.dispose();
    assert.equal(window.fetch, originalFetch);
  });
});

test("multiple routers share a wrapper and dispose independently", async () => {
  await withWindow(async () => new Response("native"), async () => {
    const originalFetch = window.fetch;
    const first = createRouter();
    const second = createRouter();
    first.registerRoute("/api/first", { GET: async () => ({ source: "first" }) });
    second.registerRoute("/api/second", { GET: async () => ({ source: "second" }) });

    first.hijackFetch();
    const wrapper = window.fetch;
    second.hijackFetch();
    assert.equal(window.fetch, wrapper);

    first.dispose();
    assert.deepEqual(await (await window.fetch("/api/second")).json(), { source: "second" });
    assert.equal(window.fetch, wrapper);
    second.dispose();
    assert.equal(window.fetch, originalFetch);
  });
});

test("re-hijack after a third-party wrapper delegates once and dispose preserves replacements", async () => {
  await withWindow(async () => new Response("native"), async () => {
    let nativeCalls = 0;
    window.fetch = async () => {
      nativeCalls += 1;
      return new Response("native");
    };
    const router = createRouter();
    router.registerRoute("/api/local", { GET: async () => ({ source: "router" }) });
    router.hijackFetch();
    const firstWrapper = window.fetch;

    let thirdPartyCalls = 0;
    const thirdPartyFetch = async (...args) => {
      thirdPartyCalls += 1;
      return firstWrapper(...args);
    };
    window.fetch = thirdPartyFetch;
    router.hijackFetch();
    const secondWrapper = window.fetch;
    assert.notEqual(secondWrapper, thirdPartyFetch);

    assert.deepEqual(await (await window.fetch("/api/local")).json(), { source: "router" });
    assert.equal(thirdPartyCalls, 0);
    assert.equal((await window.fetch("/assets/app.js")).status, 200);
    assert.equal(thirdPartyCalls, 1);
    assert.equal(nativeCalls, 1);

    router.dispose();
    assert.equal(window.fetch, thirdPartyFetch);
    assert.equal((await window.fetch("/assets/after-dispose.js")).status, 200);
    assert.equal(nativeCalls, 2);

    router.hijackFetch();
    const anotherWrapper = window.fetch;
    const laterThirdPartyFetch = async () => new Response("third party");
    window.fetch = laterThirdPartyFetch;
    router.dispose();
    assert.notEqual(window.fetch, anotherWrapper);
    assert.equal(window.fetch, laterThirdPartyFetch);
  });
});

test("hijackFetch and dispose are safe without a browser window", () => {
  const previousWindow = globalThis.window;
  delete globalThis.window;
  try {
    const router = createRouter();
    router.registerRoute("/api/ssr", { GET: async () => ({ source: "router" }) });
    assert.doesNotThrow(() => router.hijackFetch());
    assert.doesNotThrow(() => router.dispose());
  } finally {
    if (previousWindow === undefined) delete globalThis.window;
    else globalThis.window = previousWindow;
  }
});

test("route paths and manifests preserve parameter names and module URLs", () => {
  assert.equal(filePathToRoute("users/[id]/GET.js"), "/api/users/:id");
  assert.equal(filePathToRoute("users/[id]/UNKNOWN.js"), null);
  assert.deepEqual(parseRoutesManifest(manifest), manifest.routes);
});

test("dispatch returns 404 for missing paths and 405 for unsupported methods", async () => {
  const router = createRouter();
  router.registerRoute("/api/users/:id", { GET: async () => ({ status: 200 }) });
  assert.deepEqual(await router.dispatch("GET", "/api/missing"), { status: 404, error: "Not Found" });
  assert.equal((await router.dispatch("POST", "/api/users/42")).status, 405);
  assert.equal((await router.dispatch("TRACE", "/api/users/42")).status, 405);
});

test("static routes beat parameter routes regardless of registration order", async () => {
  for (const register of [
    (router) => {
      router.registerRoute("/api/users/:id", { GET: async (req) => ({ source: "dynamic", id: req.params.id }) });
      router.registerRoute("/api/users/me", { GET: async () => ({ source: "static" }) });
    },
    (router) => {
      router.registerRoute("/api/users/me", { GET: async () => ({ source: "static" }) });
      router.registerRoute("/api/users/:id", { GET: async (req) => ({ source: "dynamic", id: req.params.id }) });
    },
  ]) {
    const router = createRouter();
    const warnings = [];
    const originalWarn = console.warn;
    console.warn = (...args) => warnings.push(args.join(" "));
    try {
      register(router);
    } finally {
      console.warn = originalWarn;
    }
    assert.deepEqual(await router.dispatch("GET", "/api/users/me"), { source: "static" });
    assert.equal(warnings.length, 1);
    assert.match(warnings[0], /Overlapping routes/);
  }
});

test("route literals escape regex metacharacters and preserve method handlers", async () => {
  const router = createRouter();
  router.registerRoute("/api/v1.0/(users)+$", {
    GET: async () => ({ source: "get" }),
    POST: async () => ({ source: "post" }),
  });

  assert.deepEqual(await router.dispatch("GET", "/api/v1.0/(users)+$"), { source: "get" });
  assert.deepEqual(await router.dispatch("POST", "/api/v1.0/(users)+$"), { source: "post" });
  assert.deepEqual(await router.dispatch("GET", "/api/v1x0/users+"), { status: 404, error: "Not Found" });
});

test("equal-specificity overlapping parameter routes retain registration order", async () => {
  const router = createRouter();
  const warnings = [];
  const originalWarn = console.warn;
  console.warn = (...args) => warnings.push(args.join(" "));
  try {
    router.registerRoute("/api/:first/users", { GET: async (req) => ({ id: req.params.first }) });
    router.registerRoute("/api/:second/users", { GET: async (req) => ({ id: req.params.second }) });
  } finally {
    console.warn = originalWarn;
  }

  assert.deepEqual(await router.dispatch("GET", "/api/42/users"), { id: "42" });
  assert.equal(warnings.length, 1);
  assert.match(warnings[0], /Overlapping routes/);
});

test("bootstrapRouter parses JSON body and passes CUSTOM operation through hijacked fetch", async () => {
  await withWindow(async () => new Response("native"), async () => {
    await bootstrapRouter({ manifest });
    const post = await window.fetch("/api/users/42?page=3", {
      method: "POST",
      body: JSON.stringify({ name: "Ada" }),
    });
    assert.equal(post.status, 201);
    assert.deepEqual(await post.json(), {
      status: 201,
      body: { name: "Ada" },
      query: { page: "3" },
    });

    const custom = await window.fetch("/api/users/42", {
      method: "CUSTOM",
      headers: { "X-Custom-Operation": "archive" },
      body: JSON.stringify({ reason: "duplicate" }),
    });
    assert.equal(custom.status, 200);
    assert.deepEqual(await custom.json(), {
      status: 200,
      operation: "archive",
      body: { reason: "duplicate" },
    });

    const unsupported = await window.fetch("/api/users/42", { method: "PUT" });
    assert.equal(unsupported.status, 405);
    assert.match((await unsupported.json()).error, /Method PUT Not Allowed/);
  });
});
