import { spawnSync } from "node:child_process";
import {
  mkdirSync,
  copyFileSync,
  readFileSync,
  writeFileSync,
  readdirSync,
} from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";
import { createHash } from "node:crypto";
const root = fileURLToPath(new URL(".", import.meta.url));
const repo = join(root, "..");
const result = spawnSync(
  "cargo",
  [
    "build",
    "--manifest-path",
    join(root, "engine/Cargo.toml"),
    "--target",
    "wasm32-unknown-unknown",
    "--release",
    "--locked",
  ],
  { stdio: "inherit", cwd: root },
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
    root,
    "engine/target/wasm32-unknown-unknown/release/spoolstep_web_engine.wasm",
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
