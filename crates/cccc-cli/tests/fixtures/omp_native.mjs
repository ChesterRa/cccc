import assert from "node:assert/strict";
import { EventEmitter } from "node:events";
import { readFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { PassThrough } from "node:stream";
import { runInNewContext } from "node:vm";

const children = [], calls = [], log = [];
let receives = true, answers = true, tick;
// Values made inside the VM context have its own Array and Object.
const plain = value => JSON.parse(JSON.stringify(value));
const spawn = (program, args) => {
  const child = new EventEmitter(), works = answers;
  Object.assign(child, { program, args, stdin: new PassThrough(), stdout: new PassThrough(), exitCode: null, seen: [] });
  const end = () => { if (child.exitCode === null) { child.exitCode = 0; child.stdout.end(); child.emit("close", 0); } };
  child.stdin.on("finish", end);
  child.kill = end;
  createInterface({ input: child.stdin }).on("line", line => {
    const message = JSON.parse(line);
    child.seen.push(message);
    const reply = result => child.stdout.write(JSON.stringify({ jsonrpc: "2.0", id: message.id, result }) + "\n");
    if (!works) return end();
    if (message.method === "initialize") reply({});
    if (message.method === "tools/list") reply({ tools: [{ name: "cccc_help", description: "Help", inputSchema: { type: "object" } }, { name: "cccc_wait", description: "Wait", inputSchema: { type: "object" } }] });
    if (message.method === "tools/call" && message.params.name === "cccc_help") reply({ content: [{ type: "text", text: `from ${children.indexOf(child)}` }], isError: message.params.arguments.bad === true });
  });
  children.push(child);
  return child;
};
let deliver;
const receive = pi => {
  deliver = pi.sendUserMessage;
  pi.on("message_start", event => log.push(`message ${event}`));
  pi.on("session_start", async (_event, ctx) => { log.push(`receive ${ctx.sessionManager.getSessionId()}`); return receives || undefined; });
  pi.on("session_shutdown", async () => { log.push("receive stopped"); });
};
const source = readFileSync(process.argv[2], "utf8").replace(/^import .*;\n/gm, "")
  .replaceAll("new Promise<void>", "new Promise").replaceAll("new Promise<any>", "new Promise").replace("signal?) =>", "signal) =>").replace("conversation: any =", "conversation =")
  .replace("export default", "globalThis.plugin =");
const load = env => {
  const handlers = new Map(), tools = new Map(), notices = [], others = [];
  const sandbox = { spawn, createInterface, receive, process: { pid: 123, env }, setTimeout, clearTimeout, setInterval: work => { tick = work; return { unref() {} }; }, clearInterval: () => { tick = undefined; }, __CCCC_EXECUTABLE__: "/fixture/cccc", __CCCC_HOME__: "/fixture/home" };
  runInNewContext(source, sandbox);
  sandbox.plugin({ on: (event, handler) => handlers.set(event, handler), registerTool: tool => tools.set(tool.name, tool), getAllTools: () => [...tools.values(), ...others], sendUserMessage: (...input) => calls.push(input) });
  const ctx = (session, kind = "main") => ({ agent: { kind }, sessionManager: { getSessionId: () => session }, ui: { notify: text => notices.push(text) } });
  return { tools, notices, others, ctx, emit: (event, context) => handlers.get(event)?.(event, context) };
};

for (const env of [{ CCCC_ACTOR_ID: "member" }, { CCCC_GROUP_TERMINAL_CHET_INSTANCE: "chet" }, { CCCC_SECRETARY_TASK_TOKEN: "x" }, { CCCC_MCP_TOOL_PROFILE: "secretary-task" }]) {
  const managed = load(env);
  await managed.emit("session_start", managed.ctx("managed"));
  assert.equal(children.length + managed.tools.size + log.length, 0, "CCCC's own sessions keep their integration");
}

const omp = load({});
await omp.emit("session_start", omp.ctx("helper", "sub"));
assert.equal(children.length + omp.tools.size + log.length, 0, "a subagent is not a conversation");

const first = omp.ctx("first");
await omp.emit("session_start", first);
assert.deepEqual(plain(children[0].args), ["mcp", "--local-session-runtime", "omp"]);
assert.deepEqual(log, ["receive stopped", "receive first"]);
const help = omp.tools.get("mcp__cccc_help"), wait = omp.tools.get("mcp__cccc_wait");
assert.deepEqual([help.loadMode, help.approval], ["essential", "write"]);
assert.deepEqual(plain(await help.execute("1", {}, undefined, undefined, first)), { content: [{ type: "text", text: "from 0" }], isError: false });
assert.equal((await help.execute("1", { bad: true }, undefined, undefined, first)).isError, true);
await assert.rejects(help.execute("1", {}, undefined, undefined, omp.ctx("first", "sub")), /main conversation/);
await omp.emit("session_start", first);
assert.equal(children.length, 1, "the same conversation keeps its server");

const stop = new AbortController();
const cancelled = wait.execute("2", {}, stop.signal, undefined, first);
stop.abort();
await assert.rejects(cancelled, /Cancelled/);
const sent = children[0].seen.length;
await assert.rejects(help.execute("2", {}, stop.signal, undefined, first), /Cancelled/);
await new Promise(setImmediate);
assert.equal(children[0].seen.length, sent, "a call cancelled in advance never reaches CCCC");
await new Promise(setImmediate);
const asked = children[0].seen.find(message => message.params?.name === "cccc_wait");
assert.deepEqual(children[0].seen.at(-1), { jsonrpc: "2.0", method: "notifications/cancelled", params: { requestId: asked.id } });

const left = wait.execute("3", {}, undefined, undefined, first);
const lost = assert.rejects(left, /tools process stopped/);
const second = omp.ctx("second");
await omp.emit("session_switch", second);
await lost;
assert.equal(children[0].exitCode, 0, "the previous conversation's server is closed");
assert.deepEqual(log.slice(2), ["receive stopped", "receive second"]);
await assert.rejects(help.execute("4", {}, undefined, undefined, second), /main conversation/, "a tool of the previous conversation cannot act for the next one");
assert.equal((await omp.tools.get("mcp__cccc_help").execute("4", {}, undefined, undefined, second)).content[0].text, "from 1");

// Two switches in a row: only the last conversation stays connected.
await Promise.all([omp.emit("session_switch", omp.ctx("third")), omp.emit("session_branch", omp.ctx("fourth"))]);
assert.deepEqual(children.map(child => child.exitCode), [0, 0, 0, null]);
await omp.emit("message_start", omp.ctx("fourth", "sub"));
await omp.emit("message_start", omp.ctx("fourth"));
assert.equal(log.filter(entry => entry.startsWith("message")).length, 1, "a subagent's messages are no receipt");
await omp.emit("session_shutdown", omp.ctx("helper", "sub"));
assert.equal(children[3].exitCode, null, "a subagent's end closes nothing");
await omp.emit("session_shutdown", omp.ctx("fourth"));
assert.equal(children[3].exitCode, 0);
assert.deepEqual(omp.notices, []);

// Half a connection is none: no tools without receiving, no receiving without tools.
receives = false;
await omp.emit("session_start", omp.ctx("deaf"));
assert.equal(children.at(-1).exitCode, 0, "the server ends when receiving failed");
receives = true;
answers = false;
log.length = 0;
await omp.emit("session_start", omp.ctx("mute"));
await new Promise(setImmediate);
assert.ok(!log.includes("receive mute"), "nothing is received without tools");
assert.equal(omp.notices.length, 1);
answers = true;
await omp.emit("session_start", omp.ctx("lost"));
const old = children.at(-1);
log.length = 0;
old.kill();
await new Promise(setImmediate);
assert.deepEqual(log, ["receive stopped"], "receiving ends with the server");
assert.equal(omp.notices.length, 2);

// A conversation that fails late must not end the one opened after it.
answers = false;
const failing = omp.emit("session_start", omp.ctx("failing"));
const following = omp.emit("session_switch", omp.ctx("following"));
for (let turns = 0, count = children.length; children.length === count; turns++) {
  assert.ok(turns < 1000, "the failing conversation starts its server");
  await Promise.resolve();
}
answers = true;
await Promise.all([failing, following]);
await new Promise(setImmediate);
assert.equal(log.at(-1), "receive following");
assert.equal(children.at(-1).exitCode, null, "the later conversation keeps its server");

// An own server named cccc replaces the tools; it may connect at any time.
await omp.emit("session_start", omp.ctx("late"));
deliver("CCCC message", {});
assert.equal(calls.length, 1);
log.length = 0;
omp.others.push({ name: "mcp__cccc_help", mcpServerName: "cccc" });
assert.throws(() => deliver("CCCC message", {}), /replaced/);
await new Promise(setImmediate);
assert.equal(calls.length, 1, "nothing is delivered to a conversation that would answer as someone else");
assert.deepEqual(log, ["receive stopped"]);
assert.equal(children.at(-1).exitCode, 0);
await omp.emit("session_switch", omp.ctx("next"));
await new Promise(setImmediate);
assert.equal(log.at(-1), "receive stopped");
assert.match(omp.notices.at(-1), /named cccc/);
omp.others.length = 0;
await omp.emit("session_switch", omp.ctx("background"));
assert.equal(log.at(-1), "receive background");
omp.others.push({ name: "mcp__cccc_help", mcpServerName: "cccc" });
tick();
await new Promise(setImmediate);
assert.equal(log.at(-1), "receive stopped", "a server that connects later also ends receiving");
assert.equal(tick, undefined);
