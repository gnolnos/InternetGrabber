// Runs the browser extension's background script with a stand-in for the
// browser API, so its decisions can be checked without a real browser.
//
//   node selftest/extension-sim.js

const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const source = fs.readFileSync(path.join(__dirname, "..", "extension", "background.js"), "utf8");

let passed = 0;
const failures = [];

function check(name, ok, detail) {
  if (ok) {
    passed += 1;
    console.log(`  ok   ${name}`);
  } else {
    failures.push(name);
    console.log(`  FAIL ${name}${detail ? ` — ${detail}` : ""}`);
  }
}

function browser(options = {}) {
  const log = { sent: [], menus: [], cancelled: [], erased: [], badge: [] };
  const store = Object.assign({}, options.store);
  const listeners = {};
  const on = (name) => (cb) => (listeners[name] = cb);
  const cookies = options.cookies ?? [];
  const api = {
    storage: {
      local: {
        get: async (keys) => {
          const list = typeof keys === "string" ? [keys] : Array.isArray(keys) ? keys : Object.keys(keys ?? {});
          const out = {};
          for (const key of list) if (key in store) out[key] = store[key];
          return out;
        },
        set: async (values) => Object.assign(store, values),
      },
    },
    runtime: {
      sendNativeMessage: async (host, message) => {
        log.sent.push({ host, message });
        return options.answer ? options.answer(message) : { ok: true, types: options.types ?? "ZIP RAR ISO 7Z" };
      },
      onInstalled: { addListener: on("installed") },
      onStartup: { addListener: on("startup") },
    },
    downloads: {
      cancel: async (id) => log.cancelled.push(id),
      erase: async (id) => log.erased.push(id),
      pause: async () => undefined,
      resume: async () => undefined,
      onDeterminingFilename: options.chromium === false ? undefined : { addListener: on("determining") },
      onCreated: { addListener: on("created") },
    },
    webRequest: { onBeforeRequest: { addListener: on("request") } },
    contextMenus: {
      removeAll: async () => (log.menus.length = 0),
      create: (item) => log.menus.push(item),
      onClicked: { addListener: on("menu") },
    },
    scripting: {
      // The injected function runs for real, against a stand-in page.
      executeScript: async ({ func, args }) => [
        { result: func(...args, { links: options.links ?? [], selected: options.selected ?? [] }) },
      ],
    },
    action: { setBadgeText: async (arg) => log.badge.push(arg.text) },
    i18n: { getMessage: (key) => key },
    cookies: { getAll: async () => cookies },
  };
  const sandbox = {
    chrome: api,
    navigator: { userAgent: "Mozilla/5.0 (simulated)" },
    // A page holding `options.links`; `options.selected` is the highlight.
    document: { links: (options.links ?? []).map((href) => ({ href })) },
    getSelection: () => ({ containsNode: (a) => (options.selected ?? []).includes(a.href) }),
    URL,
    console,
    setTimeout,
    Promise,
    Set,
    RegExp,
    JSON,
  };
  sandbox.globalThis = sandbox;
  vm.createContext(sandbox);
  vm.runInContext(source, sandbox, { filename: "background.js" });
  return { api, log, store, listeners };
}

const tick = () => new Promise((resolve) => setImmediate(resolve));

/** A download the browser has just started. */
function download(overrides = {}) {
  return Object.assign(
    {
      id: 7,
      url: "https://example.org/files/album.zip",
      finalUrl: "https://example.org/files/album.zip",
      filename: "C:\\Users\\me\\Downloads\\album.zip",
      referrer: "https://example.org/page",
      state: "in_progress",
      cookieStoreId: "firefox-container-1",
    },
    overrides,
  );
}

/** Lets Chrome's "which name?" hook decide, and returns what it was told. */
async function determine(ctx, item) {
  let suggested = 0;
  ctx.listeners.determining(item, () => (suggested += 1));
  for (let i = 0; i < 40; i += 1) await tick();
  return suggested;
}

const adds = (log) => log.sent.filter((s) => s.message.type === "add");

(async () => {
  console.log("installing the extension");
  {
    const ctx = browser();
    await ctx.listeners.installed();
    await tick();
    const ids = ctx.log.menus.map((m) => m.id).join(",");
    check("three right-click entries", ids === "link,selected,all", ids);
    check("asks the program who it is", ctx.log.sent[0]?.message.type === "hello");
    check("remembers it is connected", ctx.store.connected === true);
    check("keeps the program's file types", ctx.store.types === "ZIP RAR ISO 7Z", ctx.store.types);
  }

  console.log("a download the program wants");
  {
    const ctx = browser({ cookies: [{ name: "sid", value: "abc" }] });
    const suggested = await determine(ctx, download());
    check("browser download is dropped", ctx.log.cancelled[0] === 7, JSON.stringify(ctx.log.cancelled));
    check("its list entry is cleared", ctx.log.erased[0]?.id === 7, JSON.stringify(ctx.log.erased));
    const sent = ctx.log.sent.at(-1);
    check("link goes to the program", sent?.message.links?.[0]?.url === "https://example.org/files/album.zip");
    check("with the name the browser chose", sent?.message.links?.[0]?.name === "album.zip");
    check("with the page it came from", sent?.message.links?.[0]?.referer === "https://example.org/page");
    check("with the page's cookies", sent?.message.links?.[0]?.cookie === "sid=abc", sent?.message.links?.[0]?.cookie);
    check("and the browser's name", /simulated/.test(sent?.message.user_agent ?? ""));
    check("the browser is always told to go on", suggested === 1);
  }

  console.log("a download the program does not want");
  {
    const ctx = browser();
    const suggested = await determine(ctx, download({ url: "https://example.org/notes.txt", finalUrl: undefined, filename: "C:\\dl\\notes.txt" }));
    check("browser keeps it", ctx.log.cancelled.length === 0);
    check("nothing is sent about it", adds(ctx.log).length === 0);
    check("the browser is told to go on", suggested === 1);
  }

  console.log("with the popup's switch off");
  {
    const ctx = browser({ store: { off: true } });
    await determine(ctx, download());
    check("browser keeps everything", ctx.log.cancelled.length === 0 && ctx.log.sent.length === 0);
  }

  console.log("a download a form asked for");
  {
    const ctx = browser();
    ctx.listeners.request({ method: "POST", url: "https://example.org/files/album.zip" });
    await determine(ctx, download());
    check("left to the browser", ctx.log.cancelled.length === 0 && ctx.log.sent.length === 0);

    const again = browser();
    again.listeners.request({ method: "POST", url: "https://example.org/files/album.zip" });
    again.listeners.request({ method: "GET", url: "https://example.org/files/album.zip" });
    await determine(again, download());
    check("taken once the address works on its own", again.log.cancelled[0] === 7);
  }

  console.log("the program is not running");
  {
    const ctx = browser({ answer: () => undefined });
    const suggested = await determine(ctx, download());
    check("browser keeps the download", ctx.log.cancelled.length === 0);
    check("the popup is told it is apart", ctx.store.connected === false);
    check("the browser is told to go on", suggested === 1);
  }

  console.log("the right-click menus");
  {
    const ctx = browser();
    ctx.listeners.menu({ menuItemId: "link", linkUrl: "https://example.org/a.iso", pageUrl: "https://example.org/" }, {});
    for (let i = 0; i < 10; i += 1) await tick();
    check("a link on the page is sent", ctx.log.sent.at(-1)?.message.links?.[0]?.url === "https://example.org/a.iso");

    const all = browser({ links: ["https://example.org/1.zip", "https://example.org/1.zip", "https://example.org/2.zip", "mailto:a@b"] });
    await all.listeners.installed();
    all.log.badge.length = 0;
    all.log.sent.length = 0;
    await all.listeners.menu({ menuItemId: "all", pageUrl: "https://example.org/" }, { id: 3 });
    check(
      "every link on the page, once each, web only",
      JSON.stringify(all.log.sent.at(-1)?.message.links.map((l) => l.url)) ===
        JSON.stringify(["https://example.org/1.zip", "https://example.org/2.zip"]),
      JSON.stringify(all.log.sent.at(-1)?.message.links),
    );
    check("the page is given as where they came from", all.log.sent.at(-1)?.message.links[0].referer === "https://example.org/");

    const empty = browser({ links: [] });
    await empty.listeners.installed();
    empty.log.badge.length = 0;
    await empty.listeners.menu({ menuItemId: "all", pageUrl: "https://example.org/" }, { id: 3 });
    check("a page with no links shows a warning", empty.log.badge.includes("!"));
  }

  console.log("the right-click menus, on the selected text only");
  {
    const ctx = browser({
      links: ["https://example.org/a.zip", "https://example.org/b.zip"],
      selected: ["https://example.org/b.zip"],
    });
    await ctx.listeners.installed();
    ctx.log.sent.length = 0;
    await ctx.listeners.menu({ menuItemId: "selected", pageUrl: "https://example.org/" }, { id: 3 });
    check(
      "only the highlighted links are sent",
      JSON.stringify(adds(ctx.log).at(-1)?.message.links.map((l) => l.url)) === JSON.stringify(["https://example.org/b.zip"]),
      JSON.stringify(adds(ctx.log).at(-1)?.message.links),
    );
  }

  console.log("Firefox, which has no 'which name?' hook");
  {
    const ctx = browser({ chromium: false });
    check("listens where the download is created", typeof ctx.listeners.created === "function");
    let suggested = await determine(ctx, download()).catch(() => 0);
    check("the other hook is not used", suggested === 0);
    await ctx.listeners.created(download());
    for (let i = 0; i < 40; i += 1) await tick();
    check("a wanted download is taken here too", ctx.log.cancelled[0] === 7, JSON.stringify(ctx.log.cancelled));

    const elsewhere = browser({ chromium: false });
    await elsewhere.listeners.created(download({ state: "complete", url: "https://example.org/x.zip" }));
    for (let i = 0; i < 10; i += 1) await tick();
    check("a download that already ended is left alone", elsewhere.log.cancelled.length === 0);
  }

  console.log(`\n${passed} passed, ${failures.length} failed`);
  if (failures.length) {
    console.log(failures.map((f) => `FAILED: ${f}`).join("\n"));
    process.exit(1);
  }
})();
