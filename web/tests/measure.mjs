import { chromium } from "playwright";
import { spawn } from "node:child_process";
import { writeFileSync, mkdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";
const root = fileURLToPath(new URL("../../", import.meta.url));
const evidence =
  process.env.PHASE2_EVIDENCE_DIR || join(root, ".phase2/performance");
mkdirSync(evidence, { recursive: true });
const server = spawn(process.execPath, [join(root, "web/serve.mjs")], {
  env: { ...process.env, PORT: "0", BASE_PATH: "/measure/" },
  stdio: ["ignore", "pipe", "inherit"],
});
const url = await new Promise((resolve, reject) => {
  server.stdout.on("data", (d) => {
    const m = String(d).match(/http:\/\/127\.0\.0\.1:\d+\/measure\//);
    if (m) resolve(m[0]);
  });
  server.once("error", reject);
});
const workloads = {
  loop: "fn main(){let i=read(); while i {i=i+1;} return i;}",
  heap: "fn main(){let a=alloc(4096); let i=read(); while i {let j=i%4096; store(a,j,load(a,j)+1); i=i+1;} return i;}",
  call: "fn sum(n){if n {return n+sum(n-1);} return 0;} fn main(){let i=read(); while i {i=i+sum(40);} return i;}",
};
const browser = await chromium.launch({ headless: true });
const observations = {
  browser: browser.version(),
  definition:
    "Wall-clock worker messages including scheduling; Wasm memory buffer capacity, not RSS. Repeated runs retain at most two sessions.",
  workloads: {},
};
try {
  const page = await browser.newPage({
    viewport: { width: 1440, height: 1000 },
  });
  await page.goto(url);
  await page.waitForFunction(
    () => !document.querySelector("#continue").disabled,
  );
  for (const [name, source] of Object.entries(workloads)) {
    const measured = await page.evaluate(async (source) => {
      const time = performance.now();
      const worker = new Worker(new URL("worker.js", location.href), {
        type: "module",
      });
      const pending = new Map();
      let requestId = 0;
      let ready;
      let session = null;
      const init = new Promise((resolve) => (ready = resolve));
      worker.onmessage = ({ data }) => {
        if (data.type === "ready") {
          ready(data);
          return;
        }
        if (data.progress) return;
        if (data.session) session = data.session;
        pending.get(data.requestId)?.(data);
        pending.delete(data.requestId);
      };
      const loaded = await init;
      const coldMs = performance.now() - time;
      let revision = 0;
      const send = (request) =>
        new Promise((resolve) => {
          const id = String(++requestId);
          pending.set(id, resolve);
          worker.postMessage({ revision, requestId: id, session, request });
        });
      const compile = async () => {
        revision++;
        return send({
          op: "compile",
          source,
          tape: ["1"],
          checkpoints: true,
          preserve: true,
        });
      };
      const compiled = await compile();
      if (compiled.result.status !== "ready")
        throw new Error(JSON.stringify(compiled.result));
      const forward = await send({
        op: "begin",
        action: "continue",
        count: "65536",
      });
      const first = BigInt(forward.result.snapshot.history.checkpoints[0].step);
      const seeks = [];
      for (const distance of [1n, 512n, 1023n]) {
        await send({
          op: "begin",
          action: "seek",
          count: "1",
          target: first.toString(),
        });
        const r = await send({
          op: "begin",
          action: "seek",
          count: "1",
          target: (first + distance).toString(),
        });
        if (r.result.snapshot.step !== (first + distance).toString())
          throw new Error("seek missed target");
        seeks.push({
          distance: Number(distance),
          ms: r.elapsedMs,
          replayed: r.replayed,
          wasmBytes: r.wasmBytes,
        });
      }
      const running = send({
        op: "begin",
        action: "continue",
        count: "1000000",
      });
      await new Promise((r) => setTimeout(r, 35));
      const cancelAt = performance.now();
      await send({ op: "cancel" });
      const cancelled = await running;
      const cancellationMs = performance.now() - cancelAt;
      if (cancelled.result.snapshot.stop.kind !== "cancelled")
        throw new Error("cancellation failed");
      const repeated = [];
      for (let i = 0; i < 8; i++) {
        const c = await compile();
        const r = await send({
          op: "begin",
          action: "continue",
          count: "4096",
        });
        repeated.push({
          iteration: i + 1,
          compileMs: c.elapsedMs,
          wasmBytes: r.wasmBytes,
          step: r.result.snapshot.step,
        });
      }
      worker.terminate();
      return {
        coldMs,
        moduleLoadMs: loaded.loadMs,
        initialWasmBytes: loaded.wasmBytes,
        compileMs: compiled.elapsedMs,
        forward65536Ms: forward.elapsedMs,
        forwardWasmBytes: forward.wasmBytes,
        oldestCheckpoint: first.toString(),
        seeks,
        cancellationMs,
        cancelledStep: cancelled.result.snapshot.step,
        repeated,
        jsHeapBytes: performance.memory?.usedJSHeapSize ?? null,
      };
    }, source);
    await page.locator("#source").fill(source);
    await page.locator("#tape").fill("1");
    await page.locator("#compile").click();
    await page.waitForFunction(
      () => !document.querySelector("#continue").disabled,
    );
    const before = performance.now();
    await page.locator("#step").click();
    await page.waitForFunction(
      () =>
        document.querySelector("#step-number").textContent === "1" &&
        !document.querySelector("#continue").disabled,
    );
    await page.waitForFunction(() =>
      document.querySelector("#bytecode .current")?.textContent.includes("001"),
    );
    measured.clickToRenderMs = performance.now() - before;
    measured.synchronousRenderMs = await page.evaluate(
      () => window.spoolstepMeasurements.renderMs,
    );
    observations.workloads[name] = measured;
    console.log(name, JSON.stringify(measured));
  }
  writeFileSync(
    join(evidence, "browser-performance.json"),
    JSON.stringify(observations, null, 2) + "\n",
  );
} finally {
  await browser.close();
  server.kill();
}
