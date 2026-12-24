import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import receive from "./receive.ts";

// Installed by `cccc sessions enable --runtime omp`; native configuration stays in OMP.
const executable = __CCCC_EXECUTABLE__;
const home = __CCCC_HOME__;

const unknown = reason => `${reason} CCCC may already have carried out this call: check before repeating it.`;

// OMP may run configured MCP servers in one process shared by all of a user's
// sessions, where CCCC cannot tell which conversation is calling. This
// extension runs the CCCC server itself, as a child of this OMP process.
async function connect(pi, ctx, lost) {
  const session = ctx.sessionManager.getSessionId();
  const child = spawn(executable, ["mcp", "--local-session-runtime", "omp"], {
    env: { ...process.env, CCCC_HOME: home }, stdio: ["pipe", "pipe", "ignore"],
  });
  const pending = new Map();
  let last = 0;
  const closed = new Promise<void>(resolve => {
    child.once("error", () => {});
    child.once("close", () => {
      for (const { reject } of pending.values()) reject(new Error(unknown("The CCCC tools process stopped.")));
      pending.clear();
      resolve();
      lost();
    });
  });
  child.stdin.on("error", () => {});
  createInterface({ input: child.stdout }).on("line", line => {
    let message;
    try { message = JSON.parse(line); } catch { child.kill(); return; }
    const call = pending.get(message.id);
    if (!call) return;
    pending.delete(message.id);
    if (message.error) call.reject(new Error(message.error.message));
    else call.resolve(message.result);
  });
  const write = message => { if (!child.stdin.destroyed) child.stdin.write(JSON.stringify({ jsonrpc: "2.0", ...message }) + "\n"); };
  const request = (method, params, signal?) => new Promise<any>((resolve, reject) => {
    // A call that is already cancelled must not reach CCCC and take effect.
    if (signal?.aborted) return reject(new Error("Cancelled"));
    if (child.exitCode !== null || child.stdin.destroyed) return reject(new Error("CCCC tools are not available. Restart OMP, or enable CCCC for OMP again."));
    const id = ++last;
    const cancel = () => {
      if (!pending.delete(id)) return;
      write({ method: "notifications/cancelled", params: { requestId: id } });
      reject(new Error(unknown("Cancelled.")));
    };
    const settle = done => value => { signal?.removeEventListener("abort", cancel); done(value); };
    pending.set(id, { resolve: settle(resolve), reject: settle(reject) });
    write({ id, method, params });
    signal?.addEventListener("abort", cancel, { once: true });
  });
  const close = async () => {
    if (!child.stdin.destroyed) child.stdin.end();
    const timer = setTimeout(() => child.kill(), 1000);
    try { await closed; } finally { clearTimeout(timer); }
  };
  const slow = setTimeout(() => child.kill(), 10000);
  try {
    await request("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "omp", version: "1" } });
    write({ method: "notifications/initialized" });
    const { tools } = await request("tools/list", {});
    for (const tool of tools) {
      pi.registerTool({
        name: `mcp__${tool.name}`, label: tool.name, description: tool.description, parameters: tool.inputSchema,
        // Send the tool with every request, and ask for approval as for an MCP tool.
        loadMode: "essential", approval: "write",
        async execute(_id, params, signal, _update, caller) {
          if (caller.agent?.kind === "sub" || caller.sessionManager.getSessionId() !== session) throw new Error("CCCC tools belong to the main conversation.");
          const { content, isError } = await request("tools/call", { name: tool.name, arguments: params }, signal);
          return { content, isError };
        },
      });
    }
  } catch (error) { await close(); throw error; } finally { clearTimeout(slow); }
  return close;
}

// A project or user may define an MCP server named cccc. OMP then uses that
// server's tools, which would answer CCCC messages with another identity.
const replaced = pi => pi.getAllTools().some(tool => tool.mcpServerName === "cccc");

export default function (pi) {
  const native = {};
  // The conversation CCCC serves: its session, how to notify, and how to close its server.
  let current;
  let turn = Promise.resolve();
  const next = work => (turn = turn.catch(() => {}).then(work));
  // Queued work names its conversation, so that it cannot end a later one.
  const stop = async (conversation = current) => {
    if (conversation !== current) return;
    current = undefined;
    clearInterval(conversation?.watch);
    await Promise.all([native.session_shutdown(), conversation?.close?.()]);
  };
  const fail = (conversation, text) => {
    if (conversation !== current || conversation.failed) return;
    conversation.failed = true;
    conversation.notify(text, "warning");
    next(() => stop(conversation));
  };
  const unavailable = "CCCC tools are unavailable, so this session no longer receives messages. Check `cccc sessions list --include-offline`, then restart OMP.";
  const taken = "CCCC is off in this session: an MCP server named cccc in the project or user configuration replaces its tools. Remove or rename it, then restart OMP.";
  // Receiving is the same as in Pi. OMP differs in when a conversation begins and ends.
  receive({
    on: (event, handler) => { native[event] = handler; },
    sendUserMessage(...input) {
      if (replaced(pi)) { if (current) fail(current, taken); throw new Error("CCCC tools are replaced"); }
      pi.sendUserMessage(...input);
    },
  });
  // CCCC's own agents, Chet and Secretary load this extension too and keep their integration.
  const owned = () => ["CCCC_ACTOR_ID", "CCCC_GROUP_TERMINAL_CHET_INSTANCE", "CCCC_SECRETARY_TASK_TOKEN", "CCCC_SECRETARY_TASK_TOKEN_FILE"].some(key => process.env[key]) || process.env.CCCC_MCP_TOOL_PROFILE === "secretary-task";
  // OMP announces /new, /resume and /branch in the same process without a shutdown.
  const open = (event, ctx) => {
    if (owned() || ctx.agent?.kind === "sub") return;
    return next(async () => {
      const session = ctx.sessionManager.getSessionId();
      if (session === current?.session && !current.failed) return;
      await stop();
      const conversation: any = current = { session, notify: (...text) => ctx.ui.notify(...text) };
      // Receive only while the tools work: a member that receives must be able to answer.
      const lost = () => fail(conversation, unavailable);
      try { conversation.close = await connect(pi, ctx, lost); } catch { return lost(); }
      if (replaced(pi)) return fail(conversation, taken);
      if (!conversation.failed && !await native.session_start(event, ctx)) return stop(conversation);
      // OMP connects configured servers in the background, after the conversation has started.
      conversation.watch = setInterval(() => { if (replaced(pi)) fail(conversation, taken); }, 1000);
      conversation.watch.unref();
    });
  };
  for (const event of ["session_start", "session_switch", "session_branch"]) pi.on(event, open);
  pi.on("message_start", (event, ctx) => { if (ctx.agent?.kind !== "sub") native.message_start(event); });
  pi.on("session_shutdown", (_event, ctx) => { if (ctx.agent?.kind !== "sub") return next(() => stop()); });
}
