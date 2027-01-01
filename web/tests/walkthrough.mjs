import { chromium } from "playwright";
import { spawn } from "node:child_process";
import { mkdirSync, renameSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";
const root = fileURLToPath(new URL("../../", import.meta.url));
const evidence =
  process.env.PHASE2_EVIDENCE_DIR || join(root, ".phase2/walkthrough");
mkdirSync(evidence, { recursive: true });
const server = spawn(process.execPath, [join(root, "web/serve.mjs")], {
  env: { ...process.env, PORT: "0", BASE_PATH: "/walkthrough/" },
  stdio: ["ignore", "pipe", "inherit"],
});
const url = await new Promise((resolve, reject) => {
  server.stdout.on("data", (d) => {
    const m = String(d).match(/http:\/\/127\.0\.0\.1:\d+\/walkthrough\//);
    if (m) resolve(m[0]);
  });
  server.once("error", reject);
});
const browser = await chromium.launch({ headless: true });
let context;
try {
  context = await browser.newContext({
    viewport: { width: 1440, height: 960 },
    recordVideo: { dir: evidence, size: { width: 1440, height: 960 } },
    acceptDownloads: true,
  });
  const page = await context.newPage();
  const video = page.video();
  const start = performance.now();
  const until = async (seconds) => {
    await page.waitForTimeout(
      Math.max(0, seconds * 1000 - (performance.now() - start)),
    );
  };
  async function caption(text) {
    await page.evaluate((text) => {
      let el = document.querySelector("#walkthrough-caption");
      if (!el) {
        el = document.createElement("div");
        el.id = "walkthrough-caption";
        Object.assign(el.style, {
          position: "fixed",
          bottom: "20px",
          left: "50%",
          transform: "translateX(-50%)",
          zIndex: "9999",
          background: "#18251f",
          color: "#fff",
          border: "1px solid #adebc0",
          borderRadius: "10px",
          padding: "12px 24px",
          maxWidth: "900px",
          textAlign: "center",
          font: "600 18px system-ui",
          boxShadow: "0 5px 20px #0008",
          pointerEvents: "none",
        });
        document.body.append(el);
      }
      el.textContent = text;
    }, text);
  }
  await page.goto(url);
  await page.waitForFunction(() => !document.querySelector("#demo").disabled);
  await caption(
    "1 · Open the local debugger. The original intervals program is ready with its recorded tape.",
  );
  await until(9);
  await page.locator("#demo").focus();
  await page.locator("#demo").click();
  await page.locator(".comparison-overview").waitFor();
  await caption(
    "2 · Execute both variants through the real VM. Both transcripts are [5, 7, 9] and both return 9.",
  );
  await until(24);
  await page.locator(".comparison-callout").scrollIntoViewIfNeeded();
  await caption(
    "3 · The first comparable post store targets @0[0] versus @0[1]. The before/after value is 0 → 5.",
  );
  await until(36);
  await page.locator('[data-compare-jump="current-write"]').click();
  await page.waitForFunction(
    () => document.querySelector("#step-number").textContent === "29",
  );
  await page.locator("#inspector").scrollIntoViewIfNeeded();
  await caption(
    "4 · Jump to step 29. The current heap is [0, 5], immediately after the wrong write.",
  );
  await until(49);
  await page.locator('#inspector [data-write="0:1"]').click();
  await caption(
    "5 · Last-write lookup identifies the retained destination, old value, replacement, and index computation.",
  );
  await until(60);
  await page.locator("#write-query button").last().click();
  await page.waitForFunction(
    () => document.querySelector("#step-number").textContent === "13",
  );
  await page.locator("#source").scrollIntoViewIfNeeded();
  await caption(
    "6 · Rewind to step 13. The caller computes 1 − bucket before calling post.",
  );
  await until(72);
  await page.locator("#export").click();
  await page.waitForFunction(
    () => !document.querySelector("#download").disabled,
  );
  await caption(
    "7 · Review the local export: source, tape, terminal stop, and fingerprints for the selected position.",
  );
  await until(81);
  const download = page.waitForEvent("download");
  await page.locator("#download").click();
  const file = await download;
  await file.saveAs(join(evidence, "investigation-replay.json"));
  await page.locator("#close-export").click();
  await caption(
    "8 · The replay recipe is downloaded locally. A teammate can validate it in a fresh browser or CLI process.",
  );
  await until(90);
  await context.close();
  context = null;
  renameSync(await video.path(), join(evidence, "spoolstep-walkthrough.webm"));
  console.log("Saved real browser walkthrough and exported recipe.");
} finally {
  await context?.close();
  await browser.close();
  server.kill();
}
