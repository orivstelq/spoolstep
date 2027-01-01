import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";
import { EngineBridge } from "../src/bridge.js";
const ROOT = fileURLToPath(new URL("../../", import.meta.url));
const native =
  process.env.SPOOLSTEP_NATIVE || join(ROOT, "target/release/spoolstep");
const wasm = readFileSync(new URL("../dist/engine.wasm", import.meta.url));
const fixtures = (name) =>
  readFileSync(join(ROOT, "tests/fixtures/recipes", name), "utf8");
const source = (name) => readFileSync(join(ROOT, "examples", name), "utf8");
const tape = ["3", "0", "5", "1", "7", "0", "4"];
async function engine() {
  const { instance } = await WebAssembly.instantiate(wasm, {});
  return new EngineBridge(instance);
}
function compile(e, source, tape = [], options = {}) {
  const r = e.call({
    op: "compile",
    source,
    tape,
    checkpoints: true,
    preserve: false,
    ...options,
  });
  assert.equal(r.status, "ready", JSON.stringify(r));
  return r.snapshot;
}
function begin(e, action, count = "100000", target) {
  const r = e.call({
    op: "begin",
    action,
    count,
    ...(target === undefined ? {} : { target: String(target) }),
  });
  assert.equal(r.status, "running", JSON.stringify(r));
}
function finish(e) {
  for (let i = 0; i < 10000; i++) {
    const r = e.call({ op: "poll" });
    if (r.status !== "running") return r;
  }
  throw new Error("slice budget exceeded");
}
function run(e, action = "continue", count = "100000", target) {
  begin(e, action, count, target);
  const r = finish(e);
  assert.equal(r.status, "stopped");
  return r.snapshot;
}
function page(e, kind, index = 0, offset = 0, limit = 64) {
  const r = e.call({ op: "inspect", kind, index, offset, limit });
  assert.equal(r.status, "ready", JSON.stringify(r));
  return r.page;
}
function values(e, kind, index = 0) {
  return page(e, kind, index).items.map((i) =>
    i.value.kind === "reference" ? `@${i.value.id}` : i.value.value,
  );
}
function reopen(e, recipe) {
  const start = e.call({ op: "open_recipe", recipe });
  return start.status === "running" ? finish(e) : start;
}
function nativeValidate(path) {
  return JSON.parse(
    execFileSync(native, ["validate", path], { encoding: "utf8" }),
  );
}

test("native golden recipes, exact fingerprints, seek and trap parity", async () => {
  const e = await engine();
  const recipe = JSON.parse(fixtures("replay-v1.json"));
  const nativeReport = nativeValidate(
    join(ROOT, "tests/fixtures/recipes/replay-v1.json"),
  );
  assert.equal(nativeReport.status, "verified_match");
  let opened = reopen(e, JSON.stringify(recipe));
  assert.equal(opened.status, "verified_match", JSON.stringify(opened));
  assert.equal(opened.snapshot.step, "14062");
  assert.equal(opened.snapshot.result.value, nativeReport.result);
  assert.deepEqual(values(e, "transcript"), nativeReport.transcript);
  for (const sample of [...recipe.samples].reverse()) {
    const s = run(e, "seek", "1", sample.step);
    assert.equal(s.step, sample.step);
    assert.equal(e.call({ op: "fingerprint" }).sha256, sample.sha256);
  }
  const r = run(e, "seek", "1", "3500");
  assert.equal(r.step, "3500");
  assert.deepEqual(values(e, "heap"), ["27218", "27156"]);
  assert.deepEqual(values(e, "transcript"), ["45050"]);
  const trapRecipe = fixtures("trap-v1.json");
  const trapNative = nativeValidate(
    join(ROOT, "tests/fixtures/recipes/trap-v1.json"),
  );
  opened = reopen(e, trapRecipe);
  assert.equal(opened.status, "verified_match");
  assert.equal(opened.snapshot.stop.kind, "trap");
  assert.equal(opened.snapshot.step, trapNative.stop_step);
  assert.deepEqual(values(e, "transcript"), trapNative.transcript);
  const before = e.call({ op: "fingerprint" }).sha256;
  assert.equal(run(e).stop.kind, "trap");
  assert.equal(e.call({ op: "fingerprint" }).sha256, before);
  run(e, "back", "1");
  assert.equal(run(e).stop.kind, "trap");
  assert.equal(e.call({ op: "fingerprint" }).sha256, before);
});

test("native and wasm preserve i64 extrema and adjacent integers, references and cycles", async () => {
  const e = await engine();
  const input = [
    "-9223372036854775808",
    "9223372036854775807",
    "9007199254740992",
    "9007199254740993",
  ];
  const program =
    "fn main(){emit(read());emit(read());emit(read());return emit(read());}";
  compile(e, program, input);
  const state = run(e);
  assert.deepEqual(values(e, "transcript"), input);
  assert.equal(state.result.value, input[3]);
  const dir = mkdtempSync(join(tmpdir(), "spoolstep-parity-"));
  try {
    const path = join(dir, "numbers.spool");
    writeFileSync(path, program);
    const output = execFileSync(
      native,
      ["run", path, "--input", input.join(",")],
      { encoding: "utf8" },
    );
    assert.equal(output, `${input.join("\n")}\nResult ${input[3]}\n`);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
  compile(
    e,
    "fn main(){let a=alloc(2);let b=a;store(a,0,b);store(b,1,a);return b;}",
  );
  const result = run(e);
  assert.deepEqual(result.result, { kind: "reference", id: 0 });
  assert.deepEqual(values(e, "heap"), ["@0", "@0"]);
  assert.equal(page(e, "heap_objects").total, 1);
  assert.equal(run(e, "back", "1").frames.length, 1);
  const locals = page(e, "locals").items;
  assert.equal(locals[0].value.id, locals[1].value.id);
});

test("typed watch changes, history eviction, bounded cancellation and stale prefixes", async () => {
  const e = await engine();
  compile(e, source("intervals.spool"), tape);
  let r = e.call({
    op: "watch",
    target: { kind: "cell", object: 0, offset: 0 },
    enabled: true,
  });
  assert.equal(r.status, "ready");
  let stopped = run(e);
  assert.equal(stopped.stop.kind, "watch");
  assert.equal(stopped.step, "27");
  assert.equal(stopped.stop.change.before.value, "0");
  assert.equal(stopped.stop.change.after.value, "5");
  stopped = run(e, "reverse_continue");
  assert.equal(stopped.step, "26");
  assert.equal(stopped.stop.reverse, true);
  assert.equal(run(e).step, "27");
  compile(e, "fn main(){while 1 {}}", [], { checkpoints: false });
  begin(e, "continue", "1000000");
  r = e.call({ op: "poll" });
  assert.equal(r.status, "running");
  assert.equal(r.step, "256");
  r = e.call({ op: "poll", cancel: true });
  assert.equal(r.snapshot.stop.kind, "cancelled");
  assert.equal(r.snapshot.step, "256");
  stopped = run(e, "continue", "1234");
  assert.equal(stopped.step, "1490");
  assert.equal(stopped.stop.kind, "instruction_budget");
  stopped = run(e, "continue", "50000");
  assert.equal(stopped.history.undo, 4096);
  assert.ok(BigInt(stopped.history.oldest) > 0n);
  assert.equal(run(e, "seek", "1", "0").stop.kind, "evicted");
  compile(e, "fn main(){let a=alloc(1);while 1 {store(a,0,1);}}", [], {
    checkpoints: true,
  });
  stopped = run(e, "continue", "80000");
  assert.ok(BigInt(stopped.history.oldest) > 0n);
  assert.ok(stopped.history.checkpoints.length <= 32);
  assert.ok(stopped.history.checkpoint_bytes <= 16 * 1024 * 1024);
  assert.ok(BigInt(stopped.events_truncated_through) > 0n);
  assert.equal(
    e.call({ op: "last_write", object: 0, offset: 9 }).status,
    "unknown",
  );
});

test("real identical-output comparison, occurrence alignment, high-water summary and valid export", async () => {
  const e = await engine();
  compile(e, source("intervals.spool"), tape);
  let left = run(e);
  assert.equal(left.step, "111");
  assert.deepEqual(values(e, "heap"), ["9", "7"]);
  compile(e, source("intervals-flipped.spool"), tape, { preserve: true });
  let right = run(e);
  assert.equal(right.step, "117");
  assert.deepEqual(values(e, "heap"), ["7", "9"]);
  let cmp = e.call({ op: "compare" });
  assert.equal(cmp.same_output, true);
  assert.deepEqual(
    cmp.previous.transcript.map((x) => x.value),
    ["5", "7", "9"],
  );
  const first = cmp.first_destination_difference;
  assert.equal(first.key.function, "post");
  assert.equal(first.key.occurrence, "1");
  assert.equal(first.previous.step, "27");
  assert.equal(first.current.step, "29");
  assert.equal(first.current.offset, 1);
  assert.equal(first.current.origin.step, "13");
  assert.equal(run(e, "seek", "1", first.current.step).step, "29");
  assert.deepEqual(values(e, "heap"), ["0", "5"]);
  assert.equal(
    e.call({ op: "last_write", object: 0, offset: 1 }).event.step,
    "29",
  );
  assert.equal(e.call({ op: "compare" }).same_output, true);
  const exported = e.call({ op: "export", redact: false });
  assert.equal(exported.status, "preview");
  const dir = mkdtempSync(join(tmpdir(), "spoolstep-export-"));
  try {
    const path = join(dir, "recipe.json");
    writeFileSync(path, exported.recipe);
    const nativeReport = nativeValidate(path);
    assert.equal(nativeReport.stop_step, "29");
    assert.equal(
      nativeReport.samples.at(-1).sha256,
      e.call({ op: "fingerprint" }).sha256,
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
  assert.equal(run(e, "seek", "1", first.current.origin.step).current.line, 13);
  const redacted = e.call({ op: "export", redact: true });
  assert.equal(reopen(e, redacted.recipe).status, "view_only");
  compile(e, "fn main(){let a=alloc(1);store(a,0,0);store(a,0,1);return 0;}");
  run(e);
  compile(e, "fn main(){let a=alloc(1);store(a,0,0);return 0;}", [], {
    preserve: true,
  });
  run(e);
  cmp = e.call({ op: "compare" });
  assert.ok(cmp.rows.some((r) => r.relation === "ambiguous"));
  assert.ok(cmp.rows.some((r) => r.relation === "unmatched"));
});

test("malformed, incompatible, missing and divergent recipes leave the committed run available", async () => {
  const e = await engine();
  compile(e, "fn main(){return 7;}");
  run(e);
  const before = e.call({ op: "fingerprint" }).sha256;
  const recipe = JSON.parse(fixtures("replay-v1.json"));
  for (const [change, status] of [
    [(r) => (r.schema = "new"), "incompatible_semantics"],
    [(r) => (r.source = null), "absent_source"],
    [(r) => (r.input = null), "absent_input"],
    [(r) => (r.input = ["501"]), "divergence"],
    [(r) => (r.samples[1].sha256 = "0".repeat(64)), "divergence"],
  ]) {
    const edited = structuredClone(recipe);
    change(edited);
    assert.equal(reopen(e, JSON.stringify(edited)).status, status);
    assert.equal(e.call({ op: "fingerprint" }).sha256, before);
  }
  assert.equal(reopen(e, "{").status, "invalid_recipe");
  assert.equal(reopen(e, " ".repeat(1024 * 1024 + 1)).status, "invalid_recipe");
  assert.equal(e.call({ op: "fingerprint" }).sha256, before);
  const start = e.call({ op: "open_recipe", recipe: JSON.stringify(recipe) });
  assert.equal(start.status, "running");
  assert.equal(e.call({ op: "poll", cancel: true }).status, "cancelled");
  assert.equal(e.call({ op: "fingerprint" }).sha256, before);
});
