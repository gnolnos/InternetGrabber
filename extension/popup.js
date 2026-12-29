const api = globalThis.browser ?? globalThis.chrome;
const text = (key) => api.i18n.getMessage(key);
const on = document.getElementById("on");
const state = document.getElementById("state");

document.getElementById("on-text").textContent = text("take_downloads");
api.storage.local.get("off").then(({ off }) => (on.checked = !off));
on.addEventListener("change", () => api.storage.local.set({ off: !on.checked }));

api.runtime
  .sendNativeMessage("org.internetgrabber.app", { type: "hello" })
  .then((answer) => {
    if (!answer?.ok) throw new Error("refused");
    api.storage.local.set({ types: answer.types, connected: true });
    state.className = "good";
    state.textContent = text("connected");
  })
  .catch(() => {
    state.className = "bad";
    state.textContent = text("not_connected");
  });
