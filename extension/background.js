// Hands downloads from the browser to the InternetGrabber program on this
// computer. Nothing is sent anywhere else.

const api = globalThis.browser ?? globalThis.chrome;
const HOST = "org.internetgrabber.app";
const isWeb = (url) => /^https?:\/\//i.test(url ?? "");

/** Asks the program; `undefined` when it isn't there. */
async function ask(message) {
  try {
    const answer = await api.runtime.sendNativeMessage(HOST, message);
    if (answer?.types) await api.storage.local.set({ types: answer.types });
    await api.storage.local.set({ connected: Boolean(answer?.ok) });
    return answer?.ok ? answer : undefined;
  } catch {
    await api.storage.local.set({ connected: false });
    return undefined;
  }
}

/** The program's own list of file types, where * stands for any characters. */
function isWanted(name, types) {
  const type = /\.([^.\\/]+)$/.exec(name ?? "")?.[1]?.toUpperCase();
  if (!type) return false;
  return types.toUpperCase().split(/\s+/).filter(Boolean).some((pattern) => {
    const plain = pattern.split("*").map((s) => s.replace(/[^A-Z0-9]/g, "\\$&"));
    return new RegExp(`^${plain.join(".*")}$`).test(type);
  });
}

const baseName = (path) => (path ?? "").split(/[\\/]/).pop();

function nameInUrl(url) {
  try {
    return decodeURIComponent(baseName(new URL(url).pathname));
  } catch {
    return "";
  }
}

async function cookiesFor(url, storeId) {
  try {
    const found = await api.cookies.getAll(storeId ? { url, storeId } : { url });
    return found.map((c) => `${c.name}=${c.value}`).join("; ");
  } catch {
    return "";
  }
}

async function send(url, name, referer, storeId) {
  const link = { url, name, referer: isWeb(referer) ? referer : "", cookie: await cookiesFor(url, storeId) };
  return ask({ type: "add", links: [link], user_agent: navigator.userAgent });
}

// A download that a form asked for (POST) can't be repeated by its address, so
// the browser keeps those.
const posted = new Set();
api.webRequest.onBeforeRequest.addListener(
  (r) => {
    if (r.method === "GET") {
      posted.delete(r.url);
    } else {
      posted.add(r.url);
      if (posted.size > 200) posted.delete(posted.values().next().value);
    }
  },
  { urls: ["http://*/*", "https://*/*"], types: ["main_frame", "sub_frame"] },
);

/** True when the program took the download. */
async function take(item) {
  const url = item.finalUrl || item.url;
  const { off, types } = await api.storage.local.get(["off", "types"]);
  if (off || !isWeb(url) || posted.has(url) || posted.has(item.url)) return false;
  const name = baseName(item.filename) || nameInUrl(url);
  const wanted = types ?? (await ask({ type: "hello" }))?.types;
  if (!wanted || !isWanted(name, wanted)) return false;
  return Boolean(await send(url, name, item.referrer, item.cookieStoreId));
}

async function drop(id) {
  try {
    await api.downloads.cancel(id);
  } catch {
    // It has ended already.
  }
  try {
    await api.downloads.erase({ id });
  } catch {
    // Not in the list any more.
  }
}

if (api.downloads.onDeterminingFilename) {
  // Chrome and Edge wait here, before anything is written or asked.
  api.downloads.onDeterminingFilename.addListener((item, suggest) => {
    take(item)
      .then((taken) => (taken ? drop(item.id) : undefined))
      .catch(() => undefined)
      .finally(() => suggest());
    return true;
  });
} else {
  // Firefox: hold the download while the program is asked.
  api.downloads.onCreated.addListener(async (item) => {
    if (item.state !== "in_progress") return;
    const held = await api.downloads.pause(item.id).then(() => true, () => false);
    if (await take(item).catch(() => false)) {
      await drop(item.id);
    } else if (held) {
      await api.downloads.resume(item.id).catch(() => undefined);
    }
  });
}

// -- the menu of a right click ----------------------------------------------

api.runtime.onInstalled.addListener(async () => {
  await api.contextMenus.removeAll();
  api.contextMenus.create({
    id: "link",
    title: api.i18n.getMessage("download_this"),
    contexts: ["link", "image", "video", "audio"],
  });
  api.contextMenus.create({
    id: "selected",
    title: api.i18n.getMessage("download_selected"),
    contexts: ["selection"],
  });
  api.contextMenus.create({ id: "all", title: api.i18n.getMessage("download_all"), contexts: ["page"] });
  await ask({ type: "hello" });
});
api.runtime.onStartup.addListener(() => ask({ type: "hello" }));

function problem() {
  api.action.setBadgeText({ text: "!" });
  setTimeout(() => api.action.setBadgeText({ text: "" }), 5000);
}

api.contextMenus.onClicked.addListener(async (info, tab) => {
  const page = info.frameUrl || info.pageUrl;
  if (info.menuItemId === "link") {
    const url = [info.linkUrl, info.srcUrl].find(isWeb);
    if (!url || !(await send(url, "", page, tab?.cookieStoreId))) problem();
    return;
  }
  const [found] = await api.scripting.executeScript({
    target: { tabId: tab.id, frameIds: [info.frameId ?? 0] },
    args: [info.menuItemId === "selected"],
    func: (onlySelected) => {
      const marked = getSelection();
      const links = [...document.links].filter((a) => !onlySelected || marked.containsNode(a, true));
      return [...new Set(links.map((a) => a.href.split("#")[0]))];
    },
  });
  const here = page.split("#")[0];
  const links = (found?.result ?? []).filter((url) => isWeb(url) && url !== here).slice(0, 5000);
  const answer =
    links.length > 0 &&
    (await ask({ type: "add", links: links.map((url) => ({ url, referer: page })), user_agent: navigator.userAgent }));
  if (!answer) problem();
});
