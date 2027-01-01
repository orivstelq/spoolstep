import { EngineBridge } from "./bridge.js";
const start = performance.now();
const engine = await EngineBridge.load();
let sourceRevision = 0;
let active = null;
let session = null;
const MAX_ID = 80;
function post(envelope, result, extra = {}) {
  if (result.snapshot?.session) session = result.snapshot.session;
  self.postMessage({
    revision: envelope.revision,
    requestId: envelope.requestId,
    session,
    ...extra,
    result,
  });
}
self.postMessage({
  type: "ready",
  loadMs: performance.now() - start,
  wasmBytes: engine.exports.memory.buffer.byteLength,
});
function poll(job) {
  if (active !== job) return;
  try {
    const result = engine.call({ op: "poll", cancel: job.cancel });
    job.moved += BigInt(result.moved ?? "0");
    job.replayed += BigInt(result.replayed ?? "0");
    if (result.status === "running") {
      if (performance.now() - job.lastProgress > 50) {
        post(job.envelope, result, {
          progress: true,
          moved: job.moved.toString(),
          replayed: job.replayed.toString(),
        });
        job.lastProgress = performance.now();
      }
      setTimeout(() => poll(job), 0);
    } else {
      active = null;
      post(job.envelope, result, {
        moved: job.moved.toString(),
        replayed: job.replayed.toString(),
        elapsedMs: performance.now() - job.started,
        wasmBytes: engine.exports.memory.buffer.byteLength,
      });
    }
  } catch (error) {
    active = null;
    post(job.envelope, {
      status: "worker_failure",
      message: String(error.message ?? error),
    });
  }
}
self.onmessage = ({ data }) => {
  if (
    !data ||
    !Number.isSafeInteger(data.revision) ||
    data.revision < 0 ||
    typeof data.requestId !== "string" ||
    data.requestId.length > MAX_ID ||
    typeof data.request !== "object" ||
    data.request === null
  )
    return;
  if (data.revision < sourceRevision) {
    post(data, { status: "stale" });
    return;
  }
  if (data.revision > sourceRevision) {
    // A newer editor revision cancels the committed prefix of an older job.
    // That job's eventual reply carries its original revision and request id.
    if (active) {
      const old = active;
      old.cancel = true;
      poll(old);
    }
    sourceRevision = data.revision;
  }
  const op = data.request.op;
  if (op === "invalidate") {
    post(data, { status: "invalidated" });
    return;
  }
  if (op === "cancel") {
    if (active) active.cancel = true;
    post(data, { status: "cancellation_requested" });
    return;
  }
  if (
    session !== null &&
    data.session !== session &&
    !["compile", "open_recipe", "swap"].includes(op)
  ) {
    post(data, { status: "stale" });
    return;
  }
  if (active) {
    post(data, { status: "error", message: "A command is running" });
    return;
  }
  try {
    const before = performance.now();
    const result = engine.call(data.request);
    if (result.status === "running") {
      active = {
        envelope: data,
        cancel: false,
        moved: 0n,
        replayed: 0n,
        started: before,
        lastProgress: before,
      };
      const job = active;
      setTimeout(() => poll(job), 0);
    } else
      post(data, result, {
        elapsedMs: performance.now() - before,
        wasmBytes: engine.exports.memory.buffer.byteLength,
      });
  } catch (error) {
    post(data, {
      status: "worker_failure",
      message: String(error.message ?? error),
    });
  }
};
