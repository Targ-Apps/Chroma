import { render } from "../pkg/chroma.js";
import { test, expect, mount, click, waitFor, screenshot } from "@chroma/t2t/test";
import { App } from "./App.chr";

// The whole app in a real browser page.
test("the app renders its heading and a working counter", async () => {
    const view = mount((container) => render(App, container));
    expect(view.$("h1").textContent).toBe("Chroma app");
    await click(view.$("button"));
    await waitFor(() => view.$("button").textContent === "Count: 1");
});

test("the app looks the same as the stored picture", async () => {
    mount((container) => render(App, container));
    await waitFor(() => document.querySelector("[data-t2t-mount] button"));
    await screenshot("app-initial");
});
