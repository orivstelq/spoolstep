import { spawnSync } from "node:child_process";
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  statSync,
  chmodSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
const root = fileURLToPath(new URL("../", import.meta.url));
const editor = join(root, "editor");
const output = resolve(process.argv[2] ?? join(editor, "dist"));
const adapter = resolve(
  process.argv[3] ?? join(root, "adapters/native/target/release/spoolstep-dap"),
);
const platform =
  process.platform === "darwin" && process.arch === "arm64"
    ? "darwin-arm64"
    : process.platform === "linux" && process.arch === "x64"
      ? "linux-x64"
      : null;
if (!platform)
  throw new Error("Build a native adapter on macOS arm64 or Linux x64.");
const metadata = JSON.parse(readFileSync(join(editor, "package.json"), "utf8"));
mkdirSync(output, { recursive: true });
const staging = mkdtempSync(join(output, "vsix-stage-"));
const ext = join(staging, "extension");
mkdirSync(join(ext, "bin"), { recursive: true });
mkdirSync(join(ext, "src"));
for (const name of ["package.json", "README.md"])
  copyFileSync(join(editor, name), join(ext, name));
for (const name of readdirSync(join(editor, "src")))
  copyFileSync(join(editor, "src", name), join(ext, "src", name));
copyFileSync(join(root, "LICENSE"), join(ext, "LICENSE.txt"));
copyFileSync(
  join(root, "docs/third-party-licenses.txt"),
  join(ext, "THIRD-PARTY.txt"),
);
copyFileSync(
  join(root, "web/THIRD-PARTY.txt"),
  join(ext, "SELF-CELL-LICENSE.txt"),
);
copyFileSync(adapter, join(ext, "bin", "spoolstep-dap"));
chmodSync(join(ext, "bin", "spoolstep-dap"), 0o755);
const xml = `<?xml version="1.0" encoding="utf-8"?>
<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011" xmlns:d="http://schemas.microsoft.com/developer/vsx-schema-design/2011">
<Metadata><Identity Id="${metadata.name}" Version="${metadata.version}" Language="en-US" Publisher="${metadata.publisher}" TargetPlatform="${platform}"/>
<DisplayName>${metadata.displayName}</DisplayName><Description xml:space="preserve">${metadata.description}</Description><Categories>Debuggers</Categories>
<Properties><Property Id="Microsoft.VisualStudio.Code.Engine" Value="${metadata.engines.vscode}"/><Property Id="Microsoft.VisualStudio.Code.ExtensionKind" Value="workspace"/><Property Id="Microsoft.VisualStudio.Code.TargetPlatform" Value="${platform}"/></Properties>
<License>extension/LICENSE.txt</License></Metadata><Installation><InstallationTarget Id="Microsoft.VisualStudio.Code"/></Installation><Dependencies/>
<Assets><Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true"/><Asset Type="Microsoft.VisualStudio.Services.Content.Details" Path="extension/README.md" Addressable="true"/><Asset Type="Microsoft.VisualStudio.Services.Content.License" Path="extension/LICENSE.txt" Addressable="true"/></Assets></PackageManifest>\n`;
writeFileSync(join(staging, "extension.vsixmanifest"), xml);
writeFileSync(
  join(staging, "[Content_Types].xml"),
  `<?xml version="1.0" encoding="utf-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="json" ContentType="application/json"/><Default Extension="cjs" ContentType="application/javascript"/><Default Extension="md" ContentType="text/markdown"/><Default Extension="txt" ContentType="text/plain"/><Default Extension="vsixmanifest" ContentType="text/xml"/><Override PartName="/extension/bin/spoolstep-dap" ContentType="application/octet-stream"/></Types>\n`,
);
function list(dir, prefix = "") {
  return readdirSync(dir)
    .sort()
    .flatMap((name) => {
      const rel = join(prefix, name),
        abs = join(dir, name);
      return statSync(abs).isDirectory() ? list(abs, rel) : [rel];
    });
}
const files = list(staging).sort();
const time = new Date("2000-01-01T00:00:00Z");
for (const file of files) utimesSync(join(staging, file), time, time);
const archive = join(
  output,
  `${metadata.name}-${metadata.version}-${platform}.vsix`,
);
const zip = spawnSync("zip", ["-X", "-q", "-9", archive, "-@"], {
  cwd: staging,
  env: { ...process.env, TZ: "UTC" },
  input: files.join("\n") + "\n",
  stdio: ["pipe", "inherit", "inherit"],
});
if (zip.status !== 0) throw new Error("VSIX zip failed");
console.log(archive);
