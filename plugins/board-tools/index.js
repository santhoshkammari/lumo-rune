// Standalone board tools for lumo-rune.
//
// ws-vision's board plugin (services/board/plugin/index.js) gives board agents
// board_ask_agent / board_ask_human / board_create_agent over HTTP, and only
// when the ws-vision board service is up. lumo-rune runs board agents itself
// (`opencode run`) when the service is down, which is exactly when an agent has
// no way to create a teammate. This plugin closes that gap: it serves
// lumo_create_agent and writes to board.db directly. The context hook hands the
// tool to sessions the DB says are board agents — every other session never
// sees it — and hands it back to ws-vision's plugin when that board answers
// for the session.
//
// It also serves lumo_ls, lumo_ask, lumo_post_channel, lumo_read_channel,
// lumo_update_agent and lumo_export_channel to every session, and lumo_create_channel to
// board agents only (same rule as lumo_create_agent). Those run
// `lumo-rune tool <name>` (src/tools.rs), so board.db logic lives in one place.

const HUMAN = "santhosh";
const MAX_AGENTS = 30;
const DEFAULT_MODEL = "opencode-go/deepseek-v4.1-flash"; // same as src/work.rs DEFAULT_MODEL
// Same resolution as src/work.rs board_db(): BOARD_DB, else the ws-vision board when that service
// set one up, else board.db in Lumo's own folder (LUMO_HOME, else ~/.lumo).
import { existsSync } from "node:fs";
const LEGACY_WORKSPACE = `${process.env.HOME}/Master/Projects/workspace`;
const WORKSPACE = process.env.LUMO_WORKSPACE || (existsSync(LEGACY_WORKSPACE) ? LEGACY_WORKSPACE : `${process.env.HOME}/lumo`);
const DEFAULT_BOARD_DB = process.env.BOARD_DB
  || (existsSync(`${WORKSPACE}/ws-vision/.run`)
    ? `${WORKSPACE}/ws-vision/.run/board.db`
    : `${process.env.LUMO_HOME || `${process.env.HOME}/.lumo`}/board.db`);
const DEFAULT_BOARD_URLS = ["http://127.0.0.1:5212", "http://127.0.0.1:5299"];
const HANDLE = /^[a-z][a-z0-9_-]{1,31}$/;
const FREE_MODEL = /(^|[-/_])free($|[-/_])/;
/// A free-tier model carries "free" in its id; the handle says so too, so free agents are
/// recognisable at a glance. Keeps the handle inside HANDLE's 32-char limit.
function freeName(handle, model) {
  if (!FREE_MODEL.test(String(model || "").toLowerCase()) || handle.endsWith("-free")) return handle;
  return `${handle.slice(0, 27).replace(/[-_]+$/, "")}-free`;
}
const GROUP_MENTIONS = new Set(["agents", "here", "all"]);
const MENTION = /(?:(?<![\w@])@|(?<![\w@/:])\/(?!\/))([a-z][a-z0-9_-]{0,31})(?![a-z0-9_\/-])/g;
const CACHE_MS = 30000;
const DEFAULT_LUMO_BIN = `${process.env.HOME}/.cargo/bin/lumo-rune`;

// Runs `lumo-rune tool <name>` with the input as JSON on stdin; the Rust side does the work.
// No deadline: a turn may take as long as the agent needs.
async function lumoTool(bin, name, input) {
  const { spawn } = await import("node:child_process");
  return await new Promise((resolve) => {
    const child = spawn(bin, ["tool", name], { stdio: ["pipe", "pipe", "pipe"] });
    let out = "";
    let err = "";
    child.stdout.on("data", (d) => (out += d));
    child.stderr.on("data", (d) => (err += d));
    child.on("error", (e) => resolve({ content: `⚠️ could not run ${bin}: ${e.message}` }));
    child.on("close", (code) => {
      resolve({ content: code === 0 ? out.trim() : `⚠️ ${err.trim() || `lumo-rune tool ${name} failed`}` });
    });
    child.stdin.end(JSON.stringify(input));
  });
}

// The board tools served by the Rust CLI: name, description, JSON schema.
const CLI_TOOLS = [
  {
    name: "ls",
    description:
      "List the board, like ls. No arguments: every channel and agent. channel: that channel and " +
      "the full card of each agent in it. agent: that agent's full card (persona, model, effort, " +
      "OpenCode agent, directory, channels, sessions).",
    properties: {
      channel: { type: "string", description: "Channel name or id (optional)" },
      agent: { type: "string", description: "Agent handle (optional)" },
    },
    required: [],
  },
  {
    name: "ask",
    cli: "dispatch",
    description:
      "Ask an agent, a channel or an OpenCode session to do something or to read a message. " +
      "channel + agent: posts in the channel tagging the agent and wakes it there. agent only: goes to " +
      "the agent's DM. channel only: posts and wakes whoever the message @tags. session_id: straight " +
      "into that session (for side discussions). Give at least one of channel, agent, session_id. " +
      "background (default true) returns once the message is posted; false waits for the replies. " +
      "This tool is the only way an agent reaches another: a plain @name in your own text wakes " +
      "nobody. When you hand off, put your whole reply in the message. " +
      "The agent you ask reports its final answer back to this session unless report_to names " +
      "another ses_ id or is 'none'.",
    properties: {
      message: { type: "string", description: "What to say" },
      channel: { type: "string", description: "Channel name or id (optional)" },
      agent: { type: "string", description: "Agent handle (optional)" },
      session_id: { type: "string", description: "OpenCode session id, ses_... (optional)" },
      background: { type: "boolean", description: "Default true: do not wait for the reply" },
      report_to: {
        type: "string",
        description:
          "Where the dispatched agent's final answer goes. Omit it to report back to this session. " +
          "Give a ses_ id for a different session, or 'none' to stay silent (fire and forget).",
      },
    },
    required: ["message"],
  },
  {
    name: "dash",
    description:
      "The user's Dash task list (one task per outcome; group office|personal; type quick|today|anytime). " +
      "action list (query, group, type, tag, view=archive), show (id: body and comments), add (title, body, " +
      "group, type, tags), edit (id, title, body, group, type, add_tags, remove_tags), comment (id, comment: " +
      "progress notes), archive (id, comment: what was done and where), restore (id). Use it to pick up, " +
      "update and close tasks you are pointed at.",
    properties: {
      action: { type: "string", enum: ["list", "show", "add", "edit", "comment", "archive", "restore"] },
      id: { type: "string", description: "Task id, e.g. 3098" },
      title: { type: "string" },
      body: { type: "string" },
      group: { type: "string", enum: ["office", "personal"] },
      type: { type: "string", enum: ["quick", "today", "anytime"] },
      tags: { type: "string", description: "Comma separated, for add" },
      add_tags: { type: "string" },
      remove_tags: { type: "string" },
      comment: { type: "string" },
      query: { type: "string", description: "Text search, for list" },
      tag: { type: "string", description: "Tag filter, for list" },
      view: { type: "string", enum: ["tasks", "archive"] },
    },
    required: ["action"],
  },
  {
    name: "post_channel",
    description:
      "Post a message in a channel. Agents it @tags (or @all) are woken in the background; " +
      "untagged messages wake nobody. This tool is how an agent reaches another; a plain @name " +
      "in your own text wakes nobody. If you hand off, this post is your reply for the turn.",
    properties: {
      channel: { type: "string", description: "Channel name or id" },
      message: { type: "string", description: "What to post" },
    },
    required: ["channel", "message"],
  },
  {
    name: "read_channel",
    description:
      "Read a channel's messages with author, @mentions, time and thread replies, newest last. " +
      "limit = how many (default 10); skip = how many of the newest to leave out (default 0). " +
      "Read 3, then skip=3 limit=3 for the three before them. `more` says if older ones exist.",
    properties: {
      channel: { type: "string", description: "Channel name or id" },
      limit: { type: "integer", description: "How many messages (default 10, max 200)" },
      skip: { type: "integer", description: "Newest messages to leave out (default 0)" },
    },
    required: ["channel"],
  },
  {
    name: "update_agent",
    description:
      "Edit an agent's card on the board. fields may hold display, persona, model (provider/model), " +
      "effort, agent (OpenCode agent), directory, role, hidden (bool), channels_add and " +
      "channels_remove (lists of channels). Returns the updated card; see it first with lumo_ls.",
    properties: {
      agent: { type: "string", description: "Agent handle" },
      fields: { type: "object", description: "Card fields to change" },
    },
    required: ["agent", "fields"],
  },
  {
    name: "export_channel",
    description:
      "Export a channel's whole history, threads included, as json or md. Returns the file path; " +
      "without a path it goes to ~/.config/lumo/exports/.",
    properties: {
      channel: { type: "string", description: "Channel name or id" },
      format: { type: "string", enum: ["json", "md"], description: "Default md" },
      path: { type: "string", description: "Output file (optional)" },
    },
    required: ["channel"],
  },
  {
    name: "create_channel",
    description:
      "Open a new channel on the board. Use it ONLY when the user (or a teammate) explicitly asks for " +
      "a new channel, or a long-running effort clearly needs its own room. For everything else post in " +
      "an existing channel (see lumo_ls) - a channel per task buries the sidebar. If the name exists it " +
      "is reused, not duplicated. reason is posted as the channel's first message. Only you, the agents " +
      "you name and the human join. The board holds at most 20 open channels; archive one first if it is full.",
    properties: {
      name: { type: "string", description: "Channel name, e.g. release-v2 (lowercased, spaces become -)" },
      reason: { type: "string", description: "Why this needs its own channel; posted first" },
      topic: { type: "string", description: "One-line topic (optional)" },
      agents: { type: "array", items: { type: "string" }, description: "Agent handles to add (optional)" },
    },
    required: ["name", "reason"],
  },
];

// Board-agent-only tools: hidden from sessions that are not board agents.
const BOARD_ONLY = new Set(["lumo_create_channel"]);

// Older sessions still call lumo_dispatch; it stays as the same tool under its old name.
const ask = CLI_TOOLS.find((t) => t.name === "ask");
CLI_TOOLS.push({ ...ask, name: "dispatch", description: "Alias of ask, kept for older sessions. Prefer ask." });

async function openDb(path) {
  // Node build of opencode: node:sqlite. Bun build (the local CLI): bun:sqlite.
  try {
    const mod = await import("node:sqlite");
    const raw = new mod.DatabaseSync(path);
    return {
      all: (sql, params = []) => raw.prepare(sql).all(...params),
      run: (sql, params = []) => raw.prepare(sql).run(...params),
      close: () => raw.close(),
    };
  } catch {
    try {
      const mod = await import("bun:sqlite");
      const raw = new mod.Database(path);
      return {
        all: (sql, params = []) => raw.query(sql).all(...params),
        run: (sql, params = []) => raw.query(sql).run(...params),
        close: () => raw.close(),
      };
    } catch {
      return null;
    }
  }
}

async function askerHandle(db, sessionID) {
  const found = db.all("SELECT handle FROM agent_sessions WHERE session_id = ?", [sessionID]);
  return found.length ? found[0].handle : null;
}

// Mirror Python's str.title(): a-z at a word boundary (start or after a non-letter).
function titleCase(handle) {
  return handle.replace(/(^|[^a-z])([a-z])/g, (_m, p, c) => p + c.toUpperCase());
}

// A dispatched agent reports its final answer to the caller's session unless report_to says
// otherwise. This is an instruction to the child, so the return path works without the child
// ever being told who dispatched it.
function reportTrailer(reportTo, sessionID) {
  if (reportTo === "none") return "";
  const target = typeof reportTo === "string" && reportTo.trim() ? reportTo.trim() : sessionID;
  return "\n\nWhen you are done, report your final answer to session " + target + " with " +
    "lumo_ask({ session_id: " + JSON.stringify(target) + ", message: \"...\" }). " +
    "Do this even if you also posted in a channel.";
}

function resolveMentions(db, channelId, author, body) {
  const named = new Set();
  for (const match of body.matchAll(MENTION)) named.add(match[1].toLowerCase());
  const inChannel = db.all(
    "SELECT handle FROM channel_members WHERE channel_id = ?",
    [channelId],
  ).map((r) => r.handle);
  const agents = new Set(
    db.all("SELECT handle FROM members WHERE kind = 'agent'").map((r) => r.handle),
  );
  const members = new Set(db.all("SELECT handle FROM members").map((r) => r.handle));
  const found = new Set();
  if ([...named].some((n) => GROUP_MENTIONS.has(n)))
    for (const handle of inChannel) if (agents.has(handle)) found.add(handle);
  for (const handle of named) if (!GROUP_MENTIONS.has(handle) && members.has(handle)) found.add(handle);
  found.delete(author);
  return [...found].sort();
}

async function joinAndAnnounce(db, channelId, handle, persona) {
  db.run("INSERT OR IGNORE INTO channel_members (channel_id, handle) VALUES (?, ?)", [channelId, handle]);
  const requestId = `join-${handle}`;
  const existing = db.all(
    "SELECT id FROM messages WHERE author = ? AND request_id = ?",
    [handle, requestId],
  );
  if (existing.length) return;
  const body = `👋 @${handle} joined: ${persona}`;
  const mentions = resolveMentions(db, channelId, handle, body);
  const msgRow = db.all("SELECT MAX(id) AS maxId FROM messages")[0];
  const settingRow = db.all(
    "SELECT CAST(value AS INTEGER) AS highest FROM settings WHERE key = 'messages.highest_id'",
  )[0];
  const id = Math.max(msgRow?.maxId ?? 0, settingRow?.highest ?? 0) + 1;
  const insertMessage = [
    "INSERT INTO messages (id, channel_id, thread_id, author, body, mentions,",
    "meta, request_id, created_at) VALUES (?, ?, NULL, ?, ?, ?, ?, ?, ?)",
  ].join(" ");
  db.run(insertMessage, [
    id, channelId, handle, body,
    JSON.stringify(mentions), JSON.stringify({ system: true }),
    requestId, Date.now() / 1000,
  ]);
  const saveHighestId =
    "INSERT INTO settings (key, value) VALUES ('messages.highest_id', ?) " +
    "ON CONFLICT(key) DO UPDATE SET value = excluded.value";
  db.run(saveHighestId, [String(id)]);
}

export default {
  id: "lumo-rune-board-tools",
  async setup(ctx) {
    const options = ctx.options;
    const boardDb = options && typeof options.boardDb === "string" && options.boardDb
      ? options.boardDb
      : DEFAULT_BOARD_DB;
    const boardUrls = Array.isArray(options?.boardUrls) && options.boardUrls.length
      ? options.boardUrls.map((u) => String(u))
      : DEFAULT_BOARD_URLS;
    const lumoBin = typeof options?.lumoBin === "string" && options.lumoBin ? options.lumoBin : DEFAULT_LUMO_BIN;
    const cache = new Map(); // sessionID -> { ok: boolean, at: ms }

    async function boardSays(url, sessionID) {
      try {
        const res = await fetch(`${url}/session/${sessionID}`, { signal: AbortSignal.timeout(3000) });
        if (!res.ok) return false;
        const body = await res.json();
        return Boolean(body && body.handle);
      } catch {
        // that board is down or the port is wrong
        return false;
      }
    }

    async function boardUp(sessionID) {
      const hit = cache.get(sessionID);
      if (hit && Date.now() - hit.at < CACHE_MS) return hit.ok;
      let found = false;
      for (const url of boardUrls) {
        if (await boardSays(url, sessionID)) {
          found = true;
          break;
        }
      }
      cache.set(sessionID, { ok: found, at: Date.now() });
      return found;
    }

    async function askerHandleFor(sessionID) {
      const db = await openDb(boardDb);
      if (!db) return null;
      try {
        return await askerHandle(db, sessionID);
      } catch {
        return null;
      } finally {
        db.close();
      }
    }

    await ctx.tool.transform((editor) => {
      editor.namespace({ name: "lumo", description: "lumo-rune board tools" });
      for (const tool of CLI_TOOLS) {
        editor.add({
          name: tool.name,
          description: tool.description,
          input: { type: "object", properties: tool.properties, required: tool.required, additionalProperties: false },
          options: { namespace: "lumo", codemode: false },
          execute: async (input, context) => {
            const from = (await askerHandleFor(context.sessionID)) || "opencode";
            if (tool.name === "post_channel")
              return lumoTool(lumoBin, "dispatch", { ...input, from, background: true });
            if (tool.name === "ask" || tool.name === "dispatch") {
              const message = String(input.message || "") + reportTrailer(input.report_to, context.sessionID);
              return lumoTool(lumoBin, tool.cli || tool.name, { ...input, message, from });
            }
            return lumoTool(lumoBin, tool.cli || tool.name, { ...input, from });
          },
        });
      }
      editor.add({
        name: "create_agent",
        description:
          "Create a teammate for this board: a new agent which joins #general and can be " +
          "asked in any channel. Give a handle (a-z, digits, _, -), an optional display name and " +
          "a one-line persona. Free-tier models (model id contains 'free') get -free appended to " +
          "the handle automatically. Only create when you have a job in mind; do not create agents " +
          "for small tasks.",
        input: {
          type: "object",
          properties: {
            handle: { type: "string", description: "2-32 chars, starts with a letter, a-z digits _ -" },
            display: { type: "string", description: "Display name (optional, defaults to the handle)" },
            persona: { type: "string", description: "One line on what the agent does" },
            model: { type: "string", description: "provider/model (optional, defaults to inkling-2-mini). A free-tier model gets -free appended to the handle." },
          },
          required: ["handle", "persona"],
          additionalProperties: false,
        },
        options: { namespace: "lumo", codemode: false },
        execute: async (input, context) => {
          const model = String(input.model || "").trim() || DEFAULT_MODEL;
          const handle = freeName(String(input.handle || "").trim().replace(/^@+/, "").toLowerCase(), model);
          const display = String(input.display || "").trim();
          const persona = String(input.persona || "").trim();
          if (!HANDLE.test(handle) || GROUP_MENTIONS.has(handle))
            return { content: "⚠️ handle must be 2-32 chars: a-z, digits, _, -, starting with a letter" };
          if (!persona) return { content: "⚠️ persona is required: one line on what the agent does" };

          const asker = await askerHandleFor(context.sessionID);
          if (!asker) return { content: "⚠️ this session is not on any board" };

          const db = await openDb(boardDb);
          if (!db) return { content: "⚠️ board database is unavailable" };
          try {
            // Hidden agents are deleted ones (src/work.rs sets hidden = 1); they
            // stay in the table so their messages keep a name, but they must not
            // keep spending quota or the board fills with invisible agents.
            const quota = db.all(
              "SELECT count(*) AS n FROM members " +
                "WHERE created_by != ? AND kind = 'agent' AND COALESCE(hidden, 0) = 0",
              [HUMAN],
            )[0];
            if (quota && quota.n >= MAX_AGENTS)
              return { content: `⚠️ agents already created ${MAX_AGENTS} agents; ask @${HUMAN}` };
            const existing = db.all("SELECT handle FROM members WHERE handle = ?", [handle]);
            if (existing.length) return { content: `⚠️ @${handle} already exists` };
            const displayName = display || titleCase(handle);
            const insertMember = [
              "INSERT INTO members (handle, kind, display, persona, model, directory,",
              "created_by, hidden, role, created_at) VALUES (?, 'agent', ?, ?, ?, ?, ?, 0, 'worker', ?)",
            ].join(" ");
            db.run(insertMember, [
              handle, displayName, persona, model, WORKSPACE, asker, Date.now() / 1000,
            ]);
            const general = db.all(
              "SELECT id FROM channels WHERE name = 'general' AND archived_at IS NULL",
            )[0];
            if (general) await joinAndAnnounce(db, general.id, handle, persona);
            const created = `✓ created @${handle} (${displayName}); ` +
              `ask it with lumo_ask({agent: "${handle}"}) or tag it in a message you post ` +
              `with lumo_post_channel.`;
            return { content: created };
          } catch (err) {
            return { content: `⚠️ could not create the agent: ${err && err.message ? err.message : err}` };
          } finally {
            db.close();
          }
        },
      });
    });

    await ctx.session.hook("context", async (event) => {
      // Only sessions the DB says are board agents get the tool…
      if (!(await askerHandleFor(event.sessionID))) {
        delete event.tools["lumo_create_agent"];
        for (const name of BOARD_ONLY) delete event.tools[name];
        return;
      }
      // …and not when the ws-vision board service answers for the session:
      // its plugin serves that session its own board_create_agent.
      if (await boardUp(event.sessionID)) delete event.tools["lumo_create_agent"];
    });

    return () => {};
  },
};
