const assert = require("node:assert/strict");
const fs = require("node:fs");
const vscode = require("vscode");

exports.run = async function run() {
  const path = process.env.SPOOLSTEP_FAILURE_RECIPE;
  const reportPath = process.env.SPOOLSTEP_HOST_REPORT;
  if (!path || !reportPath)
    throw new Error("isolated smoke requires a local recipe and report path");
  const extension = vscode.extensions.getExtension(
    "spoolstep-local.spoolstep-debugger",
  );
  assert.ok(
    extension,
    "installed Spoolstep VSIX is not visible to the extension host",
  );
  await extension.activate();
  const events = [];
  let waiters = [];
  let activeSession;
  const tracker = vscode.debug.registerDebugAdapterTrackerFactory("spoolstep", {
    createDebugAdapterTracker(session) {
      activeSession = session;
      return {
        onDidSendMessage(message) {
          if (message.type === "event" && message.event === "stopped") {
            events.push(message.body);
            for (const resolve of waiters) resolve(message.body);
            waiters = [];
          }
        },
      };
    },
  });
  function stopped() {
    return new Promise((resolve, reject) => {
      const timer = setTimeout(
        () => reject(new Error("timed out waiting for editor stop")),
        15000,
      );
      waiters.push((value) => {
        clearTimeout(timer);
        resolve(value);
      });
    });
  }
  try {
    const first = stopped();
    assert.equal(
      await vscode.debug.startDebugging(undefined, {
        name: "CI failure recipe",
        type: "spoolstep",
        request: "launch",
        recipe: path,
      }),
      true,
    );
    await first;
    assert.ok(activeSession);
    const state = await activeSession.customRequest("spoolstep/state");
    const recipe = JSON.parse(fs.readFileSync(path, "utf8"));
    assert.equal(state.step, recipe.stop_step);
    assert.equal(state.fingerprint, recipe.samples.at(-1).sha256);
    assert.equal(state.last_store.line, 6);
    assert.equal(state.last_store.pc, 9);
    const trace = await activeSession.customRequest("stackTrace", {
      threadId: 1,
    });
    assert.equal(trace.stackFrames[0].line, 7); // position after storing qualifies, before discount initialization
    const local = await activeSession.customRequest("evaluate", {
      expression: "qualifies",
      frameId: trace.stackFrames[0].id,
    });
    assert.equal(local.result, "0");
    const backwards = stopped();
    await activeSession.customRequest("stepBack", {
      threadId: 1,
      granularity: "instruction",
    });
    await backwards;
    assert.equal(
      (await activeSession.customRequest("spoolstep/state")).step,
      String(BigInt(recipe.stop_step) - 1n),
    );
    const forwards = stopped();
    await activeSession.customRequest("stepIn", {
      threadId: 1,
      granularity: "instruction",
    });
    await forwards;
    assert.equal(
      (await activeSession.customRequest("spoolstep/state")).fingerprint,
      state.fingerprint,
    );
    fs.writeFileSync(
      reportPath,
      JSON.stringify(
        {
          status: "passed",
          editorVersion: vscode.version,
          extensionVersion: extension.packageJSON.version,
          step: state.step,
          fingerprint: state.fingerprint,
          decision: local.result,
          coordinate: state.last_store,
          stops: events.map((e) => e.reason),
        },
        null,
        2,
      ) + "\n",
    );
    await vscode.debug.stopDebugging(activeSession);
  } catch (error) {
    fs.writeFileSync(
      reportPath,
      JSON.stringify(
        {
          status: "failed",
          message: String(error),
          stops: events.map((e) => e.reason),
        },
        null,
        2,
      ) + "\n",
    );
    if (activeSession)
      await vscode.debug.stopDebugging(activeSession).catch(() => {});
    throw error;
  } finally {
    tracker.dispose();
  }
};
