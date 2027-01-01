const vscode = require("vscode");
const fs = require("node:fs");
const path = require("node:path");

function activate(context) {
  const factory = {
    createDebugAdapterDescriptor() {
      if (!(
        (process.platform === "darwin" && process.arch === "arm64") ||
        (process.platform === "linux" && process.arch === "x64")
      )) {
        throw new Error(
          "This local Spoolstep adapter supports native macOS arm64 and Linux x64 builds.",
        );
      }
      const executable = context.asAbsolutePath(
        path.join("bin", "spoolstep-dap"),
      );
      if (!fs.existsSync(executable))
        throw new Error(
          "The packaged Spoolstep adapter is missing. Rebuild or reinstall the matching VSIX.",
        );
      return new vscode.DebugAdapterExecutable(executable, []);
    },
  };
  context.subscriptions.push(
    vscode.debug.registerDebugAdapterDescriptorFactory("spoolstep", factory),
  );
  context.subscriptions.push(
    vscode.commands.registerCommand("spoolstep.openReplay", async () => {
      const chosen = await vscode.window.showOpenDialog({
        canSelectMany: false,
        filters: { "Replay recipe": ["json"] },
        openLabel: "Verify and reopen",
      });
      if (!chosen?.length || chosen[0].scheme !== "file") return;
      await vscode.debug.startDebugging(undefined, {
        type: "spoolstep",
        request: "launch",
        name: "Spoolstep replay",
        recipe: chosen[0].fsPath,
      });
    }),
  );
  context.subscriptions.push(
    vscode.commands.registerCommand("spoolstep.inspectPosition", async () => {
      const session = vscode.debug.activeDebugSession;
      if (session?.type !== "spoolstep") {
        vscode.window.showInformationMessage(
          "Start or pause a Spoolstep debug session first.",
        );
        return;
      }
      try {
        const state = await session.customRequest("spoolstep/state");
        const document = await vscode.workspace.openTextDocument({
          language: "json",
          content: JSON.stringify(state, null, 2),
        });
        await vscode.window.showTextDocument(document, { preview: true });
      } catch (error) {
        vscode.window.showErrorMessage(`Spoolstep: ${error.message || error}`);
      }
    }),
  );
}
module.exports = { activate };
