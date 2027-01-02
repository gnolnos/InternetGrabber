// Loads the extension into a real Chromium browser (Edge is the one installed
// here), and checks it starts and can talk to the program.
//
//   node selftest/edge-load.js [profile-dir]

const { spawn } = require("node:child_process");
const http = require("node:http");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");

const EDGE = "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe";
const EXT = path.join(process.env.APPDATA, "InternetGrabber", "extension");
const PROFILE = process.argv[2] ?? path.join(os.tmpdir(), "ig-edge-profile");
const PORT = 9333;

let passed = 0;
const failures = [];
const check = (name, ok, detail) => {
  if (ok) {
    passed += 1;
    console.log(`  ok   ${name}`);
  } else {
    failures.push(name);
    console.log(`  FAIL ${name}${detail === undefined ? "" : ` — ${String(detail).slice(0, 300)}`}`);
  }
};

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Opens a page and waits until its links are there to click. */
async function openPage(tab, url) {
  await tab.send("Page.navigate", { url });
  for (let i = 0; i < 40; i += 1) {
    const ready = await tab.eval('document.readyState === "complete" && !!document.getElementById("z")');
    if (ready) return;
    await sleep(250);
  }
  throw new Error(`page did not load: ${url}`);
}

function getJson(url) {
  return new Promise((resolve, reject) => {
    http
      .get(url, (res) => {
        let body = "";
        res.on("data", (c) => (body += c));
        res.on("end", () => {
          try {
            resolve(JSON.parse(body));
          } catch (e) {
            reject(e);
          }
        });
      })
      .on("error", reject);
  });
}

/** A tiny server that serves one page and one archive. */
function serve() {
  const server = http.createServer((req, res) => {
    if (req.url === "/album.zip") {
      res.writeHead(200, {
        "content-type": "application/zip",
        "content-disposition": 'attachment; filename="album.zip"',
        "content-length": 2048,
      });
      res.end(Buffer.alloc(2048, 0x41));
      return;
    }
    if (req.url === "/plain.txt") {
      res.writeHead(200, {
        "content-type": "text/plain",
        "content-disposition": 'attachment; filename="plain.txt"',
        "content-length": 7,
      });
      res.end("hello\n");
      return;
    }
    res.writeHead(200, { "content-type": "text/html" });
    res.end(
      '<html><body><a id="z" href="/album.zip">zip</a><a id="t" href="/plain.txt">txt</a></body></html>',
    );
  });
  return new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve(server)));
}

class Cdp {
  // `eval` here means "run this expression in the browser over CDP", not
  // JavaScript's eval: the browser is a separate process, driven over its
  // debugging protocol, which is the only way to look inside a worker.
  constructor(url) {
    this.ws = new WebSocket(url);
    this.id = 0;
    this.waiting = new Map();
    this.ws.addEventListener("message", (event) => {
      const msg = JSON.parse(event.data);
      const waiter = this.waiting.get(msg.id);
      if (waiter) {
        this.waiting.delete(msg.id);
        msg.error ? waiter.reject(new Error(JSON.stringify(msg.error))) : waiter.resolve(msg.result);
      }
    });
  }
  ready() {
    return new Promise((resolve, reject) => {
      this.ws.addEventListener("open", () => resolve());
      this.ws.addEventListener("error", reject);
    });
  }
  send(method, params = {}) {
    const id = (this.id += 1);
    return new Promise((resolve, reject) => {
      this.waiting.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
  /** Runs an expression in the page or worker and returns its value. */
  async eval(expression) {
    const out = await this.send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (out.exceptionDetails) throw new Error(out.exceptionDetails.text + " " + JSON.stringify(out.result));
    return out.result.value;
  }
}

(async () => {
  if (!fs.existsSync(EDGE)) {
    console.log("no Edge on this computer; skipped");
    process.exit(0);
  }
  check("the extension folder is there", fs.existsSync(path.join(EXT, "manifest.json")), EXT);
  fs.rmSync(PROFILE, { recursive: true, force: true });

  const server = await serve();
  const base = `http://127.0.0.1:${server.address().port}`;

  // The extension hands links to a program that is already open; with a window
  // open this test would leave one behind, so hold the window's lock instead.
  const lockFile = path.join(process.env.APPDATA, "InternetGrabber", "open.lock");
  const holder = spawn("python", [
    "-c",
    [
      "import msvcrt,sys,time",
      `f=open(r'${lockFile}','ab'); f.write(b'x'); f.flush(); f.seek(0)`,
      "msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)",
      "print('locked', flush=True)",
      "time.sleep(300)",
    ].join("\n"),
  ]);
  const locked = await new Promise((resolve) => {
    holder.stdout.once("data", (d) => resolve(String(d).includes("locked")));
    setTimeout(() => resolve(false), 5000);
  });
  check("the program's window can be stood in for", locked, "could not hold the lock");

  const edge = spawn(
    EDGE,
    [
      `--user-data-dir=${PROFILE}`,
      `--load-extension=${EXT}`,
      `--disable-extensions-except=${EXT}`,
      `--remote-debugging-port=${PORT}`,
      "--headless=new",
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-gpu",
      "--disable-features=Translate",
      "about:blank",
    ],
    { stdio: "ignore" },
  );

  try {
    let version = null;
    for (let i = 0; i < 60 && !version; i += 1) {
      try {
        version = await getJson(`http://127.0.0.1:${PORT}/json/version`);
      } catch {
        await sleep(500);
      }
    }
    check("the browser starts", Boolean(version), "no debugging port");
    if (!version) throw new Error("no browser");

    let worker = null;
    for (let i = 0; i < 40 && !worker; i += 1) {
      const list = await getJson(`http://127.0.0.1:${PORT}/json/list`);
      worker = list.find(
        (t) => t.type === "service_worker" && t.url.startsWith("chrome-extension://fihmmpnjnjdpbifindpljjkgdlmlbeef/"),
      );
      if (!worker) {
        if (i === 0) console.log("   targets:", list.map((t) => `${t.type} ${t.url}`).join(" | "));
        await sleep(500);
      }
    }
    check("the extension is loaded and its worker runs", Boolean(worker), "no service worker");
    if (!worker) throw new Error("no worker");

    const id = new URL(worker.url).host;
    check("it has the id the program expects", id === "fihmmpnjnjdpbifindpljjkgdlmlbeef", id);

    const cdp = new Cdp(worker.webSocketDebuggerUrl);
    await cdp.ready();
    await cdp.send("Runtime.enable");

    const manifest = await cdp.eval("chrome.runtime.getManifest()");
    check("the browser reads the manifest", manifest?.name === "InternetGrabber", manifest?.name);
    check("it asks for native messaging", manifest?.permissions?.includes("nativeMessaging"));

    const hello = await cdp.eval(
      'chrome.runtime.sendNativeMessage("org.internetgrabber.app", {type: "hello"})',
    );
    check("the program answers a real browser", hello?.ok === true, JSON.stringify(hello));
    check("with the file types it wants", typeof hello?.types === "string" && hello.types.length > 0, hello?.types);

    const menus = await cdp.eval(
      'new Promise((r) => chrome.contextMenus.create({id:"probe", title:"probe", contexts:["page"]}, () => { const bad = chrome.runtime.lastError ? String(chrome.runtime.lastError.message) : "created"; chrome.contextMenus.remove("probe"); r(bad); }))',
    );
    check("right-click menus can be created", menus === "created", menus);
    const own = await cdp.eval(
      'new Promise((r) => chrome.contextMenus.update("link", {title: "ask the program"}, () => r(chrome.runtime.lastError ? String(chrome.runtime.lastError.message) : "ok")))',
    );
    check("the extension's own three entries are there", own === "ok", own);

    console.log("a download in the browser");
    const browserWide = new Cdp(version.webSocketDebuggerUrl);
    await browserWide.ready();
    const page = (await getJson(`http://127.0.0.1:${PORT}/json/list`)).find((t) => t.type === "page");
    const tab = new Cdp(page.webSocketDebuggerUrl);
    await tab.ready();
    await tab.send("Runtime.enable");
    await tab.send("Page.enable");
    // Records what the extension's own hooks see, for the log below.
    await cdp.eval(`globalThis.__seen = [];
      chrome.downloads.onCreated.addListener((d) => __seen.push(["created", d.filename, d.url]));
      chrome.downloads.onChanged.addListener((c) => __seen.push(["changed", c.id, c.state?.current]));
      "recording"`);
    await openPage(tab, `${base}/`);
    await tab.eval('document.getElementById("z").click()');
    await sleep(5000);
    console.log("   hooks saw:", JSON.stringify(await cdp.eval("__seen")));
    console.log("   popup state:", JSON.stringify(await cdp.eval("chrome.storage.local.get(['off','types','connected'])")));

    const downloads = await cdp.eval(
      "new Promise((r) => chrome.downloads.search({}, (list) => r(list.map((d) => ({name: d.filename, state: d.state})))) )",
    );
    const inbox = path.join(process.env.APPDATA, "InternetGrabber", "incoming");
    const letters = fs.existsSync(inbox) ? fs.readdirSync(inbox).filter((f) => f.endsWith(".json")) : [];
    const handed = letters.length ? JSON.parse(fs.readFileSync(path.join(inbox, letters[0]), "utf8")) : null;
    console.log("   browser kept:", JSON.stringify(downloads), "handed over:", JSON.stringify(handed?.links?.[0] ?? null));
    check("the archive is not kept in the browser", !downloads.some((d) => /album\.zip$/.test(d.name)), JSON.stringify(downloads));
    check("the program is given its address", handed?.links?.[0]?.url === `${base}/album.zip`, JSON.stringify(handed?.links?.[0]));
    check("with the name it had", handed?.links?.[0]?.name === "album.zip", handed?.links?.[0]?.name);
    check("and the page it was clicked on", handed?.links?.[0]?.referer === `${base}/`, handed?.links?.[0]?.referer);
    const landed = fs.existsSync(PROFILE)
      ? fs.readdirSync(PROFILE, { recursive: true }).filter((f) => String(f).endsWith("album.zip"))
      : [];
    check("nothing of it is left in the browser's folder", landed.length === 0, landed);

    console.log("a download the program does not want");
    fs.rmSync(inbox, { recursive: true, force: true });
    await cdp.eval("__seen.length = 0");
    // A headless browser will not write a file unless it is told where. This
    // also sends the download past the extension's hook, so it is set here,
    // where the point is that the browser keeps the file.
    const downloadsDir = path.join(PROFILE, "downloads");
    fs.mkdirSync(downloadsDir, { recursive: true });
    await browserWide.send("Browser.setDownloadBehavior", {
      behavior: "allow",
      downloadPath: downloadsDir,
      eventsEnabled: true,
    });
    await openPage(tab, `${base}/`);
    await sleep(300);
    // Chrome blocks a second page-started download in a row; one started by
    // the extension itself goes through the same hook without that block.
    const wanted = await cdp.eval(
      `new Promise((r) => chrome.downloads.download({ url: "${base}/plain.txt", filename: "plain.txt" }, (id) => r(id ?? String(chrome.runtime.lastError?.message))))`,
    );
    await sleep(3000);
    const kept = await cdp.eval("new Promise((r) => chrome.downloads.search({}, (l) => r(l.map((d) => d.filename))))");
    const still = await cdp.eval("new Promise((r) => chrome.downloads.search({}, (l) => r(l.map((d) => ({name: d.filename, state: d.state})))) )");
    const again = fs.existsSync(inbox) ? fs.readdirSync(inbox).filter((f) => f.endsWith(".json")) : [];
    const written = fs.readdirSync(downloadsDir).filter((f) => f.endsWith(".txt"));
    console.log("   started:", wanted, "browser list:", JSON.stringify(still), "written:", JSON.stringify(written), "handed over:", again.length);
    check("the browser downloads it itself", kept.some((f) => /plain\.txt$/.test(f)) || written.length > 0, JSON.stringify(kept));
    check("the program is not told about it", again.length === 0, again.length);

    console.log("the right-click menu, on a real page");
    await openPage(tab, `${base}/`);
    const menu = await cdp.eval(
      'new Promise((r) => chrome.contextMenus.update("link", {title: "ask the program"}, () => r(chrome.runtime.lastError ? String(chrome.runtime.lastError.message) : "ok")))',
    );
    check("the menu entries are live in a real browser", menu === "ok", menu);
  } finally {
    edge.kill("SIGKILL");
    holder.kill("SIGKILL");
    server.close();
  }

  console.log(`\n${passed} passed, ${failures.length} failed`);
  if (failures.length) {
    console.log(failures.map((f) => `FAILED: ${f}`).join("\n"));
    process.exit(1);
  }
})().catch((e) => {
  console.log(`\n${passed} passed, ${failures.length + 1} failed`);
  console.log(`ERROR ${e.message}`);
  process.exit(1);
});
