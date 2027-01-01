import test, { before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium, firefox, webkit } from "playwright";
const ROOT = fileURLToPath(new URL("../../", import.meta.url));
const evidence =
  process.env.PHASE2_EVIDENCE_DIR || join(ROOT, ".phase2/browser-tests");
mkdirSync(evidence, { recursive: true });
let server, url;
before(async () => {
  server = spawn(process.execPath, [join(ROOT, "web/serve.mjs")], {
    env: { ...process.env, PORT: "0", BASE_PATH: "/spoolstep/" },
    stdio: ["ignore", "pipe", "inherit"],
  });
  url = await new Promise((resolve, reject) => {
    server.stdout.on("data", (data) => {
      const match = String(data).match(
        /http:\/\/127\.0\.0\.1:\d+\/spoolstep\//,
      );
      if (match) resolve(match[0]);
    });
    server.once("error", reject);
    server.once("exit", (code) => reject(new Error(`server exited ${code}`)));
  });
});
after(() => {
  server?.kill();
});
const ready = (page) =>
  page.waitForFunction(
    () => !document.querySelector("#continue").disabled,
    undefined,
    { timeout: 20000 },
  );
const step = async (page, n) => {
  await page.waitForFunction(
    (n) =>
      document.querySelector("#step-number").textContent === String(n) &&
      !document.querySelector("#continue").disabled,
    n,
    { timeout: 20000 },
  );
};
const gotoStep = async (page, n) => {
  await page.locator("#seek").fill(String(n));
  await page.locator("#seek-go").click();
  await step(page, n);
};
const screenshot = (page, name) =>
  page.screenshot({ path: join(evidence, name), fullPage: true });

for (const [name, browserType] of Object.entries({ chromium, firefox, webkit }))
  test(
    `${name}: production build, comparison, replay, cancellation and local files`,
    { timeout: 120000 },
    async (t) => {
      const browser = await browserType.launch({ headless: true });
      const context = await browser.newContext({
        viewport: { width: 1440, height: 1000 },
        acceptDownloads: true,
      });
      const page = await context.newPage();
      const errors = [];
      page.on("pageerror", (e) => errors.push(e.message));
      try {
        await page.goto(url);
        await ready(page);
        console.log(
          `${name} version=${browser.version()} initial=${JSON.stringify(await page.evaluate(() => window.spoolstepMeasurements))}`,
        );
        await page.keyboard.press("Tab");
        assert.ok(
          await page.evaluate(() =>
            document.activeElement.matches(":focus-visible"),
          ),
        );
        await page.keyboard.press("F10");
        await step(page, 1);
        await page.keyboard.press("Shift+F10");
        await step(page, 0);
        if (name === "chromium") await screenshot(page, "desktop-debugger.png");
        await page.locator("#demo").click();
        await page.locator(".comparison-overview").waitFor({ timeout: 20000 });
        const overview = await page.locator(".comparison-overview").innerText();
        assert.match(overview, /\[5, 7, 9\]/);
        assert.match(overview, /\[9, 7\]/);
        assert.match(overview, /\[7, 9\]/);
        assert.match(
          await page.locator(".comparison-callout").innerText(),
          /Store at step 27[\s\S]*Store at step 29/,
        );
        await screenshot(page, `${name}-comparison.png`);
        await page.locator('[data-compare-jump="current-write"]').click();
        await step(page, 29);
        await page.waitForFunction(() =>
          document
            .querySelector("#inspector-context")
            .textContent.includes("Object @0"),
        );
        assert.match(await page.locator("#inspector").innerText(), /5/);
        await page.locator('#inspector [data-write="0:1"]').click();
        await page.locator("#write-query").waitFor({ state: "visible" });
        assert.match(
          await page.locator("#write-query").innerText(),
          /0 → 5 at 29/,
        );
        if (name === "chromium") await screenshot(page, "wrong-cell.png");
        await page.locator("#compare-tab").click();
        await page.locator(".comparison-overview").waitFor();
        assert.match(
          await page.locator(".comparison-overview").innerText(),
          /\[7, 9\]/,
        );
        await page.locator('[data-compare-jump="current-origin"]').click();
        await step(page, 13);
        assert.match(
          await page.locator("#current-instruction").innerText(),
          /Line 13/,
        );
        await page.locator("#export").click();
        await page.waitForFunction(
          () => !document.querySelector("#download").disabled,
        );
        let recipe = JSON.parse(
          await page.locator("#recipe-preview").innerText(),
        );
        assert.equal(recipe.stop_step, "13");
        assert.equal(recipe.view_only, false);
        assert.equal(recipe.samples.at(-1).sha256.length, 64);
        await page.locator("#redact").check();
        await page.waitForFunction(
          () =>
            JSON.parse(document.querySelector("#recipe-preview").textContent)
              .view_only,
        );
        const redacted = JSON.parse(
          await page.locator("#recipe-preview").innerText(),
        );
        assert.equal(redacted.source, null);
        assert.equal(redacted.input, null);
        await page.locator("#redact").uncheck();
        await page.waitForFunction(
          () =>
            !JSON.parse(document.querySelector("#recipe-preview").textContent)
              .view_only,
        );
        const download = page.waitForEvent("download");
        await page.locator("#download").click();
        const artifact = await download;
        assert.equal(artifact.suggestedFilename(), "spoolstep-replay.json");
        if (name === "chromium") {
          await artifact.saveAs(join(evidence, "browser-export.json"));
          await screenshot(page, "export-preview.png");
        }
        await page.locator("#close-export").click();
        await page.locator("#sample-recipe").click();
        await step(page, 14062);
        assert.match(
          await page.locator("#diagnostic").innerText(),
          /Verified match/,
        );
        await gotoStep(page, 3500);
        await page.waitForFunction(
          () => document.querySelector("#step-number").textContent === "3500",
        );
        assert.match(
          await page.locator("#history-label").innerText(),
          /0–14062/,
        );
        await page.locator(".checkpoint-details summary").click();
        await page
          .getByRole("button", { name: "Seek checkpoint 3072" })
          .click();
        await step(page, 3072);
        await gotoStep(page, 1024);
        await gotoStep(page, 1023);
        await gotoStep(page, 14062);
        await page
          .locator("#local-file")
          .setInputFiles({
            name: "invalid.json",
            mimeType: "application/json",
            buffer: Buffer.from("{"),
          });
        await page.waitForFunction(() =>
          document
            .querySelector("#diagnostic")
            .textContent.includes("Invalid recipe"),
        );
        await ready(page);
        assert.equal(await page.locator("#step-number").innerText(), "14062");
        await page
          .locator("#local-file")
          .setInputFiles({
            name: "redacted.json",
            mimeType: "application/json",
            buffer: Buffer.from(JSON.stringify(redacted)),
          });
        await page.waitForFunction(() =>
          document
            .querySelector("#diagnostic")
            .textContent.includes("Redacted view-only"),
        );
        await ready(page);
        await page.locator("#source").fill("fn main(){while 1 {}}");
        await page.locator("#tape").fill("");
        await page.locator("#compile").click();
        await ready(page);
        await page.locator("#budget").fill("1000000");
        await page.locator("#continue").click();
        await page.waitForFunction(
          () => Number(document.querySelector("#step-number").textContent) > 0,
          {},
          { timeout: 20000 },
        );
        const cancelAt = Date.now();
        await page.locator("#cancel").click();
        await ready(page);
        assert.match(
          await page.locator("#execution-status").innerText(),
          /Cancelled/,
        );
        const committed = BigInt(
          await page.locator("#step-number").innerText(),
        );
        assert.ok(committed > 0n && committed < 1000000n);
        console.log(
          `${name} cooperative cancellation ms=${Date.now() - cancelAt} committed=${committed}`,
        );
        await page.locator("#step").click();
        await step(page, committed + 1n);
        await page.locator("#continue").click();
        await page.waitForFunction(
          () => !document.querySelector("#cancel").disabled,
        );
        await page.locator("#source").fill("fn main(){return 17;}");
        await page.locator("#compile").click();
        await ready(page);
        await page.locator("#continue").click();
        await page.waitForFunction(
          () =>
            document.querySelector("#result-value").textContent === "17" &&
            !document.querySelector("#continue").disabled,
        );
        assert.equal(await page.locator("#step-number").innerText(), "2");
        await page
          .locator("#source")
          .fill("fn main(){let a=alloc(1);store(a,0,0);return 0;}");
        await page.locator("#compile").click();
        await ready(page);
        await page.locator("#continue").click();
        await step(page, 10);
        await gotoStep(page, 7);
        await page.locator('[data-view="heap_objects"]').click();
        await page.locator('#inspector [data-ref="0"]').click();
        await page.locator("#inspector .stored").waitFor();
        assert.equal(await page.locator("#inspector .changed").count(), 0);
        await page.locator("#theme").click();
        assert.equal(
          await page.locator("html").getAttribute("data-theme"),
          "light",
        );
        for (const width of [320, 390, 720, 1280, 1920]) {
          await page.setViewportSize({ width, height: 900 });
          assert.ok(
            await page.evaluate(
              () => document.documentElement.scrollWidth <= innerWidth + 1,
            ),
            `horizontal overflow at ${width}`,
          );
          if (name === "chromium" && width === 320)
            await screenshot(page, "mobile-320-light.png");
          if (name === "chromium" && width === 720)
            await screenshot(page, "effective-200-percent-width.png");
        }
        await page.reload();
        await ready(page);
        assert.equal(await page.locator("#step-number").innerText(), "0");
        assert.match(
          await page.locator("#source").inputValue(),
          /post\(buckets, bucket, change\)/,
        );
        assert.deepEqual(errors, []);
      } finally {
        await context.close();
        await browser.close();
      }
    },
  );

test(
  "Chromium touch layout, stale worker replies, offline shell and performance",
  { timeout: 120000 },
  async () => {
    const browser = await chromium.launch();
    const context = await browser.newContext({
      viewport: { width: 390, height: 844 },
      isMobile: true,
      hasTouch: true,
    });
    const page = await context.newPage();
    try {
      await page.goto(url);
      await ready(page);
      const size = await page.locator("#continue").boundingBox();
      assert.ok(size.height >= 44);
      await page.locator("#step").tap();
      await step(page, 1);
      await screenshot(page, "mobile-touch.png");
      const cdp = await context.newCDPSession(page);
      await cdp.send("Emulation.setPageScaleFactor", { pageScaleFactor: 2 });
      await page.waitForFunction(() => visualViewport.scale === 2);
      await screenshot(page, "chromium-pinch-200-percent.png");
      await cdp.send("Emulation.setPageScaleFactor", { pageScaleFactor: 1 });
      const stale = await page.evaluate(async () => {
        const w = new Worker(new URL("worker.js", location.href), {
          type: "module",
        });
        let replies = [];
        let next = 0;
        let ready;
        const start = new Promise((r) => (ready = r));
        const waiting = new Map();
        w.onmessage = ({ data }) => {
          if (data.type === "ready") {
            ready();
            return;
          }
          replies.push(data);
          if (!data.progress) waiting.get(data.requestId)?.(data);
        };
        await start;
        const send = (revision, request, session) =>
          new Promise((resolve) => {
            const requestId = String(++next);
            waiting.set(requestId, resolve);
            w.postMessage({ revision, requestId, session, request });
          });
        const old = await send(1, {
          op: "compile",
          source: "fn main(){while 1 {}}",
          tape: [],
          checkpoints: true,
          preserve: false,
        });
        const running = send(
          1,
          { op: "begin", action: "continue", count: "1000000" },
          old.session,
        );
        await new Promise((r) => setTimeout(r, 20));
        await send(2, { op: "invalidate" });
        const newer = await send(2, {
          op: "compile",
          source: "fn main(){return 21;}",
          tape: [],
          checkpoints: true,
          preserve: true,
        });
        const staleRevision = await send(1, { op: "snapshot" }, old.session);
        const staleSession = await send(2, { op: "snapshot" }, old.session);
        const oldStop = await running;
        const final = await send(
          2,
          { op: "begin", action: "continue", count: "100" },
          newer.session,
        );
        w.terminate();
        return { oldStop, staleRevision, staleSession, final };
      });
      assert.equal(stale.oldStop.revision, 1);
      assert.equal(stale.oldStop.result.snapshot.stop.kind, "cancelled");
      assert.equal(stale.staleRevision.result.status, "stale");
      assert.equal(stale.staleSession.result.status, "stale");
      assert.equal(stale.final.result.snapshot.result.value, "21");
      await page.locator("#offline").tap();
      await page.locator("#enable-offline").tap();
      await page.waitForFunction(
        () =>
          document
            .querySelector("#offline-result")
            .textContent.includes("available offline"),
        undefined,
        { timeout: 20000 },
      );
      await page.locator("#close-offline").tap();
      await context.setOffline(true);
      await page.reload();
      await ready(page);
      await page.locator("#continue").tap();
      await page.waitForFunction(
        () => document.querySelector("#result-value").textContent === "9",
      );
      await context.setOffline(false);
      console.log(
        "Chromium touch + offline + stale worker test PASS",
        JSON.stringify(await page.evaluate(() => window.spoolstepMeasurements)),
      );
    } finally {
      await context.close();
      await browser.close();
    }
  },
);

test(
  "WebKit mobile touch controls and heap drill-down",
  { timeout: 30000 },
  async () => {
    const browser = await webkit.launch({ headless: true });
    const context = await browser.newContext({
      viewport: { width: 390, height: 844 },
      isMobile: true,
      hasTouch: true,
    });
    const page = await context.newPage();
    try {
      await page.goto(url);
      await ready(page);
      assert.ok((await page.locator("#continue").boundingBox()).height >= 44);
      await page.locator("#continue").tap();
      await step(page, 111);
      await page.locator('[data-view="heap_objects"]').tap();
      await page.locator('#inspector [data-ref="0"]').tap();
      await page.waitForFunction(() =>
        document
          .querySelector("#inspector-context")
          .textContent.includes("Object @0"),
      );
      await screenshot(page, "webkit-mobile-heap.png");
      assert.match(await page.locator("#inspector").innerText(), /9[\s\S]*7/);
    } finally {
      await context.close();
      await browser.close();
    }
  },
);
