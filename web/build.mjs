import { spawnSync } from "node:child_process";
import {
  mkdirSync,
  copyFileSync,
  readFileSync,
  writeFileSync,
  readdirSync,
  cpSync,
  existsSync,
  statSync,
} from "node:fs";
import { fileURLToPath } from "node:url";
import { join, resolve } from "node:path";
import { homedir } from "node:os";
import { createHash } from "node:crypto";
const root = fileURLToPath(new URL(".", import.meta.url));
const repo = join(root, "..");
// Cargo path identity outside a workspace is absolute. Stage the unchanged
// core and Wasm package in a common content-addressed workspace for distribution.
const engine = join(root, "engine");
const engineManifest = readFileSync(join(engine, "Cargo.toml"), "utf8");
const profileStart = engineManifest.indexOf("\n[profile.release]");
if (profileStart < 0) throw new Error("Missing Wasm release profile");
const coreManifest = readFileSync(join(repo, "Cargo.toml"), "utf8");
const lock = readFileSync(join(engine, "Cargo.lock"));
const sourceIdentity = createHash("sha256");
sourceIdentity.update(coreManifest).update(engineManifest).update(lock);
function hashSources(directory, prefix) {
  for (const name of readdirSync(directory).sort()) {
    const path = join(directory, name);
    const relative = prefix + "/" + name;
    if (statSync(path).isDirectory()) hashSources(path, relative);
    else sourceIdentity.update(relative + "\0").update(readFileSync(path));
  }
}
hashSources(join(repo, "src"), "src");
hashSources(join(engine, "src"), "web/engine/src");
const workspace = join(engine, "target", "release-workspace", sourceIdentity.digest("hex"));
const stagedEngine = join(workspace, "web/engine");
if (!existsSync(join(workspace, "Cargo.lock")) || !readFileSync(join(workspace, "Cargo.lock")).equals(lock)) {
  mkdirSync(stagedEngine, { recursive: true });
  cpSync(join(repo, "src"), join(workspace, "src"), { recursive: true });
  cpSync(join(engine, "src"), join(stagedEngine, "src"), { recursive: true });
  writeFileSync(join(stagedEngine, "Cargo.toml"), engineManifest.slice(0, profileStart));
  writeFileSync(
    join(workspace, "Cargo.toml"),
    coreManifest + '\n[workspace]\nmembers = ["web/engine"]\nresolver = "3"\n' +
      engineManifest.slice(profileStart) + "\n",
  );
  writeFileSync(join(workspace, "Cargo.lock"), lock);
}
const target = join(engine, "target", "reproducible-wasm");
const cargoHome = resolve(process.env.CARGO_HOME ?? join(homedir(), ".cargo"));
const flags = process.env.CARGO_ENCODED_RUSTFLAGS
  ? process.env.CARGO_ENCODED_RUSTFLAGS.split("\x1f")
  : (process.env.RUSTFLAGS ?? "").split(/\s+/).filter(Boolean);
flags.push(
  `--remap-path-prefix=${workspace}=/spoolstep-web`,
  `--remap-path-prefix=${target}=/spoolstep-web-target`,
  `--remap-path-prefix=${cargoHome}=/cargo`,
);
const env = { ...process.env, CARGO_ENCODED_RUSTFLAGS: flags.join("\x1f") };
delete env.RUSTFLAGS;
const result = spawnSync(
  "cargo",
  [
    "build",
    "--manifest-path",
    join(workspace, "Cargo.toml"),
    "-p",
    "spoolstep-web-engine",
    "--target",
    "wasm32-unknown-unknown",
    "--target-dir",
    target,
    "--release",
    "--locked",
  ],
  { stdio: "inherit", cwd: workspace, env },
);
if (result.status !== 0) process.exit(result.status ?? 1);
const dist = join(root, "dist");
mkdirSync(dist, { recursive: true });
for (const name of [
  "index.html",
  "landing.html",
  "documentation.html",
  "landing.js",
  "styles.css",
  "app.js",
  "bridge.js",
  "worker.js",
  "manifest.webmanifest",
  "icon.svg",
  "sw.js",
])
  copyFileSync(join(root, "src", name), join(dist, name));
copyFileSync(
  join(
    target,
    "wasm32-unknown-unknown/release/spoolstep_web_engine.wasm",
  ),
  join(dist, "engine.wasm"),
);
const examples = [
  {
    id: "intervals",
    title: "Intervals · original",
    file: "intervals.spool",
    tape: "3,0,5,1,7,0,4",
  },
  {
    id: "flipped",
    title: "Intervals · reversed index",
    file: "intervals-flipped.spool",
    tape: "3,0,5,1,7,0,4",
  },
  {
    id: "triangular",
    title: "Triangular numbers",
    file: "triangular.spool",
    tape: "6",
  },
  {
    id: "replay",
    title: "Checkpoint replay",
    file: "replay.spool",
    tape: "500",
  },
  { id: "empty", title: "Empty program", source: "", tape: "" },
];
for (const example of examples)
  if (example.file)
    example.source = readFileSync(join(repo, "examples", example.file), "utf8");
writeFileSync(join(dist, "examples.json"), JSON.stringify(examples));
mkdirSync(join(dist, "fixtures"), { recursive: true });
for (const filename of readdirSync(join(repo, "tests/fixtures/recipes")))
  copyFileSync(
    join(repo, "tests/fixtures/recipes", filename),
    join(dist, "fixtures", filename),
  );
mkdirSync(join(dist, "docs"), { recursive: true });
for (const name of [
  "editor.md",
  "replay-recipe.md",
  "design.md",
  "benchmark-method.md",
  "release-0.3.0.md",
]) copyFileSync(join(repo, "docs", name), join(dist, "docs", name));
copyFileSync(join(repo, "README.md"), join(dist, "docs", "README.md"));
copyFileSync(join(repo, "consumer/README.md"), join(dist, "docs", "consumer.md"));
copyFileSync(join(repo, "LICENSE"), join(dist, "LICENSE.txt"));
copyFileSync(
  join(repo, "docs/third-party-licenses.txt"),
  join(dist, "THIRD-PARTY.txt"),
);
copyFileSync(join(root, "THIRD-PARTY.txt"), join(dist, "WEB-LICENSES.txt"));
const hash = createHash("sha256");
for (const filename of [
  "index.html",
  "landing.html",
  "documentation.html",
  "landing.js",
  "styles.css",
  "app.js",
  "bridge.js",
  "worker.js",
  "engine.wasm",
  "examples.json",
  ...readdirSync(join(dist, "fixtures"))
    .sort()
    .map((name) => `fixtures/${name}`),
])
  hash.update(readFileSync(join(dist, filename)));
const sw = readFileSync(join(dist, "sw.js"), "utf8").replace(
  "BUILD_ID",
  hash.digest("hex").slice(0, 16),
);
writeFileSync(join(dist, "sw.js"), sw);
console.log(`Static browser build: ${dist}`);
