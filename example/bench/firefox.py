"""Measure the Chroma example in Firefox using only the Python standard library."""

import argparse
from contextlib import contextmanager
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import re
from statistics import mean, median, stdev
import subprocess
from threading import Thread
from urllib.error import HTTPError
from urllib.request import build_opener, ProxyHandler, Request


HERE = Path(__file__).resolve().parent
PAGE = b"""<!doctype html><meta charset=utf-8><div id="app"></div>
<script>
window.sample = import("./rows.mjs").then(module => module.run());
</script>"""


@contextmanager
def serve(files):
    """The browser only needs the fixture, the generated JS and its Wasm."""
    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            item = files.get(self.path.partition("?")[0])
            if not item:
                self.send_error(404)
                return
            content_type, data = item
            self.send_response(200)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Cross-Origin-Opener-Policy", "same-origin")
            self.send_header("Cross-Origin-Embedder-Policy", "require-corp")
            self.end_headers()
            self.wfile.write(data)

        def log_message(self, *args):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as http:
        thread = Thread(target=http.serve_forever, daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{http.server_port}"
        finally:
            http.shutdown()
            thread.join()


@contextmanager
def firefox(driver, binary):
    # Let the OS choose the port. Use a disposable WebDriver profile.
    process = subprocess.Popen(
        [driver, "--host", "127.0.0.1", "--port", "0"],
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace",
    )
    reader = None
    try:
        for line in process.stdout:
            match = re.search(r"Listening on 127\.0\.0\.1:(\d+)", line)
            if match:
                break
        else:
            raise RuntimeError("geckodriver exited before accepting connections")
        # Firefox can fill the driver's stdout pipe, including during session deletion.
        # Drain it without keeping browser output or blocking the WebDriver requests.
        def drain():
            for _ in process.stdout:
                pass
        reader = Thread(target=drain, daemon=True)
        reader.start()
        endpoint = "http://127.0.0.1:" + match[1] + "/session"
        opener = build_opener(ProxyHandler({}))

        def command(route, body=None, method="POST"):
            data = json.dumps(body).encode() if body is not None else None
            request = Request(endpoint + route, data, {"Content-Type": "application/json"}, method=method)
            try:
                with opener.open(request, timeout=60) as response:
                    return json.load(response)["value"]
            except HTTPError as error:
                raise RuntimeError(json.load(error)["value"]["message"]) from error

        options = {"args": ["-headless"]}
        if binary:
            options["binary"] = str(Path(binary).resolve())
        session = command("", {"capabilities": {"alwaysMatch": {
            "browserName": "firefox", "moz:firefoxOptions": options,
        }}})
        endpoint += "/" + session["sessionId"]
        try:
            yield command, session["capabilities"]
        finally:
            command("", method="DELETE")
    finally:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
        if reader is not None:
            reader.join(timeout=5)
        if reader is None or not reader.is_alive():
            process.stdout.close()


def measure(command, url):
    command("/url", {"url": url})
    result = command("/execute/async", {
        "script": """
        const done = arguments[0];
        window.sample.then(done, error => done({ error: String(error) }));
        """,
        "args": [],
    })
    if "error" in result:
        raise RuntimeError(result["error"])
    return result


def summarize(batches):
    summary = {}
    for metric in batches[0][0]:
        medians = [median(sample[metric] for sample in batch) for batch in batches]
        average = mean(medians)
        summary[metric] = {
            "batch_medians": [round(value, 4) for value in medians],
            "median": round(median(medians), 4),
            "cv_percent": round(100 * stdev(medians) / average, 2) if average else None,
        }
    return summary


def execution_order(names, index):
    # Rotate the first build and reverse alternating rounds. Over a full cycle
    # every build spends the same number of rounds in each position.
    offset = (index // 2) % len(names) if len(names) > 2 else 0
    order = names[offset:] + names[:offset]
    return order[::-1] if index % 2 else order


def benchmark(command, url, names, args):
    results = {name: [] for name in names}
    for batch in range(-1, args.batches):
        samples = {name: [] for name in names}
        for i in range(args.warmup if batch < 0 else args.samples):
            position = i if batch < 0 else batch * args.samples + i
            for name in execution_order(names, position):
                samples[name].append(measure(command, f"{url}/{name}/"))
        if batch >= 0:
            for name in names:
                results[name].append(samples[name])
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pkg", type=Path, default=HERE.parents[1] / "pkg")
    parser.add_argument("--compare-pkg", type=Path, action="append", default=[],
                        help="interleave another build in the same browser (repeatable)")
    parser.add_argument("--geckodriver", default="geckodriver")
    parser.add_argument("--firefox", help="path to Firefox if it is not auto-detected")
    parser.add_argument("--output", type=Path, required=True, help="new JSON file")
    parser.add_argument("--batches", type=int, default=5)
    parser.add_argument("--samples", type=int, default=36)
    parser.add_argument("--warmup", type=int, default=24)
    args = parser.parse_args()
    if args.batches < 2 or args.samples < 1 or args.warmup < 0:
        parser.error("need at least two batches, one sample and nonnegative warmup")
    if args.output.exists():
        parser.error("--output already exists")
    packages = {"reference": args.pkg}
    for index, path in enumerate(args.compare_pkg, 1):
        packages["candidate" if index == 1 else f"candidate{index}"] = path
    files = {}
    for name, package in packages.items():
        prefix = f"/{name}/"
        files[prefix] = ("text/html", PAGE)
        files[prefix + "rows.mjs"] = ("text/javascript", (HERE / "rows.mjs").read_bytes())
        files[prefix + "chroma.js"] = ("text/javascript", (package / "chroma.js").read_bytes())
        files[prefix + "chroma_bg.wasm"] = ("application/wasm", (package / "chroma_bg.wasm").read_bytes())
    with serve(files) as url, firefox(args.geckodriver, args.firefox) as (command, caps):
        measurements = benchmark(command, url, list(packages), args)
    report = {
        "schema": 2,
        "browser": "Firefox " + caps["browserVersion"],
        "geckodriver": caps.get("moz:geckodriverVersion"),
        "platform": caps["platformName"],
        "workload_sha256": sha256((HERE / "rows.mjs").read_bytes()).hexdigest(),
        "order_cycle": [execution_order(list(packages), i)
                        for i in range(2 * len(packages) if len(packages) > 2 else len(packages))],
        "warmup": args.warmup,
        "rows": 1000,
        "batches": args.batches,
        "samples_per_batch": args.samples,
        "builds": {},
    }
    for name, batches in measurements.items():
        wasm = files[f"/{name}/chroma_bg.wasm"][1]
        report["builds"][name] = {
            "wasm_sha256": sha256(wasm).hexdigest(),
            "js_sha256": sha256(files[f"/{name}/chroma.js"][1]).hexdigest(),
            "summary": summarize(batches),
            "samples": [
                {key: [round(row[key], 4) for row in batch] for key in batch[0]}
                for batch in batches
            ],
        }
    with args.output.open("x", encoding="utf-8") as output:
        json.dump(report, output, allow_nan=False)
        output.write("\n")
    for name, build in report["builds"].items():
        print(name, json.dumps(build["summary"], indent=2))


if __name__ == "__main__":
    main()
