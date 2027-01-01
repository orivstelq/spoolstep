const $ = (id) => document.getElementById(id);
const escape = (value) =>
  String(value ?? "").replace(
    /[&<>"']/g,
    (c) =>
      ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[
        c
      ],
  );
const displayValue = (v) =>
  v == null ? "—" : v.kind === "reference" ? `@${v.id}` : v.value;
const valueHtml = (v) =>
  v?.kind === "reference"
    ? `<button class="reference" data-ref="${v.id}" aria-label="Inspect object ${v.id}">@${v.id} ↗</button>`
    : `<span class="value">${escape(displayValue(v))}</span>`;
const $source = $("source");
let worker,
  workerReady,
  readyResolve,
  sourceRevision = 0,
  nextRequest = 0,
  session = null;
let pending = new Map(),
  snapshot = null,
  busy = false,
  dirty = true,
  examples = [],
  hasPrevious = false;
let view = "locals",
  objectId = 0,
  viewOffset = 0,
  bytecodeOffset = 0,
  frameDepth = 0,
  functionId = 0;
let compareOffset = 0,
  currentComparison = null,
  currentExport = null,
  recoveryRecipe = null,
  pendingRecipe = null,
  demoRunning = false;
let selectedFilename = "intervals.spool";
const telemetry = {
  loadMs: null,
  lastCommandMs: null,
  wasmBytes: null,
  renderMs: null,
  lastMoved: "0",
  lastReplayed: "0",
};
// Public read-only values for local browser qualification. No persistence or transmission.
Object.defineProperty(window, "spoolstepMeasurements", {
  get: () => ({ ...telemetry }),
});

function status(message, type = "") {
  $("execution-status").className = `exec-status ${type}`;
  $("execution-status").lastElementChild.textContent = message;
}
function diagnostic(message = "", type = "") {
  $("diagnostic").className = `diagnostic ${type}`;
  $("diagnostic").textContent = message;
}
function startWorker() {
  workerReady = new Promise((resolve) => {
    readyResolve = resolve;
  });
  worker = new Worker(new URL("./worker.js", import.meta.url), {
    type: "module",
  });
  $("runtime-status").textContent = "Loading local engine";
  worker.onmessage = ({ data }) => {
    if (data.type === "ready") {
      telemetry.loadMs = data.loadMs;
      telemetry.wasmBytes = data.wasmBytes;
      $("runtime-status").textContent = "Local WebAssembly";
      readyResolve(true);
      return;
    }
    const p = pending.get(data.requestId);
    if (!p || data.revision !== sourceRevision || p.revision !== sourceRevision)
      return;
    if (data.progress) {
      $("step-number").textContent = data.result.step ?? snapshot?.step ?? "0";
      status(
        `${data.result.phase === "verify" ? "Verifying recipe" : "Running"} · step ${data.result.step}`,
      );
      return;
    }
    pending.delete(data.requestId);
    if (data.session != null) session = data.session;
    if (data.elapsedMs != null) telemetry.lastCommandMs = data.elapsedMs;
    if (data.wasmBytes != null) telemetry.wasmBytes = data.wasmBytes;
    if (data.moved != null) telemetry.lastMoved = data.moved;
    if (data.replayed != null) telemetry.lastReplayed = data.replayed;
    p.resolve(data.result);
    if (data.result.status === "worker_failure")
      hardTerminate(data.result.message);
  };
  worker.onerror = (event) => {
    readyResolve(false);
    hardTerminate(event.message || "Worker failed to load");
  };
}
function abandonPending() {
  for (const p of pending.values()) p.resolve({ status: "stale" });
  pending.clear();
}
function revise() {
  sourceRevision++;
  abandonPending();
  busy = false;
  dirty = true;
  snapshot = null;
  $("hard-stop").hidden = true;
  renderControls();
  return sourceRevision;
}
async function request(requestBody, expectedRevision = sourceRevision) {
  if (!(await workerReady) || expectedRevision !== sourceRevision)
    return { status: "stale" };
  const requestId = String(++nextRequest);
  return new Promise((resolve) => {
    pending.set(requestId, { resolve, revision: expectedRevision });
    worker.postMessage({
      revision: expectedRevision,
      requestId,
      session,
      request: requestBody,
    });
  });
}
function invalidate() {
  const rev = revise();
  request({ op: "invalidate" }, rev);
  $("step-number").textContent = "—";
  $("bytecode").innerHTML =
    '<p class="empty">Compile the edited source to inspect bytecode.</p>';
  $("inspector").innerHTML =
    '<p class="empty">Compile the edited source to inspect state.</p>';
  $("result-value").textContent = "—";
  $("output-preview").innerHTML = '<p class="empty">New source revision.</p>';
  $("history-label").textContent = "New source revision";
  $("timeline-track").replaceChildren();
  $("checkpoint-points").replaceChildren();
  $("timeline-min").textContent = "—";
  $("timeline-max").textContent = "—";
  $("timeline-metadata").textContent = "Compile to establish history";
  $("inspector-context").replaceChildren();
  $("inspector-page").replaceChildren();
  $("bytecode-page").replaceChildren();
  $("frame").replaceChildren();
  $("function").replaceChildren();
  $("frame-summary").textContent = "No live frame";
  $("current-instruction").textContent = "Compile to inspect";
  $("bp-summary").textContent = "No active breakpoints";
  $("watch-summary").textContent = "No active watches";
  $("input-position").textContent = "Input —";
  $("write-query").hidden = true;
  renderGutter();
  status("Source or tape changed · compile to run", "warning");
  diagnostic("");
}
function hardTerminate(reason = "Worker terminated by operator") {
  if (worker) worker.terminate();
  readyResolve?.(false);
  revise();
  session = null;
  status(
    `${reason}. Committed state is unavailable. Recover from a recipe.`,
    "error",
  );
  $("runtime-status").textContent = "Worker restarting";
  $("recover").hidden = !recoveryRecipe;
  startWorker();
  renderControls();
}
function tapeInput() {
  if (!$("tape").value.trim()) return [];
  const values = $("tape")
    .value.split(",")
    .map((s) => s.trim());
  if (
    values.length > 4096 ||
    values.some((s) => !/^-?(0|[1-9]\d*)$/.test(s) || s === "-0")
  )
    throw new Error(
      "Tape requires up to 4,096 canonical signed integers separated by commas.",
    );
  for (const s of values) {
    const n = BigInt(s);
    if (n < -(1n << 63n) || n > (1n << 63n) - 1n)
      throw new Error("Tape integer exceeds signed 64-bit range.");
  }
  return values;
}
function budget() {
  const n = Number($("budget").value);
  if (!Number.isSafeInteger(n) || n < 1 || n > 1000000)
    throw new Error("Instruction budget must be between 1 and 1,000,000.");
  return String(n);
}
function setEditor(
  source,
  tape,
  filename = "program.spool",
  checkpoints = true,
) {
  $source.value = source;
  $("tape").value = Array.isArray(tape) ? tape.join(",") : tape;
  $("checkpoints").checked = checkpoints;
  selectedFilename = filename;
  $("source-filename").textContent = filename;
  $source.scrollTop = 0;
  invalidate();
}
async function compileProgram(preserve = true) {
  let tape;
  try {
    tape = tapeInput();
    if (new TextEncoder().encode($source.value).length > 65536)
      throw new Error("Source exceeds 64 KiB.");
  } catch (e) {
    diagnostic(e.message, "error");
    return false;
  }
  const rev = revise();
  busy = true;
  renderControls();
  status("Compiling source");
  diagnostic("");
  const result = await request(
    {
      op: "compile",
      source: $source.value,
      tape,
      checkpoints: $("checkpoints").checked,
      preserve,
    },
    rev,
  );
  if (rev !== sourceRevision) return false;
  busy = false;
  if (result.status === "ready") {
    dirty = false;
    hasPrevious = result.has_previous;
    resetInspection();
    applySnapshot(result.snapshot);
    status("Ready · compiled");
    return true;
  }
  if (result.status === "diagnostic") {
    diagnostic(`Line ${result.error.line}: ${result.error.message}`, "error");
    status("Compilation failed", "error");
    if (result.error.line) jumpLine(result.error.line, false);
  } else if (result.status !== "stale") {
    diagnostic(result.message || result.detail || result.status, "error");
    status("Compilation unavailable", "error");
  }
  renderControls();
  return false;
}
async function runCommand(action, target = null) {
  if (busy || dirty || !snapshot) return false;
  let count = "1";
  try {
    if (action === "continue" || action === "reverse_continue")
      count = budget();
    if (
      action === "seek" &&
      (!/^\d+$/.test(String(target)) || BigInt(target) > 18446744073709551615n)
    )
      throw new Error("Seek needs a nonnegative u64 instruction count.");
  } catch (e) {
    status(e.message, "error");
    return false;
  }
  const rev = sourceRevision;
  busy = true;
  renderControls();
  status(action === "seek" ? `Seeking to ${target}` : "Executing instructions");
  const result = await request(
    {
      op: "begin",
      action,
      count,
      target: target === null ? null : BigInt(target).toString(),
    },
    rev,
  );
  if (rev !== sourceRevision) return false;
  busy = false;
  if (result.status === "stopped") {
    applySnapshot(result.snapshot);
    return true;
  }
  if (result.status !== "stale") {
    status(result.message || result.detail || result.status, "error");
    renderControls();
  }
  return false;
}
function stopDescription(s) {
  const kind = s.stop.kind;
  if (kind === "halt") return `Halted · result ${displayValue(s.result)}`;
  if (kind === "trap")
    return `Trap · line ${s.stop.error.line} · ${s.stop.error.message}`;
  if (kind === "breakpoint") return `Breakpoint · line ${s.stop.line}`;
  if (kind === "watch")
    return `${s.stop.reverse ? "Reverse watch" : "Watch"} · ${displayValue(s.stop.change.before)} → ${displayValue(s.stop.change.after)}`;
  if (kind === "instruction_budget") return "Instruction budget exhausted";
  if (kind === "replay_budget") return "Replay budget exhausted";
  if (kind === "history_exhausted") return "Retained history exhausted";
  if (kind === "cancelled")
    return "Cancelled · completed instructions preserved";
  if (kind === "no_stops") return "No enabled breakpoints or watches";
  if (s.stop.error)
    return `${kind.replaceAll("_", " ")} · ${s.stop.error.message}`;
  return s.current ? `Paused · line ${s.current.line}` : "Paused";
}
function renderControls() {
  const disabled = busy || dirty || !snapshot;
  for (const id of ["step", "back", "continue", "reverse", "seek-go", "export"])
    $(id).disabled = disabled;
  $("timeline").disabled =
    disabled || snapshot.history.oldest === snapshot.history.newest;
  for (const button of $("checkpoint-points").querySelectorAll("button"))
    button.disabled = disabled;
  $("break-form").querySelector("button").disabled = disabled;
  $("frame").disabled = disabled || !snapshot?.frames.length;
  $("function").disabled = disabled || !snapshot?.functions.length;
  $("compile").disabled = busy;
  $("reset").disabled = busy;
  $("cancel").disabled = !busy;
  $("hard-stop").hidden = !busy;
  $("demo").disabled = busy || demoRunning;
  $("compare-demo").disabled = busy || demoRunning;
  $("compare-tab").disabled = busy;
}
function resetInspection() {
  view = "locals";
  objectId = 0;
  viewOffset = 0;
  bytecodeOffset = 0;
  frameDepth = 0;
  functionId = 0;
  for (const tab of document.querySelectorAll("[data-view]"))
    tab.setAttribute("aria-selected", String(tab.dataset.view === "locals"));
  $("inspector-context").replaceChildren();
  $("inspector-page").replaceChildren();
  $("bytecode-page").replaceChildren();
  $("write-query").hidden = true;
}
function applySnapshot(next) {
  const renderStart = performance.now();
  snapshot = next;
  session = next.session;
  $("step-number").textContent = next.step;
  $("seek").value = next.step;
  const kind = next.stop.kind;
  status(
    stopDescription(next),
    ["trap", "evicted", "unsupported", "replay_failed"].includes(kind)
      ? "error"
      : [
            "cancelled",
            "instruction_budget",
            "history_exhausted",
            "replay_budget",
          ].includes(kind)
        ? "warning"
        : "",
  );
  if (next.current) {
    functionId = next.current.function;
    bytecodeOffset = Math.floor(next.current.pc / 64) * 64;
    $("current-instruction").textContent =
      `Line ${next.current.line} · ${next.current.operation}`;
  } else {
    $("current-instruction").textContent =
      kind === "halt" ? "Program halted" : "No next instruction";
    if (!next.functions.some((f) => f.index === functionId)) {
      functionId = 0;
      bytecodeOffset = 0;
    }
  }
  if (view === "heap" && objectId >= next.heap_objects) {
    view = "heap_objects";
    viewOffset = 0;
  }
  const selectedCount = {
    locals: next.frames.at(-1)?.locals ?? 0,
    heap_objects: next.heap_objects,
    stack: next.operands,
    transcript: next.transcript,
    input: next.input_count,
    events: next.events,
  }[view];
  if (selectedCount != null && viewOffset >= selectedCount)
    viewOffset = Math.max(0, Math.floor((selectedCount - 1) / 32) * 32);
  frameDepth = next.frames.length ? next.frames.length - 1 : 0;
  $("frame").innerHTML = next.frames
    .map(
      (f) =>
        `<option value="${f.depth}" ${f.depth === frameDepth ? "selected" : ""}>${escape(f.name)} · frame ${f.depth}</option>`,
    )
    .join("");
  $("frame-summary").textContent = next.frames.length
    ? `${next.frames.length} frame${next.frames.length === 1 ? "" : "s"}`
    : "No live frame";
  $("function").innerHTML = next.functions
    .map(
      (f) =>
        `<option value="${f.index}" ${f.index === functionId ? "selected" : ""}>${escape(f.name)}</option>`,
    )
    .join("");
  $("result-value").textContent = displayValue(next.result);
  $("input-position").textContent =
    `Input ${next.consumed_input} / ${next.input_count}`;
  $("bp-summary").textContent = next.breakpoints.length
    ? `Breakpoints ${next.breakpoints.join(", ")}`
    : "No breakpoints";
  if (next.current) {
    const top = (next.current.line - 1) * 24;
    if (
      top < $source.scrollTop ||
      top + 24 > $source.scrollTop + $source.clientHeight
    )
      $source.scrollTop = Math.max(0, top - 48);
  }
  renderWatchSummary();
  renderGutter();
  renderTimeline();
  renderControls();
  $("write-query").hidden = true;
  refreshBytecode();
  refreshInspector();
  refreshOutput();
  telemetry.renderMs = performance.now() - renderStart;
}
function renderGutter() {
  const total = Math.max(1, $source.value.split("\n").length);
  const scroll = $source.scrollTop;
  const first = Math.floor(scroll / 24);
  const visible = Math.ceil(($source.clientHeight || 450) / 24) + 2;
  let html = "";
  const active = snapshot?.current?.line;
  const breaks = snapshot?.breakpoints ?? [];
  for (let i = first; i < Math.min(total, first + visible); i++) {
    const line = i + 1;
    const bp = breaks.includes(line);
    html += `<button data-line="${line}" class="${bp ? "breakpoint" : ""} ${active === line ? "current" : ""}" aria-label="${bp ? "Remove" : "Add"} breakpoint at line ${line}" aria-pressed="${bp}" ${dirty || busy ? "disabled" : ""}>${line}</button>`;
  }
  $("gutter").innerHTML = html;
  const firstButton = $("gutter").firstElementChild;
  if (firstButton) firstButton.style.marginTop = `-${scroll % 24}px`;
}
function jumpLine(line, focus = true) {
  const lines = $source.value.split("\n");
  if (line < 1 || line > lines.length) return;
  let start = 0;
  for (let i = 0; i < line - 1; i++) start += lines[i].length + 1;
  $source.setSelectionRange(start, start + lines[line - 1].length);
  $source.scrollTop = Math.max(0, (line - 3) * 24);
  renderGutter();
  if (focus) $source.focus({ preventScroll: true });
}
function renderTimeline() {
  const h = snapshot.history,
    oldest = BigInt(h.oldest),
    newest = BigInt(h.newest),
    step = BigInt(snapshot.step);
  $("history-label").textContent =
    `Retained ${h.oldest}–${h.newest} · ${h.undo} undo · ${h.checkpoints.length} checkpoints`;
  $("timeline-min").textContent = h.oldest;
  $("timeline-max").textContent = h.newest;
  $("timeline-metadata").textContent =
    `◆ ${h.checkpoints.length} checkpoints · ${(h.checkpoint_bytes / 1024).toFixed(1)} KiB logical · ${oldest > 0n ? "evicted prefix" : "from start"}`;
  const track = $("timeline-track");
  track.replaceChildren();
  const div = (cls, width, left) => {
    const el = document.createElement("span");
    el.className = cls;
    if (width !== null) el.style.width = `${width}%`;
    if (left !== null) el.style.left = `${left}%`;
    track.append(el);
  };
  const ratio = (x, total) =>
    total === 0n ? 0 : Number((x * 1000n) / total) / 10;
  div("lost", ratio(oldest, newest), null);
  div("retained", 100 - ratio(oldest, newest), null);
  for (const cp of h.checkpoints)
    div("marker", null, ratio(BigInt(cp.step), newest));
  div("marker current-marker", null, Math.min(99.8, ratio(step, newest)));
  $("checkpoint-points").innerHTML = h.checkpoints.length
    ? h.checkpoints
        .map(
          (cp) =>
            `<button data-jump="${escape(cp.step)}" aria-label="Seek checkpoint ${escape(cp.step)}">${escape(cp.step)} <small>· ${cp.bytes} B</small></button>`,
        )
        .join("")
    : '<span class="muted">Checkpoints are disabled.</span>';
  $("timeline").value =
    newest === oldest
      ? "0"
      : String(((step - oldest) * 1000n) / (newest - oldest));
  $("timeline").disabled = dirty || busy || newest === oldest;
}
function samePage(page) {
  return (
    snapshot &&
    page?.session === snapshot.session &&
    page.revision === snapshot.revision
  );
}
function pager(id, page, changePage) {
  const total = page.total,
    offset = page.offset,
    count = page.items.length;
  $(id).innerHTML =
    `<button data-dir="-1" ${offset === 0 ? "disabled" : ""}>‹ Prev</button><span>${total ? offset + 1 : 0}–${offset + count} / ${total}</span><button data-dir="1" ${offset + count >= total ? "disabled" : ""}>Next ›</button>`;
  $(id).onclick = (e) => {
    const dir = e.target.closest("button")?.dataset.dir;
    if (dir) changePage(Number(dir));
  };
}
async function refreshBytecode() {
  if (!snapshot || busy || dirty) return;
  const rev = sourceRevision,
    id = functionId,
    offset = bytecodeOffset;
  const r = await request(
    { op: "inspect", kind: "bytecode", index: id, offset, limit: 64 },
    rev,
  );
  if (!samePage(r.page) || id !== functionId || offset !== bytecodeOffset)
    return;
  $("bytecode").innerHTML = r.page.items.length
    ? r.page.items
        .map(
          (i) =>
            `<div class="bytecode-row ${snapshot.current?.function === id && snapshot.current?.pc === i.pc ? "current" : ""}"><span class="pc">${String(i.pc).padStart(3, "0")}</span><button class="line-number" data-source-line="${i.line}" aria-label="Show source line ${i.line}">L${i.line}</button><span class="operation">${escape(i.operation)}</span></div>`,
        )
        .join("")
    : '<p class="empty">No instructions.</p>';
  const current = $("bytecode").querySelector(".current");
  if (current) {
    const top = current.offsetTop - $("bytecode").offsetTop;
    if (top < 0 || top + current.offsetHeight > $("bytecode").clientHeight)
      $("bytecode").scrollTop = Math.max(
        0,
        current.offsetTop - $("bytecode").offsetTop - 90,
      );
  }
  pager("bytecode-page", r.page, (dir) => {
    bytecodeOffset = Math.max(0, offset + dir * 64);
    refreshBytecode();
  });
}
function watchMatches(target) {
  return (snapshot?.watches ?? []).some(
    (w) =>
      w.kind === target.kind &&
      (w.kind === "cell"
        ? w.object === target.object && w.offset === target.offset
        : w.function === target.function && w.slot === target.slot),
  );
}
function watchButton(target) {
  const watch = watchMatches(target);
  return `<button data-watch="${target.kind}:${target.kind === "cell" ? target.object : target.function}:${target.kind === "cell" ? target.offset : target.slot}" aria-pressed="${watch}">${watch ? "Unwatch" : "Watch"}</button>`;
}
function renderWatchSummary() {
  const watches = snapshot.watches;
  $("watch-summary").innerHTML = watches.length
    ? `Watches ${watches.map((w) => `<button data-watch="${w.kind}:${w.kind === "cell" ? w.object : w.function}:${w.kind === "cell" ? w.offset : w.slot}" aria-label="Remove watch">${w.kind === "cell" ? `@${w.object}:${w.offset}` : `${escape(snapshot.functions[w.function]?.name)}:${w.slot}`} ×</button>`).join("")}`
    : "No watches";
}
function selectView(next, index = 0) {
  view = next;
  objectId = next === "heap" ? index : objectId;
  viewOffset = 0;
  $("write-query").hidden = true;
  for (const tab of document.querySelectorAll("[data-view]"))
    tab.setAttribute(
      "aria-selected",
      String(tab.dataset.view === (next === "heap" ? "heap_objects" : next)),
    );
  refreshInspector();
}
async function refreshInspector() {
  if (!snapshot || busy || dirty) return;
  const kind = view,
    index = kind === "locals" ? frameDepth : kind === "heap" ? objectId : 0,
    offset = viewOffset,
    rev = sourceRevision;
  if (kind === "locals" && !snapshot.frames.length) {
    $("inspector").innerHTML =
      '<p class="empty">No live frame at this position.</p>';
    $("inspector-page").replaceChildren();
    $("inspector-context").replaceChildren();
    return;
  }
  const r = await request(
    { op: "inspect", kind, index, offset, limit: 32 },
    rev,
  );
  if (
    kind !== view ||
    offset !== viewOffset ||
    (kind === "heap" && index !== objectId) ||
    (kind === "locals" && index !== frameDepth)
  )
    return;
  if (!samePage(r.page)) {
    if (r.status === "error") {
      $("inspector").innerHTML = `<p class="empty">${escape(r.message)}</p>`;
      $("inspector-context").replaceChildren();
      $("inspector-page").replaceChildren();
    }
    return;
  }
  const page = r.page,
    last = snapshot.last_store,
    items = page.items;
  const valueChanged =
    last && displayValue(last.before) !== displayValue(last.after);
  $("inspector-context").innerHTML =
    kind === "heap"
      ? `<button data-heap-back>‹ Objects</button> Object @${index} · ${page.total} cells`
      : kind === "events"
        ? `Observed heap stores · newest first${snapshot.events_truncated_through !== "0" ? " · older events truncated" : ""}`
        : kind === "locals"
          ? `Frame ${index} · slots${last?.location?.kind === "local" && index === snapshot.frames.length - 1 ? ` · <button data-store-line="${last.line}">Last store L${last.line} · pc ${last.pc}</button>` : ""}`
          : "";
  const render = (item) => {
    if (kind === "locals") {
      const target = {
        kind: "local",
        function: item.function,
        slot: item.slot,
      };
      const changed =
        last?.location?.kind === "local" &&
        last.location.function === item.function &&
        last.location.slot === item.slot &&
        index === snapshot.frames.length - 1;
      return `<div class="data-row ${changed ? (valueChanged ? "changed" : "stored") : ""}"><span class="label">${escape(item.name)} <small>· ${item.slot}</small></span>${valueHtml(item.value)}${watchButton(target)}</div>`;
    }
    if (kind === "heap_objects")
      return `<div class="data-row"><span class="label">Object @${item.id}</span><span class="value">${item.length} cells</span><button data-ref="${item.id}">Open ›</button></div>`;
    if (kind === "heap") {
      const target = { kind: "cell", object: index, offset: item.index };
      const changed =
        last?.location?.kind === "cell" &&
        last.location.object === index &&
        last.location.offset === item.index;
      return `<div class="data-row ${changed ? (valueChanged ? "changed" : "stored") : ""}"><span class="label">[${item.index}]</span>${valueHtml(item.value)}<button data-write="${index}:${item.index}">Last write</button>${watchButton(target)}</div>`;
    }
    if (kind === "events") {
      const e = item.event;
      return `<div class="data-row"><span class="label">${escape(e.key.function)} #${e.key.occurrence}<br>@${e.object}[${e.offset}] · step ${escape(e.step)}</span><span class="value">${escape(displayValue(e.before))} → ${escape(displayValue(e.after))}</span><button data-jump="${escape(e.step)}" ${item.accessible ? "" : "disabled"}>${item.accessible ? "Go" : "Evicted"}</button></div>`;
    }
    return `<div class="data-row"><span class="label">${kind === "input" && item.index < snapshot.consumed_input ? "✓ " : ""}${item.index}</span>${valueHtml(item.value)}</div>`;
  };
  $("inspector").innerHTML = items.length
    ? items.map(render).join("")
    : `<p class="empty">${kind === "heap_objects" ? "No allocated objects." : kind === "events" ? "No observed heap stores." : "No values at this position."}</p>`;
  pager("inspector-page", page, (dir) => {
    viewOffset = Math.max(0, offset + dir * 32);
    refreshInspector();
  });
}
async function refreshOutput() {
  if (!snapshot || dirty || busy) return;
  const r = await request({
    op: "inspect",
    kind: "transcript",
    offset: Math.max(0, snapshot.transcript - 12),
    limit: 12,
  });
  if (!samePage(r.page)) return;
  $("output-preview").innerHTML = r.page.items.length
    ? r.page.items
        .map((i) => `<span class="output-value">${valueHtml(i.value)}</span>`)
        .join("")
    : '<p class="empty">No values emitted yet.</p>';
  if (r.page.offset > 0)
    $("output-preview").insertAdjacentHTML(
      "afterbegin",
      `<span class="muted">… ${r.page.offset} earlier</span>`,
    );
}
async function configureWatch(spec) {
  const [kind, a, b] = spec.split(":");
  const target =
    kind === "cell"
      ? { kind, object: Number(a), offset: Number(b) }
      : { kind, function: Number(a), slot: Number(b) };
  if (!snapshot || dirty || busy) return;
  const r = await request({
    op: "watch",
    target,
    enabled: !watchMatches(target),
  });
  if (r.status === "stale") return;
  if (r.snapshot) applySnapshot(r.snapshot);
  else status(r.message || r.status, "warning");
}
async function configureBreakpoint(line) {
  if (!snapshot || dirty || busy) return;
  const r = await request({
    op: "breakpoint",
    line,
    enabled: !snapshot.breakpoints.includes(line),
  });
  if (r.status === "stale") return;
  if (r.snapshot) applySnapshot(r.snapshot);
  else status(r.message || r.status, "warning");
}
async function lastWrite(spec) {
  const [object, offset] = spec.split(":").map(Number);
  const revision = sourceRevision,
    position = snapshot?.revision;
  const r = await request({ op: "last_write", object, offset }, revision);
  if (
    r.status === "stale" ||
    sourceRevision !== revision ||
    snapshot?.revision !== position
  )
    return;
  const panel = $("write-query");
  panel.hidden = false;
  if (r.status === "found") {
    const e = r.event;
    panel.innerHTML = `<strong>Last retained write · @${e.object}[${e.offset}]</strong><br>${escape(displayValue(e.before))} → ${escape(displayValue(e.after))} at ${escape(e.step)}<br><button data-jump="${escape(e.step)}">Go to write</button> <button data-jump="${escape(e.origin.step)}" ${r.origin_accessible ? "" : "disabled"}>${r.origin_accessible ? "Index computation" : "Origin state unknown (evicted)"}</button>`;
  } else
    panel.textContent =
      r.status === "unknown"
        ? `Unknown outside retained history ${r.oldest}–${r.current}.`
        : `No write observed for @${object}[${offset}] in the retained range.`;
}
function showTab(name) {
  $("debug-panel").hidden = name !== "debug";
  $("comparison-panel").hidden = name !== "compare";
  $("debug-tab").classList.toggle("active", name === "debug");
  $("compare-tab").classList.toggle("active", name === "compare");
  $("debug-tab").setAttribute(
    "aria-current",
    name === "debug" ? "page" : "false",
  );
  $("compare-tab").setAttribute(
    "aria-current",
    name === "compare" ? "page" : "false",
  );
  if (name === "compare") loadComparison();
}
function displayArray(values) {
  return `[${(values ?? []).map(displayValue).join(", ")}]`;
}
function eventCard(label, e) {
  return e
    ? `<div class="event-card"><span class="muted">${escape(label)}</span><br><strong>@${e.object}[${e.offset}]</strong><p class="event-value">${escape(displayValue(e.before))} → ${escape(displayValue(e.after))}</p><p>Store at step ${escape(e.step)} · line ${e.line}<br>Index computation at step ${escape(e.origin.step)} · ${escape(e.origin.function)}</p></div>`
    : `<div class="event-card"><span class="muted">${escape(label)} · unmatched</span></div>`;
}
async function loadComparison() {
  if (busy || dirty || !snapshot || !hasPrevious) {
    $("comparison-content").innerHTML =
      '<div class="panel empty compare-empty">Run two variants to compare their observed heap writes.</div>';
    return;
  }
  const r = await request({ op: "compare", offset: compareOffset });
  if (r.status !== "ready") return;
  currentComparison = r;
  const card = (name, x) => `
    <div class="panel comparison-card">
      <h2>${name}</h2>
      <div class="comparison-line"><span>Transcript ${x.transcript_count > 64 ? "(first 64)" : ""}</span><code>${escape(displayArray(x.transcript))}</code></div>
      <div class="comparison-line"><span>Return value</span><code>${escape(displayValue(x.result))}</code></div>
      <div class="comparison-line"><span>Object @0 (first cells)</span><code>${escape(displayArray(x.heap_first))}</code></div>
      <div class="comparison-line"><span>Completed instructions</span><code>${escape(x.step)}</code></div>
    </div>`;
  const first = r.first_destination_difference;
  const callout = first
    ? `
    <section class="comparison-callout">
      <h2>First observed differing destination</h2>
      <p>${escape(first.key.function)} · store site ${first.key.site} · occurrence ${escape(first.key.occurrence)}. ${r.same_output ? "The observed transcripts and return values match." : "The observed output differs."}</p>
      <div class="event-grid">
        ${eventCard(first.previous_accessible ? "Previous" : "Previous · state unknown outside retained history", first.previous)}
        ${eventCard(first.current_accessible ? "Current" : "Current · state unknown outside retained history", first.current)}
      </div>
      <div class="event-actions">
        <button class="primary" data-compare-jump="current-write" ${first.current_accessible ? "" : "disabled"}>Jump to current write</button>
        <button data-compare-jump="current-origin" ${first.current_accessible && BigInt(first.current.origin.step) >= BigInt(r.current.oldest) ? "" : "disabled"}>Rewind index computation</button>
        <button data-compare-jump="previous-write" ${first.previous_accessible ? "" : "disabled"}>Inspect previous write</button>
      </div>
    </section>`
    : '<div class="panel comparison-card">No differing destination among observed comparable writes.</div>';
  const rows = r.rows
    .map((row) => {
      const unavailable =
        (!row.current_accessible && row.current) ||
        (!row.previous_accessible && row.previous);
      return `<tr>
      <td>${escape(row.key.function)}:${row.key.site} #${escape(row.key.occurrence)}</td>
      <td>${row.previous ? `@${row.previous.object}[${row.previous.offset}]` : "—"}</td>
      <td>${row.current ? `@${row.current.object}[${row.current.offset}]` : "—"}</td>
      <td class="${row.relation === "match" ? "match" : "difference"}">${escape(row.relation.replaceAll("_", " "))}${unavailable ? " · state unknown outside retained history" : ""}</td>
    </tr>`;
    })
    .join("");
  $("comparison-content").innerHTML = `
    <div class="comparison-overview">${card("Previous run", r.previous)}${card("Current run", r.current)}</div>
    ${callout}
    <section class="panel compare-table">
      <div class="panel-heading">
        <div><h2>Comparable updates</h2><span class="muted">Function + store ordinal + occurrence identity</span></div>
        <button id="swap-run" class="quiet">Swap active run</button>
      </div>
      <table><thead><tr><th>Occurrence</th><th>Previous destination</th><th>Current destination</th><th>Comparison</th></tr></thead><tbody>${rows}</tbody></table>
      <div id="compare-page" class="pager"></div>
    </section>
    <p class="comparison-note">Comparison uses the latest observed run endpoints, even while inspecting an earlier instruction. Matching occurrences alone cannot establish program equivalence. ${r.previous.truncated_through !== "0" || r.current.truncated_through !== "0" ? "Older events were truncated." : ""}</p>`;
  pager(
    "compare-page",
    { total: r.total, offset: r.offset, items: r.rows },
    (dir) => {
      compareOffset = Math.max(0, r.offset + dir * 128);
      loadComparison();
    },
  );
}
async function swapRun() {
  if (busy || !hasPrevious) return false;
  const rev = revise();
  const r = await request({ op: "swap" }, rev);
  if (rev !== sourceRevision || !r.snapshot) return false;
  dirty = false;
  hasPrevious = r.has_previous;
  resetInspection();
  useEditorReply(r.editor, "Comparison variant.spool");
  applySnapshot(r.snapshot);
  return true;
}
async function compareJump(which) {
  const diff = currentComparison?.first_destination_difference;
  if (!diff) return;
  const previous = which === "previous-write";
  const event = previous ? diff.previous : diff.current;
  if (previous && !(await swapRun())) return;
  showTab("debug");
  const target = which.endsWith("origin") ? event.origin.step : event.step;
  const ok = await runCommand("seek", target);
  if (ok && snapshot?.stop.kind === "completed") {
    if (which.endsWith("origin")) jumpLine(event.origin.line);
    else {
      selectView("heap", event.object);
      viewOffset = Math.floor(event.offset / 32) * 32;
      refreshInspector();
    }
  }
}
async function demo() {
  if (busy || demoRunning) return;
  demoRunning = true;
  renderControls();
  showTab("debug");
  $("budget").value = "100000";
  const left = examples.find((e) => e.id === "intervals"),
    right = examples.find((e) => e.id === "flipped");
  if (!left || !right) {
    demoRunning = false;
    return;
  }
  try {
    setEditor(left.source, left.tape, left.file, true);
    $("example").value = left.id;
    if (!(await compileProgram(false)) || !(await runCommand("continue")))
      return;
    setEditor(right.source, right.tape, right.file, true);
    $("example").value = right.id;
    if (!(await compileProgram(true)) || !(await runCommand("continue")))
      return;
    compareOffset = 0;
    showTab("compare");
  } finally {
    demoRunning = false;
    renderControls();
  }
}
function useEditorReply(editor, name) {
  $("example").value = "";
  $source.value = editor.source;
  $("tape").value = editor.tape.join(",");
  $("checkpoints").checked = editor.checkpoints;
  $("source-filename").textContent = name;
  selectedFilename = name;
  $source.scrollTop = 0;
  renderGutter();
}
async function openRecipe(recipeText, useEditor = false) {
  if (new TextEncoder().encode(recipeText).length > 1024 * 1024) {
    diagnostic("Recipe exceeds 1 MiB.", "error");
    return;
  }
  const wasDirty = dirty;
  let overrides = {};
  if (useEditor) {
    try {
      const info = JSON.parse(recipeText);
      if (info.source == null) overrides.source = $source.value;
      if (info.input == null) overrides.tape = tapeInput();
    } catch (e) {
      diagnostic(e.message, "error");
      return;
    }
  }
  showTab("debug");
  const rev = revise();
  busy = true;
  renderControls();
  status("Verifying recipe");
  diagnostic("");
  $("retry-import").hidden = true;
  const r = await request(
    { op: "open_recipe", recipe: recipeText, ...overrides },
    rev,
  );
  if (rev !== sourceRevision) return;
  busy = false;
  if (r.status === "verified_match") {
    dirty = false;
    hasPrevious = r.has_previous;
    resetInspection();
    recoveryRecipe = recipeText;
    $("recover").hidden = true;
    useEditorReply(r.editor, "Verified replay.spool");
    applySnapshot(r.snapshot);
    diagnostic(
      "Verified match · source, tape, stop and state fingerprints agree.",
    );
  } else {
    if (!wasDirty) {
      const old = await request({ op: "snapshot" }, rev);
      if (rev === sourceRevision && old.snapshot) {
        dirty = false;
        hasPrevious = old.has_previous;
        applySnapshot(old.snapshot);
      }
    }
    if (rev !== sourceRevision) return;
    if (["absent_source", "absent_input"].includes(r.status)) {
      pendingRecipe = recipeText;
      $("retry-import").hidden = false;
    }
    const labels = {
      view_only: "Redacted view-only recipe",
      absent_source: "Incomplete recipe · source absent",
      absent_input: "Incomplete recipe · input tape absent",
      incompatible_semantics: "Incompatible schema, compiler, or semantics",
      budget_exhausted: "Host budget exhausted",
      divergence: "Replay divergence",
      invalid_recipe: "Invalid recipe",
      cancelled: "Verification cancelled",
    };
    status(labels[r.status] || r.status, "warning");
    diagnostic(
      `${labels[r.status] || r.status}. ${r.detail || r.message || ""}`,
      r.status === "cancelled" ? "" : "error",
    );
    renderControls();
  }
}
async function loadFile(file) {
  if (!file) return;
  if (file.size > 1024 * 1024) {
    diagnostic("File exceeds 1 MiB.", "error");
    return;
  }
  const text = await file.text();
  if (file.name.toLowerCase().endsWith(".json")) {
    await openRecipe(text);
  } else {
    if (file.size > 65536) {
      diagnostic("Source exceeds 64 KiB.", "error");
      return;
    }
    setEditor(text, "", file.name);
    $("example").value = "";
    await compileProgram(true);
  }
}
async function previewExport() {
  if (!snapshot || dirty || busy) return;
  const r = await request({ op: "export", redact: $("redact").checked });
  if (r.status !== "preview") {
    $("export-preview").textContent = r.message || r.status;
    $("download").disabled = true;
    return;
  }
  currentExport = r;
  $("export-preview").textContent =
    `${r.view_only ? "View-only · " : "Portable replay · "}Step ${r.step} · ${r.bytes} bytes · Source ${r.source_included ? "included" : "omitted"} · Input ${r.input_included ? "included" : "omitted"}`;
  $("recipe-preview").textContent = r.recipe;
  $("download").disabled = false;
}
$("source").addEventListener("input", invalidate);
$("source").addEventListener("scroll", renderGutter);
$("tape").addEventListener("input", invalidate);
$("checkpoints").addEventListener("change", invalidate);
$("example").addEventListener("change", () => {
  const ex = examples.find((e) => e.id === $("example").value);
  if (ex) {
    setEditor(ex.source, ex.tape, ex.file || "untitled.spool");
    if (ex.id !== "empty") compileProgram(true);
  }
});
$("compile").onclick = () => compileProgram(true);
$("reset").onclick = () => compileProgram(false);
$("step").onclick = () => runCommand("step");
$("back").onclick = () => runCommand("back");
$("continue").onclick = () => runCommand("continue");
$("reverse").onclick = () => runCommand("reverse_continue");
$("cancel").onclick = () => {
  if (busy) request({ op: "cancel" });
};
$("hard-stop").onclick = () => hardTerminate();
$("seek-form").onsubmit = (e) => {
  e.preventDefault();
  runCommand("seek", $("seek").value.trim());
};
$("timeline").onchange = () => {
  if (!snapshot) return;
  const oldest = BigInt(snapshot.history.oldest),
    newest = BigInt(snapshot.history.newest);
  runCommand(
    "seek",
    (
      oldest +
      ((newest - oldest) * BigInt($("timeline").value)) / 1000n
    ).toString(),
  );
};
$("break-form").onsubmit = (e) => {
  e.preventDefault();
  const line = Number($("break-line").value);
  if (Number.isSafeInteger(line) && line > 0) configureBreakpoint(line);
};
$("gutter").onclick = (e) => {
  const line = e.target.closest("button")?.dataset.line;
  if (line) configureBreakpoint(Number(line));
};
$("bytecode").onclick = (e) => {
  const line = e.target.closest("button")?.dataset.sourceLine;
  if (line) jumpLine(Number(line));
};
$("function").onchange = () => {
  functionId = Number($("function").value);
  bytecodeOffset = 0;
  refreshBytecode();
};
$("frame").onchange = () => {
  frameDepth = Number($("frame").value);
  selectView("locals");
};
for (const tab of document.querySelectorAll("[data-view]")) {
  tab.onclick = () => selectView(tab.dataset.view);
  tab.addEventListener("keydown", (e) => {
    if (["ArrowLeft", "ArrowRight"].includes(e.key)) {
      e.preventDefault();
      let tabs = [...document.querySelectorAll("[data-view]")];
      let i =
        (tabs.indexOf(tab) + (e.key === "ArrowRight" ? 1 : -1) + tabs.length) %
        tabs.length;
      tabs[i].focus();
      tabs[i].click();
    }
  });
}
function inspectorClick(e) {
  const button = e.target.closest("button");
  if (!button) return;
  const d = button.dataset;
  if (d.storeLine != null) jumpLine(Number(d.storeLine));
  else if (d.ref != null) selectView("heap", Number(d.ref));
  else if (d.heapBack != null) selectView("heap_objects");
  else if (d.watch) configureWatch(d.watch);
  else if (d.write) lastWrite(d.write);
  else if (d.jump) runCommand("seek", d.jump);
}
for (const id of [
  "inspector",
  "inspector-context",
  "watch-summary",
  "write-query",
  "output-preview",
  "checkpoint-points",
])
  $(id).addEventListener("click", inspectorClick);
$("debug-tab").onclick = () => showTab("debug");
$("compare-tab").onclick = () => showTab("compare");
$("demo").onclick = demo;
$("compare-demo").onclick = demo;
$("comparison-content").onclick = async (e) => {
  const b = e.target.closest("button");
  if (b?.dataset.compareJump) await compareJump(b.dataset.compareJump);
  else if (b?.id === "swap-run") {
    await swapRun();
    loadComparison();
  }
};
$("file-button").onclick = () => $("local-file").click();
$("local-file").onchange = (e) => {
  loadFile(e.target.files[0]);
  e.target.value = "";
};
$("drop-zone").onclick = () => $("local-file").click();
$("drop-zone").onkeydown = (e) => {
  if (e.key === "Enter" || e.key === " ") {
    e.preventDefault();
    $("local-file").click();
  }
};
for (const type of ["dragenter", "dragover"])
  $("drop-zone").addEventListener(type, (e) => {
    e.preventDefault();
    $("drop-zone").classList.add("dragover");
  });
for (const type of ["dragleave", "drop"])
  $("drop-zone").addEventListener(type, (e) => {
    e.preventDefault();
    $("drop-zone").classList.remove("dragover");
    if (type === "drop") loadFile(e.dataTransfer.files[0]);
  });
$("sample-recipe").onclick = async () => {
  try {
    const response = await fetch(
      new URL("./fixtures/replay-v1.json", import.meta.url),
    );
    await openRecipe(await response.text());
  } catch (e) {
    diagnostic(e.message, "error");
  }
};
$("recover").onclick = () => {
  if (recoveryRecipe) openRecipe(recoveryRecipe);
};
$("retry-import").onclick = () => {
  if (pendingRecipe) openRecipe(pendingRecipe, true);
};
$("export").onclick = () => {
  $("export-dialog").showModal();
  $("redact").checked = false;
  previewExport();
};
$("redact").onchange = previewExport;
$("close-export").onclick = () => $("export-dialog").close();
$("download").onclick = () => {
  if (!currentExport) return;
  const url = URL.createObjectURL(
    new Blob([currentExport.recipe], { type: "application/json" }),
  );
  const a = document.createElement("a");
  a.href = url;
  a.download = currentExport.view_only
    ? "spoolstep-view.json"
    : "spoolstep-replay.json";
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
  if (!currentExport.view_only) recoveryRecipe = currentExport.recipe;
};
$("theme").onclick = () => {
  const next =
    document.documentElement.dataset.theme === "dark" ? "light" : "dark";
  document.documentElement.dataset.theme = next;
  $("theme").textContent = next === "dark" ? "Light" : "Dark";
};
$("offline").onclick = () => $("offline-dialog").showModal();
$("close-offline").onclick = () => $("offline-dialog").close();
$("enable-offline").onclick = async () => {
  try {
    if (!("serviceWorker" in navigator))
      throw new Error("Offline installation requires localhost or HTTPS.");
    await navigator.serviceWorker.register(new URL("./sw.js", import.meta.url));
    await navigator.serviceWorker.ready;
    $("offline-result").textContent =
      "Application shell is available offline. Add this page to your browser apps or bookmarks.";
  } catch (e) {
    $("offline-result").textContent = e.message;
  }
};
document.addEventListener("keydown", (e) => {
  if (document.querySelector("dialog[open]") && e.key !== "Escape") return;
  if (e.key === "F10") {
    e.preventDefault();
    runCommand(e.shiftKey ? "back" : "step");
  } else if (e.key === "F5") {
    e.preventDefault();
    runCommand(e.shiftKey ? "reverse_continue" : "continue");
  } else if (e.key === "Escape" && busy) {
    e.preventDefault();
    request({ op: "cancel" });
  }
});
startWorker();
renderControls();
try {
  examples = await (
    await fetch(new URL("./examples.json", import.meta.url))
  ).json();
  $("example").innerHTML =
    examples
      .map((e) => `<option value="${escape(e.id)}">${escape(e.title)}</option>`)
      .join("") + '<option value="">Custom source</option>';
  const first = examples[0];
  setEditor(first.source, first.tape, first.file);
  if (location.hash === "#shipping-failure") {
    const response = await fetch(
      new URL("./fixtures/shipping-failure-v1.json", import.meta.url),
    );
    await openRecipe(await response.text());
  } else if (location.hash === "#compare-demo") {
    await demo();
  } else {
    await compileProgram(false);
  }
} catch (e) {
  diagnostic(`Unable to initialize: ${e.message}`, "error");
}
