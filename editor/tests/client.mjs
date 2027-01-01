import { spawn } from "node:child_process";
import assert from "node:assert/strict";

export class DapClient {
  constructor(executable) {
    this.child = spawn(executable, [], { stdio: ["pipe", "pipe", "pipe"] });
    this.buffer = Buffer.alloc(0);
    this.id = 0;
    this.pending = new Map();
    this.events = [];
    this.waiting = [];
    this.stderr = "";
    this.child.stdout.on("data", (chunk) => this.receive(chunk));
    this.child.stderr.on("data", (chunk) => (this.stderr += chunk.toString()));
    this.exited = new Promise((resolve) =>
      this.child.once("exit", (code, signal) => {
        resolve({ code, signal });
        for (const p of this.pending.values())
          p.reject(new Error(`adapter exited ${code}: ${this.stderr}`));
        this.pending.clear();
        for (const p of this.waiting)
          p.reject(new Error(`adapter exited ${code}`));
        this.waiting = [];
      }),
    );
  }
  receive(chunk) {
    this.buffer = Buffer.concat([this.buffer, chunk]);
    while (true) {
      const at = this.buffer.indexOf("\r\n\r\n");
      if (at < 0) return;
      const header = this.buffer.subarray(0, at).toString();
      const length = Number(header.match(/Content-Length:\s*(\d+)/i)?.[1]);
      assert.ok(
        Number.isSafeInteger(length) && length > 0 && length <= 1024 * 1024,
      );
      if (this.buffer.length < at + 4 + length) return;
      const message = JSON.parse(this.buffer.subarray(at + 4, at + 4 + length));
      this.buffer = this.buffer.subarray(at + 4 + length);
      if (message.type === "response") {
        const pending = this.pending.get(message.request_seq);
        assert.ok(pending, "unknown response sequence");
        this.pending.delete(message.request_seq);
        pending.resolve(message);
      } else if (message.type === "event") {
        const next = this.waiting.findIndex(
          (item) => item.name === message.event,
        );
        if (next >= 0)
          this.waiting.splice(next, 1)[0].resolve(message.body ?? {});
        else this.events.push(message);
      }
    }
  }
  ask(command, args = {}) {
    const seq = ++this.id;
    const body = Buffer.from(
      JSON.stringify({ seq, type: "request", command, arguments: args }),
    );
    const promise = new Promise((resolve, reject) =>
      this.pending.set(seq, { resolve, reject }),
    );
    this.child.stdin.write(
      Buffer.concat([
        Buffer.from(`Content-Length: ${body.length}\r\n\r\n`),
        body,
      ]),
    );
    return promise;
  }
  async request(command, args = {}) {
    const message = await this.ask(command, args);
    assert.equal(message.success, true, `${command}: ${message.message}`);
    return message.body ?? {};
  }
  event(name) {
    const i = this.events.findIndex((message) => message.event === name);
    if (i >= 0) return Promise.resolve(this.events.splice(i, 1)[0].body ?? {});
    return new Promise((resolve, reject) =>
      this.waiting.push({ name, resolve, reject }),
    );
  }
  async open(args, configure = async () => {}) {
    const capabilities = await this.request("initialize", {
      adapterID: "spoolstep",
      linesStartAt1: true,
      columnsStartAt1: true,
      pathFormat: "path",
      supportsVariablePaging: true,
    });
    assert.equal(capabilities.supportsStepBack, true);
    assert.equal(capabilities.supportsDataBreakpoints, true);
    assert.equal(capabilities.supportsSetVariable, false);
    await this.request("launch", args);
    await this.event("initialized");
    await configure(this);
    await this.request("configurationDone");
    return this.event("stopped");
  }
  async move(command, args = {}) {
    const event = this.event("stopped");
    await this.request(command, { threadId: 1, ...args });
    return event;
  }
  async state() {
    return this.request("spoolstep/state");
  }
  async stack() {
    return (await this.request("stackTrace", { threadId: 1 })).stackFrames;
  }
  async locals(frameId) {
    const scope = (await this.request("scopes", { frameId })).scopes.find(
      (s) => s.name === "Locals",
    );
    return {
      ref: scope.variablesReference,
      values: (
        await this.request("variables", {
          variablesReference: scope.variablesReference,
        })
      ).variables,
    };
  }
  async close() {
    if (this.child.exitCode == null) {
      await this.request("disconnect", { terminateDebuggee: true });
      this.child.stdin.end();
    }
    const result = await this.exited;
    assert.equal(result.code, 0, `${this.stderr}`);
  }
  abort() {
    if (this.child.exitCode == null) this.child.kill();
  }
}
