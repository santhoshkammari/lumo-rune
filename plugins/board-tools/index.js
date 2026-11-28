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

const HUMAN = "santhosh";
const MAX_AGENTS = 30;
const DEFAULT_MODEL = "inkling-gpu4/inkling-2-mini";
const WORKSPACE = "/home/ntlpt24/Master/Projects/workspace";
const DEFAULT_BOARD_DB = "/home/ntlpt24/Master/Projects/workspace/ws-vision/.run/board.db";
const DEFAULT_BOARD_URLS = ["http://127.0.0.1:5212", "http://127.0.0.1:5299"];
const HANDLE = /^[a-z][a-z0-9_-]{1,31}$/;
const GROUP_MENTIONS = new Set(["agents", "here", "all"]);
const MENTION = /(?<![\w@])@([a-z][a-z0-9_-]{0,31})/g;
const CACHE_MS = 30000;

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
      editor.add({
        name: "create_agent",
        description:
          "Create a teammate for this board: a new agent which joins #general and can be " +
          "asked in any channel. Give a handle (a-z, digits, _, -), an optional display name and " +
          "a one-line persona. Only create when you have a job in mind; do not create agents " +
          "for small tasks.",
        input: {
          type: "object",
          properties: {
            handle: { type: "string", description: "2-32 chars, starts with a letter, a-z digits _ -" },
            display: { type: "string", description: "Display name (optional, defaults to the handle)" },
            persona: { type: "string", description: "One line on what the agent does" },
          },
          required: ["handle", "persona"],
          additionalProperties: false,
        },
        options: { namespace: "lumo", codemode: false },
        execute: async (input, context) => {
          const handle = String(input.handle || "").trim().replace(/^@+/, "").toLowerCase();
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
            const quota = db.all(
              "SELECT count(*) AS n FROM members WHERE created_by != ? AND kind = 'agent'",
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
              handle, displayName, persona, DEFAULT_MODEL, WORKSPACE, asker, Date.now() / 1000,
            ]);
            const general = db.all(
              "SELECT id FROM channels WHERE name = 'general' AND archived_at IS NULL",
            )[0];
            if (general) await joinAndAnnounce(db, general.id, handle, persona);
            const created = `✓ created @${handle} (${displayName}); ` +
              `tag it with @${handle} in any channel to use it.`;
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
        return;
      }
      // …and not when the ws-vision board service answers for the session:
      // its plugin serves that session its own board_create_agent.
      if (await boardUp(event.sessionID)) delete event.tools["lumo_create_agent"];
    });

    return () => {};
  },
};
