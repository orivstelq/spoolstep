import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, mkdtempSync, rmSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { execFileSync, spawn } from "node:child_process";
import { chromium } from "playwright";
import { EngineBridge } from "../src/bridge.js";
const root = fileURLToPath(new URL("../../", import.meta.url));
const native =
  process.env.SPOOLSTEP_NATIVE || join(root, "target/release/spoolstep");
const suite =
  process.env.SPOOLSTEP_SUITE ||
  join(root, "adapters/native/target/release/spoolstep-suite");
const artifact =
  process.env.SPOOLSTEP_FAILURE_RECIPE ||
  join(root, ".phase3/ci-fail/case-001.json");
const evidence =
  process.env.PHASE3_EVIDENCE_DIR || join(root, ".phase3/browser-handoff");
mkdirSync(evidence, { recursive: true });
async function engine() {
  const { instance } = await WebAssembly.instantiate(
    readFileSync(join(root, "web/dist/engine.wasm")),
    {},
  );
  return new EngineBridge(instance);
}
function finish(e) {
  for (let n = 0; n < 10000; n++) {
    const r = e.call({ op: "poll" });
    if (r.status !== "running") return r;
  }
  throw new Error("execution exceeded host bound");
}
function value(v) {
  return v?.kind === "reference" ? `@${v.id}` : (v?.value ?? null);
}

test("one shared corpus through native CLI, suite runner, replay reader and Wasm", async () => {
  const fixtures = join(root, "tests/fixtures"),
    path = join(fixtures, "corpus.json");
  const corpus = JSON.parse(readFileSync(path, "utf8"));
  const report = JSON.parse(execFileSync(suite, [path], { encoding: "utf8" }));
  assert.equal(report.status, "passed");
  assert.equal(report.cases.length, corpus.cases.length);
  const work = mkdtempSync(join(tmpdir(), "spoolstep-corpus-"));
  try {
    const e = await engine();
    for (const [index, c] of corpus.cases.entries()) {
      if (c.kind === "program") {
        const source = join(fixtures, c.source);
        const nativeText = execFileSync(
          native,
          ["run", source, "--input", c.input.join(","), "--steps", c.budget],
          { encoding: "utf8" },
        );
        assert.equal(
          nativeText,
          [...c.expected.transcript, `Result ${c.expected.result}`].join("\n") +
            "\n",
        );
        const start = e.call({
          op: "compile",
          source: readFileSync(source, "utf8"),
          tape: c.input,
          checkpoints: true,
        });
        assert.equal(start.status, "ready");
        e.call({ op: "begin", action: "continue", count: c.budget });
        const end = finish(e);
        assert.equal(end.snapshot.stop.kind, "halt");
        assert.equal(value(end.snapshot.result), c.expected.result);
        const page = e.call({ op: "inspect", kind: "transcript", limit: 128 });
        assert.deepEqual(
          page.page.items.map((i) => value(i.value)),
          c.expected.transcript,
        );
        const recorded = join(work, `case-${index}.json`);
        execFileSync(
          native,
          [
            "record",
            source,
            "--input",
            c.input.join(","),
            "--steps",
            c.budget,
            "--checkpoints",
            "--output",
            recorded,
          ],
          { encoding: "utf8" },
        );
        const raw = readFileSync(recorded, "utf8");
        const recipe = JSON.parse(raw);
        assert.equal(
          e.call({ op: "fingerprint" }).sha256,
          recipe.samples.at(-1).sha256,
        );
        assert.equal(
          e.call({ op: "open_recipe", recipe: raw }).status,
          "running",
        );
        assert.equal(finish(e).status, "verified_match");
      } else {
        const path = join(fixtures, c.recipe);
        const nativeReport = JSON.parse(
          execFileSync(native, ["validate", path], { encoding: "utf8" }),
        );
        assert.equal(nativeReport.status, "verified_match");
        assert.equal(
          e.call({ op: "open_recipe", recipe: readFileSync(path, "utf8") })
            .status,
          "running",
        );
        const opened = finish(e);
        assert.equal(opened.status, "verified_match");
        assert.equal(opened.snapshot.step, nativeReport.stop_step);
        assert.equal(
          e.call({ op: "fingerprint" }).sha256,
          nativeReport.samples.at(-1).sha256,
        );
      }
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});

test(
  "actual CI artifact opens at the wrong operation in the browser and landing page",
  { timeout: 40000 },
  async () => {
    const recipe = JSON.parse(readFileSync(artifact, "utf8"));
    const nativeReport = JSON.parse(
      execFileSync(native, ["validate", artifact], { encoding: "utf8" }),
    );
    assert.equal(nativeReport.status, "verified_match");
    assert.equal(nativeReport.stop_step, "10");
    const server = spawn(process.execPath, [join(root, "web/serve.mjs")], {
      env: { ...process.env, PORT: "0", BASE_PATH: "/spoolstep/" },
      stdio: ["ignore", "pipe", "inherit"],
    });
    const url = await new Promise((resolve, reject) => {
      server.stdout.on("data", (d) => {
        const m = String(d).match(/http:\/\/127\.0\.0\.1:\d+\/spoolstep\//);
        if (m) resolve(m[0]);
      });
      server.once("error", reject);
    });
    const browser = await chromium.launch();
    const page = await browser.newPage({
      viewport: { width: 1440, height: 980 },
    });
    let errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    try {
      await page.goto(url);
      await page.waitForFunction(
        () => !document.querySelector("#continue").disabled,
      );
      await page.locator("#local-file").setInputFiles(artifact);
      await page.waitForFunction(
        () =>
          document.querySelector("#step-number").textContent === "10" &&
          document
            .querySelector("#diagnostic")
            .textContent.includes("Verified match"),
      );
      await page.waitForFunction(() =>
        document
          .querySelector("#inspector-context")
          .textContent.includes("Last store L6"),
      );
      assert.match(
        await page.locator("#inspector .changed").innerText(),
        /qualifies[\s\S]*0/,
      );
      await page.locator('[data-store-line="6"]').click();
      assert.equal(
        await page
          .locator("#source")
          .evaluate((el) =>
            el.value.substring(el.selectionStart, el.selectionEnd).trim(),
          ),
        "let qualifies = subtotal_cents > 10000;",
      );
      await page.screenshot({
        path: join(evidence, "shipping-ci-investigation.png"),
        fullPage: true,
      });
      await page.goto(url + "landing.html");
      await page.locator("#verify-recipe").click();
      await page.waitForFunction(
        () =>
          document.querySelector("#verify-state").textContent ===
          "Verified match",
      );
      assert.match(
        await page.locator("#verified-observation").innerText(),
        /Step 10, store line 6, bytecode 9. qualifies = 0/,
      );
      await page.locator("#tab-ci").click();
      assert.match(
        await page.locator("#audience-content").innerText(),
        /spoolstep-suite/,
      );
      await page.screenshot({
        path: join(evidence, "landing-verified.png"),
        fullPage: true,
      });
      await page.getByRole("link", { name: "Open shipping failure" }).click();
      await page.waitForFunction(
        () =>
          document.querySelector("#step-number")?.textContent === "10" &&
          document
            .querySelector("#diagnostic")
            .textContent.includes("Verified match"),
      );
      assert.deepEqual(errors, []);
    } finally {
      await browser.close();
      server.kill();
    }
  },
);
