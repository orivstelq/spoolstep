import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { DapClient } from "./client.mjs";
const root = fileURLToPath(new URL("../../", import.meta.url));
const binary =
  process.env.SPOOLSTEP_DAP ||
  join(root, "adapters/native/target/release/spoolstep-dap");
const recipe =
  process.env.SPOOLSTEP_FAILURE_RECIPE ||
  join(root, ".phase3/ci-fail/case-001.json");
const fixture = (name) => join(root, "tests/fixtures/phase3", name);
const newClient = (t) => {
  const c = new DapClient(binary);
  t.after(() => c.abort());
  return c;
};
const program = (name, input = [], options = {}) => ({
  program: fixture(name),
  input,
  stopOnEntry: true,
  checkpoints: true,
  ...options,
});

test(
  "reopen actual CI failure, inspect operation, source and stale handles",
  { timeout: 10000 },
  async (t) => {
    const c = newClient(t);
    const expected = JSON.parse(readFileSync(recipe, "utf8"));
    await c.open({ recipe });
    let state = await c.state();
    assert.equal(state.step, expected.stop_step);
    assert.equal(state.fingerprint, expected.samples.at(-1).sha256);
    assert.equal(state.stop, "instruction_budget");
    assert.equal(state.last_store.line, 6);
    assert.equal(state.last_store.pc, 9);
    const frames = await c.stack();
    assert.equal(frames.length, 1);
    assert.equal(frames[0].source.sourceReference, 1);
    assert.equal(
      (await c.request("source", { sourceReference: 1 })).content,
      expected.source,
    );
    const locals = await c.locals(frames[0].id);
    assert.equal(locals.values.find((v) => v.name === "qualifies").value, "0");
    assert.equal(
      (
        await c.request("evaluate", {
          expression: "qualifies",
          frameId: frames[0].id,
        })
      ).result,
      "0",
    );
    assert.equal(
      (await c.ask("evaluate", { expression: "1+1" })).success,
      false,
    );
    await c.move("stepBack", { granularity: "instruction" });
    assert.equal((await c.state()).step, "9");
    assert.equal(
      (await c.ask("variables", { variablesReference: locals.ref })).success,
      false,
    );
    assert.equal(
      (await c.ask("scopes", { frameId: frames[0].id })).success,
      false,
    );
    await c.move("stepIn", { granularity: "instruction" });
    assert.equal((await c.state()).fingerprint, expected.samples.at(-1).sha256);
    await c.move("continue");
    state = await c.state();
    assert.equal(state.stop, "halt");
    assert.equal(state.result, "10901");
    assert.equal(
      (await c.request("evaluate", { expression: "$result" })).result,
      "10901",
    );
    await c.close();
  },
);

test(
  "source visits, recursive frame selection, source next, stepIn and stepOut",
  { timeout: 10000 },
  async (t) => {
    const c = newClient(t);
    let source = { path: fixture("recursive.spool") };
    await c.open(program("recursive.spool"), async (c) => {
      let r = await c.request("setBreakpoints", {
        source,
        breakpoints: [
          { line: 3 },
          { line: 99 },
          { line: 4, condition: "true" },
        ],
      });
      assert.deepEqual(
        r.breakpoints.map((b) => b.verified),
        [true, false, false],
      );
    });
    await c.move("stepIn");
    assert.equal((await c.stack())[0].line, 2);
    await c.move("continue");
    assert.equal((await c.stack())[0].line, 3);
    await c.move("continue");
    const frames = await c.stack();
    assert.equal(frames.length, 3);
    assert.equal(
      (await c.request("evaluate", { expression: "n", frameId: frames[0].id }))
        .result,
      "1",
    );
    assert.equal(
      (await c.request("evaluate", { expression: "n", frameId: frames[1].id }))
        .result,
      "2",
    );
    await c.move("next");
    assert.equal((await c.stack())[0].line, 4);
    assert.equal(
      (await c.ask("evaluate", { expression: "n", frameId: frames[0].id }))
        .success,
      false,
    );
    await c.move("stepOut");
    assert.equal((await c.stack()).length, 2);
    await c.request("setBreakpoints", { source, breakpoints: [] });
    await c.move("continue");
    assert.equal((await c.state()).result, "3");
    await c.close();
  },
);

test(
  "same-line loops honor breakpoint visits and reverse search",
  { timeout: 10000 },
  async (t) => {
    const c = newClient(t);
    await c.open(program("loop.spool", [], { steps: 3000 }), async (c) => {
      await c.request("setBreakpoints", {
        source: { path: fixture("loop.spool") },
        breakpoints: [{ line: 1 }],
      });
    });
    await c.move("continue");
    const first = await c.state();
    assert.equal(first.stop, "breakpoint");
    await c.move("continue");
    const second = await c.state();
    assert.ok(BigInt(second.step) > BigInt(first.step));
    assert.equal(second.stop, "breakpoint");
    await c.move("reverseContinue");
    assert.equal((await c.state()).step, first.step);
    await c.close();
  },
);

test(
  "data breakpoints ignore same-value stores, reverse changes, aliases and cycles",
  { timeout: 10000 },
  async (t) => {
    const c = newClient(t);
    await c.open(program("alias.spool"));
    for (let i = 0; i < 3; i++)
      await c.move("stepIn", { granularity: "instruction" });
    let frames = await c.stack();
    let locals = await c.locals(frames[0].id);
    let ref = locals.values.find((v) => v.name === "a").variablesReference;
    assert.ok(ref > 0);
    const info = await c.request("dataBreakpointInfo", {
      variablesReference: ref,
      name: "[0]",
    });
    assert.equal(info.dataId, "cell:0:0");
    let data = await c.request("setDataBreakpoints", {
      breakpoints: [
        { dataId: info.dataId, accessType: "read" },
        { dataId: info.dataId, accessType: "write" },
      ],
    });
    assert.deepEqual(
      data.breakpoints.map((b) => b.verified),
      [false, true],
    );
    let stop = await c.move("continue");
    assert.equal(stop.reason, "data breakpoint");
    assert.equal(
      (await c.request("evaluate", { expression: "@0[0]" })).result,
      "7",
    );
    assert.equal((await c.state()).last_store.before, "0");
    await c.move("reverseContinue");
    assert.equal(
      (await c.request("evaluate", { expression: "@0[0]" })).result,
      "0",
    );
    await c.request("setDataBreakpoints", { breakpoints: [] });
    await c.move("continue");
    assert.equal((await c.state()).result, "@0");
    const object = await c.request("evaluate", { expression: "@0" });
    const cells = (
      await c.request("variables", {
        variablesReference: object.variablesReference,
      })
    ).variables;
    assert.equal(cells[0].value, "7");
    assert.equal(cells[1].variablesReference, object.variablesReference);
    await c.close();
  },
);

test(
  "exact integers, large array paging and trap information",
  { timeout: 10000 },
  async (t) => {
    let c = newClient(t);
    const values = [
      "-9223372036854775808",
      "9223372036854775807",
      "9007199254740992",
      "9007199254740993",
    ];
    await c.open(program("signed.spool", values));
    await c.move("continue");
    let state = await c.state();
    assert.equal(state.result, values[3]);
    for (let i = 0; i < 4; i++)
      assert.equal(
        (await c.request("evaluate", { expression: `$output[${i}]` })).result,
        values[i],
      );
    await c.close();
    c = newClient(t);
    await c.open(program("paged.spool"));
    await c.move("continue");
    const object = await c.request("evaluate", { expression: "@0" });
    assert.equal(object.indexedVariables, 4096);
    const page = (
      await c.request("variables", {
        variablesReference: object.variablesReference,
        start: 0,
        count: 4096,
      })
    ).variables;
    assert.equal(page.length, 128);
    assert.equal(page[0].variablesReference, object.variablesReference);
    assert.equal(
      (
        await c.request("variables", {
          variablesReference: object.variablesReference,
          start: 4090,
          count: 64,
        })
      ).variables.length,
      6,
    );
    await c.close();
    c = newClient(t);
    await c.open(program("overflow.spool", ["9223372036854775807"]));
    let stop = await c.move("continue");
    assert.equal(stop.reason, "exception");
    state = await c.state();
    assert.equal(state.stop, "trap");
    const info = await c.request("exceptionInfo", { threadId: 1 });
    assert.match(info.description, /overflow/);
    await c.move("continue");
    assert.equal((await c.state()).step, state.step);
    await c.close();
  },
);

test(
  "bounded infinite loop, eviction, cooperative pause and running disconnect",
  { timeout: 10000 },
  async (t) => {
    let c = newClient(t);
    await c.open(
      program("loop.spool", [], {
        steps: 10000,
        checkpoints: false,
        history: 4,
      }),
    );
    await c.move("continue");
    const state = await c.state();
    assert.equal(state.step, "10000");
    assert.equal(state.oldest, "9996");
    assert.equal(state.stop, "instruction_budget");
    await c.move("spoolstep/seek", { step: "0" });
    assert.equal((await c.state()).fingerprint, state.fingerprint);
    assert.equal((await c.state()).stop, "evicted");
    await c.close();
    c = newClient(t);
    await c.open(program("loop.spool", [], { steps: 1000000 }));
    const stop = c.event("stopped");
    await c.request("continue", { threadId: 1 });
    await c.request("pause", { threadId: 1 });
    await stop;
    let paused = await c.state();
    assert.equal(paused.stop, "cancelled");
    assert.ok(BigInt(paused.step) < 1000000n);
    await c.move("stepIn", { granularity: "instruction" });
    assert.equal(BigInt((await c.state()).step), BigInt(paused.step) + 1n);
    await c.request("continue", { threadId: 1 });
    await c.close();
  },
);

test(
  "DAP round trips and cold launch measurement",
  { timeout: 10000 },
  async (t) => {
    const started = performance.now();
    const c = newClient(t);
    await c.open(program("recursive.spool"));
    const cold = performance.now() - started;
    const rounds = [];
    for (let i = 0; i < 30; i++) {
      const begin = performance.now();
      await c.state();
      rounds.push(performance.now() - begin);
    }
    await c.close();
    const evidence =
      process.env.PHASE3_EVIDENCE_DIR || join(root, ".phase3/editor");
    mkdirSync(evidence, { recursive: true });
    writeFileSync(
      join(evidence, "dap-performance.json"),
      JSON.stringify(
        { coldLaunchMs: cold, stateRoundTripMs: rounds },
        null,
        2,
      ) + "\n",
    );
    console.log(
      "DAP cold launch ms",
      cold.toFixed(2),
      "median state round trip ms",
      [...rounds].sort((a, b) => a - b)[15].toFixed(3),
    );
  },
);
