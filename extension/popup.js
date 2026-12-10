// The toolbar button's popup: whether the browser reaches Custom Download Manager (and, when it
// doesn't, a link to the help page's section for why), then two tabs (#1496): Downloads (CDM's
// newest downloads, popup-downloads.js) and Settings (pausing capture, the video button in full
// screen, the last download left to the browser, #404; CDM's Options). background.js
// does the work; popup-ui.js has the shared pieces.
const ext = globalThis.browser ?? globalThis.chrome;
const HELP = "https://github.com/kaan0d/custom-download-manager#build";
// Settings' Help: the project's issues, to ask or report.
const ISSUES = "https://github.com/kaan0d/custom-download-manager/issues";
const t = (key, ...subs) => ext.i18n.getMessage(key, subs) || key;
const $ = (id) => document.getElementById(id);
const ask = (m) => ext.runtime.sendMessage(m).catch(() => ({ ok: false }));
const lang = "en";
const query = new URLSearchParams(location.search);

document.documentElement.lang = lang;
document.documentElement.dir = t("@@bidi_dir") === "rtl" ? "rtl" : "ltr";
for (const el of document.querySelectorAll("[data-i18n]")) el.textContent = t(el.dataset.i18n);
for (const el of document.querySelectorAll("[data-i18n-placeholder]")) el.placeholder = t(el.dataset.i18nPlaceholder);
for (const el of document.querySelectorAll("[data-i18n-label]")) {
  el.setAttribute("aria-label", t(el.dataset.i18nLabel));
  if (el.tagName === "BUTTON") el.title = t(el.dataset.i18nLabel);
}
for (const el of document.querySelectorAll("[data-icon]")) el.prepend(icon(el.dataset.icon));
$("help").href = ISSUES;

// ---- its size --------------------------------------------------------------------------------

// 400 pixels wide by default (popup.css), up to the 800 a browser allows. `?w=` sets it for the
// pictures.
if (/^\d{3}$/.test(query.get("w") || "")) {
  document.documentElement.style.setProperty("--popup-w", `${Math.min(800, Math.max(320, Number(query.get("w"))))}px`);
}

// ---- tabs ------------------------------------------------------------------------------------

const TABS = ["downloads", "settings"];
function selectTab(name, focus = false) {
  for (const n of TABS) {
    const on = n === name;
    const tab = $(`tab-${n}`);
    tab.setAttribute("aria-selected", String(on));
    tab.tabIndex = on ? 0 : -1;
    $(`panel-${n}`).hidden = !on;
    if (on && focus) tab.focus();
  }
  document.body.dataset.tab = name;
}
const tabs = () => TABS.map((n) => $(`tab-${n}`));
roving(document.querySelector(".tabs"), tabs, { axis: "x", onMove: (el) => selectTab(el.id.slice(4)) });
for (const tab of tabs()) tab.addEventListener("click", () => selectTab(tab.id.slice(4)));
// The first tab: Downloads; `?tab=` for the tests and the pictures.
const firstTab = TABS.includes(query.get("tab")) ? query.get("tab") : "downloads";
selectTab(firstTab);
Downloads.start();

// ---- the header: connected or not ---------------------------------------------------------------

async function show() {
  const s = await ask({ type: "state" });
  const box = $("status");
  const text = $("status-text");
  box.classList.remove("ok", "bad", "warn");
  let problem = "";
  if (s.connected && s.why === "update-app") {
    box.classList.add("warn");
    text.textContent = t("popup_conn_update");
    problem = t("status_update_app");
  } else if (s.connected) {
    box.classList.add(s.paused ? "warn" : "ok");
    text.textContent = s.paused ? t("popup_conn_paused") : s.app ? t("popup_conn", s.app) : t("popup_conn_plain");
    box.title = s.paused ? t("status_paused") : s.app ? t("status_connected_version", s.app) : t("status_connected");
  } else {
    box.classList.add("bad");
    text.textContent = t("popup_conn_off");
    problem = t(`status_${(s.why || "not_installed").replace(/-/g, "_")}`);
  }
  $("problem").hidden = !problem;
  $("problem-text").textContent = problem;
  const fix = $("fix");
  fix.hidden = s.connected && s.why !== "update-app";
  fix.href = HELP;
  $("take").checked = !s.paused;
  showDeclined(s.connected && s.declined);
  $("take").disabled = !s.connected;
  $("open").disabled = $("options").disabled = !s.connected;
  await showSite(s.connected);
}

// ---- the button on this tab's site ---------------------------------------------------------

// The active tab's site, and whether the button over videos shows there (CDM's Options: the
// button on, the site not listed). The switch lists or unlists it, as the button's "Never on".
let siteHost = "";
async function showSite(connected) {
  // `?page=ADDRESS`: the tab showing it (the popup opened in a tab of its own, for the tests).
  const page = query.get("page");
  const [tab] = page
    ? (await ext.tabs.query({}).catch(() => [])).filter((x) => /^https?:/.test(x.url || "") && new URL(x.url).origin === new URL(page).origin).slice(-1)
    : await ext.tabs.query({ active: true, currentWindow: true }).catch(() => []);
  const r = tab && connected ? await ask({ type: "site", tab: tab.id }) : null;
  siteHost = (r && r.host) || "";
  $("site-row").hidden = !siteHost;
  if (!siteHost) return;
  $("site-text").textContent = t("popup_site_on", siteHost);
  $("site").checked = Boolean(r.on);
}
$("site").addEventListener("change", async (e) => {
  if (!siteHost) return;
  const reply = await ask({ type: "site-set", host: siteHost, on: e.target.checked });
  if (!reply.ok) e.target.checked = !e.target.checked;
});

// ---- left to the browser ------------------------------------------------------------------

// The last download left to the browser by CDM's Options, and which one (#208); a later one
// taken clears it (background.js noteLeft). A reason this version can't name says no more.
function showDeclined(d) {
  const box = $("declined");
  box.hidden = !(d && d.why);
  if (box.hidden) return;
  const what = d.name ? t("popup_declined", d.name) : t("popup_declined_unnamed");
  const key = `declined_${String(d.why).replace(/-/g, "_")}`;
  const why = t(key);
  $("declined-what").textContent = what;
  $("declined-what").title = what;
  $("declined-why").textContent = why === key ? "" : why;
}

// ---- Settings ---------------------------------------------------------------------------------

// Hide the download button over videos while the page is in full screen (#670), off as installed.
const hideFullscreen = $("video-hide-fullscreen");
$("video-hide-fullscreen-row").title = t("popup_video_hide_fullscreen_title");
ext.storage.local.get({ hideVideoFullscreen: false })
  .then((v) => (hideFullscreen.checked = Boolean(v.hideVideoFullscreen)))
  .catch(() => {});
hideFullscreen.addEventListener("change", () =>
  ext.storage.local.set({ hideVideoFullscreen: hideFullscreen.checked }).catch(() => {}));

// The video button's look (video.js buttonStyle): its pages already open follow at once.
const styles = [...$("video-style").querySelectorAll("button")];
function showStyle(v) {
  for (const s of styles) {
    const on = s.dataset.style === v;
    s.setAttribute("aria-checked", String(on));
    s.tabIndex = on ? 0 : -1;
  }
}
ext.storage.local.get({ buttonStyle: "full" }).then((v) => showStyle(v.buttonStyle)).catch(() => showStyle("full"));
for (const s of styles) {
  s.addEventListener("click", () => {
    showStyle(s.dataset.style);
    ext.storage.local.set({ buttonStyle: s.dataset.style }).catch(() => {});
  });
}

// #1735: the video button back in its corner and its menu listing everything, on every site
// (video.js keeps both per site; its pages already open follow at once).
$("video-reset").addEventListener("click", () =>
  ext.storage.local.remove(["positions", "videoFilters"])
    .then(() => sayBriefly(t("popup_video_reset_done"), "ok"), () => {}));

$("take").addEventListener("change", async (e) => {
  await ask({ type: "pause", paused: !e.target.checked });
  show();
});
$("open").addEventListener("click", async () => {
  await ask({ type: "open-app" });
  window.close();
});
// Options in CDM.
$("options").addEventListener("click", async () => {
  await ask({ type: "open-options" });
  window.close();
});

show();
