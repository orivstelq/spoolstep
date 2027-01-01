const $ = (id) => document.getElementById(id);
const audiences = {
  consumer: {
    title: "Run the independent Rust sample",
    text: "Package the candidate, stage the sample outside the checkout, and run its independent host oracle. Export the observed decision when you want to investigate it.",
    code: 'cargo package --locked --offline --allow-dirty --no-verify\nwork=$(bash consumer/stage.sh target/package/spoolstep-0.3.0.crate)\ncargo run --locked --manifest-path "$work/Cargo.toml"',
    note: "The sample declares the packaged candidate as a local dependency.",
  },
  ci: {
    title: "Run the synthetic CI suite",
    text: "The machine-readable runner reports the expected and actual result and preserves failure status. Source and tape inclusion require an explicit export choice.",
    code: 'cargo build --locked --release --manifest-path adapters/native/Cargo.toml\nSPOOLSTEP_SUITE="$PWD/adapters/native/target/release/spoolstep-suite" \\\n  bash ci/run-suite.sh consumer/ci-fail.json /tmp/spoolstep-ci-demo full',
    note: "This deliberate threshold failure exits with status 1 and generates a local recipe.",
  },
  editor: {
    title: "Open the same recipe in VS Code",
    text: "Build and install the local platform-specific VSIX, then run Spoolstep: Open Verified Replay from the command palette. Inspect the qualifies slot and step backwards or forwards.",
    code: "node editor/package.mjs\ncode --install-extension editor/dist/spoolstep-debugger-0.3.0-darwin-arm64.vsix",
    note: "Native macOS arm64 package. Linux builds require their own native artifact.",
  },
};
function showAudience(key) {
  const item = audiences[key];
  for (const button of document.querySelectorAll("[data-audience]"))
    button.setAttribute(
      "aria-selected",
      String(button.dataset.audience === key),
    );
  const panel = $("audience-content");
  panel.setAttribute("aria-labelledby", `tab-${key}`);
  panel.replaceChildren();
  const title = document.createElement("h2");
  title.textContent = item.title;
  const desc = document.createElement("p");
  desc.textContent = item.text;
  const pre = document.createElement("pre");
  pre.className = "landing-code";
  pre.textContent = item.code;
  const note = document.createElement("p");
  note.className = "muted";
  note.textContent = item.note;
  const copy = document.createElement("button");
  copy.className = "quiet";
  copy.textContent = "Copy commands";
  copy.onclick = async () => {
    try {
      await navigator.clipboard.writeText(item.code);
      copy.textContent = "Copied";
    } catch {
      pre.tabIndex = 0;
      pre.focus();
      copy.textContent = "Select commands to copy";
    }
  };
  panel.append(title, desc, pre, copy, note);
}
for (const tab of document.querySelectorAll("[data-audience]")) {
  tab.onclick = () => showAudience(tab.dataset.audience);
  tab.addEventListener("keydown", (event) => {
    if (!["ArrowLeft", "ArrowRight"].includes(event.key)) return;
    event.preventDefault();
    const tabs = [...document.querySelectorAll("[data-audience]")];
    const next =
      tabs[
        (tabs.indexOf(tab) +
          (event.key === "ArrowRight" ? 1 : -1) +
          tabs.length) %
          tabs.length
      ];
    next.focus();
    next.click();
  });
}
showAudience("consumer");
$("landing-theme").onclick = () => {
  const next =
    document.documentElement.dataset.theme === "dark" ? "light" : "dark";
  document.documentElement.dataset.theme = next;
  $("landing-theme").textContent = next === "dark" ? "Light" : "Dark";
};
$("verify-recipe").onclick = async () => {
  const button = $("verify-recipe");
  button.disabled = true;
  $("verify-state").textContent = "Verifying";
  $("verified-observation").textContent = "";
  let worker;
  try {
    const response = await fetch(
      new URL("fixtures/shipping-failure-v1.json", import.meta.url),
    );
    if (!response.ok) throw new Error("Example recipe unavailable");
    const recipe = await response.text();
    worker = new Worker(new URL("worker.js", import.meta.url), {
      type: "module",
    });
    const verified = await new Promise((resolve, reject) => {
      let verifiedSnapshot;
      const timeout = setTimeout(
        () => reject(new Error("Verification timed out")),
        10000,
      );
      worker.onerror = (event) => {
        clearTimeout(timeout);
        reject(new Error(event.message));
      };
      worker.onmessage = ({ data }) => {
        if (data.type === "ready") {
          worker.postMessage({
            revision: 1,
            requestId: "verify",
            session: null,
            request: { op: "open_recipe", recipe },
          });
          return;
        }
        if (data.progress) return;
        if (data.requestId === "verify") {
          if (data.result.status !== "verified_match") {
            clearTimeout(timeout);
            reject(new Error(data.result.detail || data.result.status));
            return;
          }
          worker.postMessage({
            revision: 1,
            requestId: "locals",
            session: data.result.snapshot.session,
            request: {
              op: "inspect",
              kind: "locals",
              index: data.result.snapshot.frames.length - 1,
              limit: 64,
            },
          });
          verifiedSnapshot = data.result.snapshot;
        } else if (data.requestId === "locals") {
          clearTimeout(timeout);
          resolve({ snapshot: verifiedSnapshot, page: data.result.page });
        }
      };
    });
    const slot = verified.page.items.find((item) => item.name === "qualifies");
    $("verify-state").textContent = "Verified match";
    $("verified-observation").textContent =
      `Step ${verified.snapshot.step}, store line ${verified.snapshot.last_store.line}, bytecode ${verified.snapshot.last_store.pc}. qualifies = ${slot.value.value} (expected 1).`;
  } catch (error) {
    $("verify-state").textContent = "Verification unavailable";
    $("verified-observation").textContent = error.message;
  } finally {
    worker?.terminate();
    button.disabled = false;
  }
};
