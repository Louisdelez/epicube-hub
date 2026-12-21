// Epicube Hub mobile — la boutique des applications Epicube (mobile.epicube.ch).
//
// Une seule page, quatre sections (Store, Rechercher, Installer, Plus) et une fiche par application,
// choisies par l'adresse (#/, #/recherche, #/installer, #/plus, #/app/<identifiant>).
// Le catalogue vient de /api/store (public) ; le service worker en garde la dernière copie.
// Politique de sécurité stricte : aucun script ni style dans la page, tout est construit ici.
"use strict";

const $ = (id) => document.getElementById(id);

/** Construit un élément : h("a", { href, class, text, onclick }, enfants…). */
function h(tag, attrs = {}, ...children) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null || v === false) continue;
    if (k === "class") el.className = v;
    else if (k === "text") el.textContent = v;
    else if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else if (v === true) el.setAttribute(k, "");
    else el.setAttribute(k, v);
  }
  for (const c of children.flat(Infinity)) {
    if (c === undefined || c === null || c === false) continue;
    el.append(c instanceof Node ? c : document.createTextNode(String(c)));
  }
  return el;
}

const SVG_NS = "http://www.w3.org/2000/svg";
const ICONS = {
  share: "M12 3v12M8 7l4-4 4 4M6 11H4v10h16V11h-2",
  plus: "M12 5v14M5 12h14",
  dots: "M12 5h.01M12 12h.01M12 19h.01",
  menu: "M4 7h16M4 12h16M4 17h16",
  install: "M12 3v12M7 10l5 5 5-5M4 20h16",
  monitor: "M3 4h18v12H3zM8 20h8M12 16v4",
  phone: "M7 2h10v20H7zM11 18h2",
  check: "M5 12l5 5 9-10",
  open: "M14 4h6v6M20 4l-9 9M18 14v6H4V6h6",
  back: "M15 5l-7 7 7 7",
};
function icon(name) {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("class", "i");
  const path = document.createElementNS(SVG_NS, "path");
  path.setAttribute("d", ICONS[name] || "");
  svg.append(path);
  return svg;
}

// ---------------------------------------------------------------- Appareil et installation

const ua = navigator.userAgent;
const IS_ANDROID = /Android/i.test(ua);
// iPadOS se présente comme un Mac : on le reconnaît à son écran tactile.
const IS_IOS = !IS_ANDROID && (/iPhone|iPad|iPod/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1));
const DEVICE = IS_IOS ? "ios" : IS_ANDROID ? "android" : "pc";
const BROWSER = (() => {
  if (IS_IOS) return /CriOS/.test(ua) ? "chrome" : /FxiOS/.test(ua) ? "firefox" : /EdgiOS/.test(ua) ? "edge" : "safari";
  if (/SamsungBrowser/.test(ua)) return "samsung";
  if (/Firefox\//.test(ua)) return "firefox";
  if (/Edg\//.test(ua)) return "edge";
  if (/OPR\//.test(ua)) return "opera";
  if (/Chrome\//.test(ua)) return "chrome";
  if (/Safari\//.test(ua)) return "safari";
  return "autre";
})();
const IS_MAC = !IS_IOS && /Macintosh/.test(ua);

function isInstalled() {
  return window.matchMedia("(display-mode: standalone)").matches
    || window.matchMedia("(display-mode: window-controls-overlay)").matches
    || navigator.standalone === true;
}

let installPrompt = null;
window.addEventListener("beforeinstallprompt", (e) => {
  e.preventDefault();
  installPrompt = e;
  refreshInstall();
});
window.addEventListener("appinstalled", () => {
  installPrompt = null;
  toast("Epicube Hub mobile est installé.");
  refreshInstall();
});

async function install() {
  if (installPrompt) {
    const p = installPrompt;
    installPrompt = null;
    p.prompt();
    const choice = await p.userChoice.catch(() => null);
    if (choice && choice.outcome === "accepted") toast("Installation en cours…");
    refreshInstall();
    return;
  }
  openSheet("Installer Epicube Hub mobile", installSteps(DEVICE, BROWSER, "Epicube Hub mobile"));
}

function refreshInstall() {
  $("install-top").hidden = isInstalled();
  if (state.route.name === "install" || state.route.name === "store") render();
}

/** Les gestes pour installer une application web, selon l'appareil et le navigateur. */
function steps(device, browser, appName) {
  const name = `« ${appName} »`;
  if (device === "ios") {
    if (browser === "safari") return [
      ["share", "Touchez le bouton Partager", "Le carré avec une flèche, en bas de l'écran sur iPhone, en haut sur iPad."],
      ["plus", "Choisissez « Sur l'écran d'accueil »", "Faites défiler la liste si vous ne le voyez pas."],
      ["check", "Touchez « Ajouter »", `Laissez « Ouvrir comme app web » activé. ${name} apparaît sur l'écran d'accueil.`],
    ];
    return [
      ["share", "Touchez le bouton Partager", "Dans la barre d'adresse ou le menu du navigateur (iOS 16.4 ou plus récent)."],
      ["plus", "Choisissez « Sur l'écran d'accueil »", "Si l'option manque, ouvrez cette page dans Safari et recommencez."],
      ["check", "Touchez « Ajouter »", `${name} apparaît sur l'écran d'accueil.`],
    ];
  }
  if (device === "android") {
    if (browser === "samsung") return [
      ["menu", "Ouvrez le menu ≡", "En bas à droite de Samsung Internet."],
      ["plus", "« Ajouter la page à », puis « Écran d'accueil »", ""],
      ["check", "Confirmez avec « Ajouter »", `${name} apparaît avec vos applications.`],
    ];
    if (browser === "firefox") return [
      ["dots", "Ouvrez le menu ⋮", "À côté de la barre d'adresse."],
      ["plus", "Touchez « Installer » ou « Ajouter à l'écran d'accueil »", ""],
      ["check", "Confirmez", `${name} apparaît avec vos applications.`],
    ];
    return [
      ["dots", "Ouvrez le menu ⋮", "En haut à droite de Chrome."],
      ["install", "Touchez « Installer l'application »", "Ou « Ajouter à l'écran d'accueil », puis « Installer »."],
      ["check", "Confirmez", `${name} s'installe et rejoint vos applications.`],
    ];
  }
  if (IS_MAC && browser === "safari") return [
    ["share", "Menu Fichier de Safari", "Ou le bouton Partager de la barre d'outils."],
    ["plus", "Choisissez « Ajouter au Dock »", "Safari 17 (macOS Sonoma) ou plus récent."],
    ["check", "Cliquez sur « Ajouter »", `${name} s'ouvre depuis le Dock et le Launchpad, dans sa propre fenêtre.`],
  ];
  if (browser === "firefox") return [
    ["monitor", "Ouvrez cette page dans Chrome ou Edge", "Firefox sur ordinateur ne sait pas encore installer les applications web."],
    ["install", "Cliquez sur l'icône d'installation", "Au bout de la barre d'adresse."],
    ["check", "Confirmez « Installer »", `${name} s'ouvre dans sa propre fenêtre, depuis le menu Démarrer, le Dock ou les applications.`],
  ];
  return [
    ["install", "Cliquez sur l'icône d'installation", "Au bout de la barre d'adresse (un écran avec une flèche)."],
    ["dots", "Ou passez par le menu", browser === "edge"
      ? "Menu …, « Applications », puis « Installer ce site en tant qu'application »."
      : "Menu ⋮, « Caster, enregistrer et partager », puis « Installer la page en tant qu'application »."],
    ["check", "Confirmez « Installer »", `${name} s'ouvre dans sa propre fenêtre, depuis le menu Démarrer, le Dock ou les applications.`],
  ];
}

function installSteps(device, browser, appName, extra) {
  const list = h("ol", { class: "steps" },
    steps(device, browser, appName).map(([ic, title, text], i) =>
      h("li", {}, h("span", { class: "step-n", text: String(i + 1) }),
        h("div", {}, h("strong", { class: "step-title" }, icon(ic), title), text && h("p", { class: "muted", text })))));
  return h("div", { class: "install-steps" }, extra, list);
}

// ---------------------------------------------------------------- Catalogue

const state = {
  apps: null,
  error: null,
  updatedAt: null,
  route: { name: "store" },
  query: "",
  guide: DEVICE,
};

async function loadCatalog() {
  try {
    const res = await fetch("/api/store", { headers: { Accept: "application/json" } });
    if (!res.ok) throw new Error(`Le serveur a répondu ${res.status}.`);
    const data = await res.json();
    state.apps = Array.isArray(data.apps) ? data.apps : [];
    state.updatedAt = data.updated_at || null;
    state.error = null;
  } catch (e) {
    state.error = navigator.onLine === false ? "Pas de connexion à Internet." : (e.message || "Catalogue indisponible.");
  }
  render();
}

const PLATFORM_NAMES = { windows: "Windows", macos: "macOS", linux: "Linux", android: "Android" };
const STATUS = {
  disponible: ["Sur mobile", "ok"],
  bientot: ["Bientôt sur mobile", "soon"],
  aucune: ["Sur ordinateur", "pc"],
};

function desktopPlatforms(app) {
  return (app.platforms || []).filter((p) => p === "windows" || p === "macos" || p === "linux");
}

function hueOf(text) {
  let n = 0;
  for (const c of text) n = (n * 31 + c.codePointAt(0)) % 360;
  return n;
}

/** L'icône d'une application : la sienne, ou ses initiales sur une teinte tirée de son nom. */
function appIcon(app, size = "") {
  const box = h("span", { class: `app-icon ${size}`.trim(), "aria-hidden": "true" });
  const initials = () => {
    box.textContent = "";
    box.classList.add("letters");
    box.style.setProperty("--hue", String(hueOf(app.slug || app.name)));
    box.textContent = app.name.replace(/^Epicube\s+/i, "").split(/\s+/).map((w) => w[0]).join("").slice(0, 2).toUpperCase();
  };
  if (app.icon_url) {
    const img = h("img", { src: app.icon_url, alt: "", loading: "lazy", decoding: "async", referrerpolicy: "no-referrer" });
    img.addEventListener("error", initials, { once: true });
    box.append(img);
  } else initials();
  return box;
}

function badge(app) {
  const [label, cls] = STATUS[app.mobile] || STATUS.aucune;
  return h("span", { class: `badge ${cls}`, text: label });
}

function shortText(text, max = 110) {
  const t = (text || "").replace(/\s+/g, " ").trim();
  return t.length > max ? `${t.slice(0, max - 1).trimEnd()}…` : t;
}

function primaryAction(app, { large = false } = {}) {
  const cls = `btn ${large ? "" : "small"}`.trim();
  if (app.mobile === "disponible" && app.web_url) {
    return h("a", { class: `${cls} primary`, href: app.web_url, target: "_blank", rel: "noopener", onclick: (e) => e.stopPropagation() },
      "Ouvrir");
  }
  if (app.mobile === "bientot") return h("span", { class: `${cls} ghost`, "aria-disabled": "true", text: "Bientôt" });
  if (desktopPlatforms(app).length) {
    return h("a", { class: `${cls} ghost`, href: "https://epicube.ch/", target: "_blank", rel: "noopener", onclick: (e) => e.stopPropagation() },
      "Sur PC");
  }
  return h("span", { class: `${cls} ghost`, "aria-disabled": "true", text: "Bientôt" });
}

function appRow(app) {
  const link = `#/app/${encodeURIComponent(app.slug)}`;
  return h("li", { class: "app-row" },
    h("a", { class: "app-row-link", href: link, "aria-label": app.name }),
    appIcon(app),
    h("div", { class: "app-row-text" },
      h("strong", { text: app.name }),
      h("span", { class: "muted", text: shortText(app.description) || "Un jeu Epicube." }),
      h("span", { class: "app-row-meta" }, badge(app), livePlayers(app))),
    primaryAction(app));
}

function livePlayers(app) {
  const n = app.live && app.live.players;
  return n > 0 ? h("span", { class: "live", text: `${n} en jeu` }) : null;
}

function appList(apps) {
  return h("ul", { class: "app-list" }, apps.map(appRow));
}

// ---------------------------------------------------------------- Vues

function section(title, lead, ...content) {
  return h("section", { class: "block" },
    h("div", { class: "block-head" }, h("h2", { text: title }), lead && h("p", { class: "muted", text: lead })),
    ...content);
}

function loadingOrError() {
  if (state.error && !state.apps) {
    return h("div", { class: "empty" },
      h("p", { text: state.error }),
      h("button", { class: "btn ghost", type: "button", onclick: () => { state.error = null; render(); loadCatalog(); } }, "Réessayer"));
  }
  return h("ul", { class: "app-list skeleton", "aria-label": "Chargement" },
    [0, 1, 2].map(() => h("li", { class: "app-row" }, h("span", { class: "app-icon" }), h("div", { class: "app-row-text" }, h("span"), h("span")))));
}

function installCard() {
  if (isInstalled()) return null;
  const where = { ios: "sur l'écran d'accueil de l'iPhone", android: "avec vos applications Android", pc: "sur l'ordinateur, dans sa propre fenêtre" }[DEVICE];
  return h("aside", { class: "install-card" },
    h("img", { src: "/mobile/icons/icon-192.png", alt: "", width: "64", height: "64" }),
    h("div", {},
      h("strong", { text: "Installez Epicube Hub mobile" }),
      h("p", { class: "muted", text: `Une icône ${where}, sans passer par un store.` })),
    h("button", { class: "btn primary", type: "button", onclick: install }, icon("install"), "Installer"));
}

function viewStore() {
  const hero = h("section", { class: "hero" },
    h("p", { class: "eyebrow", text: "Hub mobile" }),
    h("h1", {}, "Les jeux Epicube,", h("br"), "partout."),
    h("p", { class: "lead", text: "iPhone, Android et PC : chaque application s'installe depuis le navigateur, sans App Store ni Play Store." }),
    h("div", { class: "hero-devices" },
      h("span", {}, icon("phone"), "iPhone"), h("span", {}, icon("phone"), "Android"), h("span", {}, icon("monitor"), "PC et Mac")));

  if (!state.apps) return [hero, installCard(), loadingOrError()];

  const mobile = state.apps.filter((a) => a.mobile === "disponible");
  const soon = state.apps.filter((a) => a.mobile === "bientot");
  const desktop = state.apps.filter((a) => a.mobile === "aucune");

  const featured = mobile[0] || soon[0];
  return [
    hero,
    installCard(),
    featured && featuredCard(featured),
    section("Sur mobile", "Prêtes à jouer sur téléphone, tablette et ordinateur.",
      mobile.length ? appList(mobile) : h("p", { class: "empty-line", text: "Les premières applications arrivent : elles s'afficheront ici dès leur sortie." })),
    soon.length && section("Bientôt sur mobile", "En préparation pour le navigateur.", appList(soon)),
    desktop.length && section("Sur ordinateur", "Avec Epicube Hub, sur Windows, macOS et Linux.", appList(desktop)),
    hubCard(),
    state.error && h("p", { class: "offline", text: `${state.error} Catalogue affiché : dernière copie.` }),
  ];
}

function featuredCard(app) {
  return h("a", { class: "featured", href: `#/app/${encodeURIComponent(app.slug)}` },
    h("span", { class: "eyebrow", text: app.mobile === "disponible" ? "À la une" : "Bientôt" }),
    h("div", { class: "featured-body" },
      appIcon(app, "xl"),
      h("div", {},
        h("strong", { text: app.name }),
        h("p", { text: shortText(app.description, 160) || "Un jeu Epicube." }),
        badge(app))));
}

function hubCard() {
  return h("aside", { class: "hub-card" },
    h("img", { src: "/favicon.png", alt: "", width: "44", height: "44" }),
    h("div", {},
      h("strong", { text: "Epicube Hub pour ordinateur" }),
      h("p", { class: "muted", text: "Le lanceur complet : tous les jeux, les mises à jour, les mods et les parties entre amis." }),
      h("p", { class: "small muted", text: "Windows · macOS · Linux" })),
    h("a", { class: "btn ghost", href: "https://epicube.ch/", target: "_blank", rel: "noopener" }, "Télécharger"));
}

function viewSearch() {
  const input = h("input", {
    type: "search", placeholder: "Un jeu, un mot…", value: state.query, autocomplete: "off",
    "aria-label": "Rechercher une application", enterkeyhint: "search",
  });
  const results = h("div", { class: "results" });
  const draw = () => {
    results.textContent = "";
    if (!state.apps) { results.append(loadingOrError()); return; }
    const q = state.query.trim().toLowerCase();
    const found = state.apps.filter((a) => !q || `${a.name} ${a.slug} ${a.description}`.toLowerCase().includes(q));
    results.append(found.length ? appList(found) : h("p", { class: "empty-line", text: `Aucune application pour « ${state.query.trim()} ».` }));
  };
  input.addEventListener("input", () => { state.query = input.value; draw(); });
  draw();
  queueMicrotask(() => { if (DEVICE === "pc") input.focus(); });
  return [h("h1", { class: "page-title", text: "Rechercher" }), h("div", { class: "search" }, input), results];
}

const GUIDES = [
  ["ios", "iPhone et iPad"],
  ["android", "Android"],
  ["pc", "Ordinateur"],
];

function viewInstall() {
  const installed = isInstalled();
  const status = installed
    ? h("div", { class: "notice ok" }, icon("check"), h("span", { text: "Epicube Hub mobile est installé sur cet appareil." }))
    : h("div", { class: "notice" },
      h("span", { text: `Cet appareil : ${({ ios: "iPhone ou iPad", android: "Android", pc: IS_MAC ? "Mac" : "ordinateur" })[DEVICE]}.` }),
      installPrompt && h("button", { class: "btn primary", type: "button", onclick: install }, icon("install"), "Installer maintenant"));

  const tabs = h("div", { class: "segmented", role: "tablist", "aria-label": "Appareil" },
    GUIDES.map(([key, label]) => h("button", {
      type: "button", role: "tab", "aria-selected": String(state.guide === key),
      onclick: () => { state.guide = key; render(); },
    }, label)));

  const browser = state.guide === DEVICE ? BROWSER : state.guide === "ios" ? "safari" : "chrome";
  return [
    h("h1", { class: "page-title", text: "Installer" }),
    h("p", { class: "lead", text: "Epicube Hub mobile et les jeux Epicube s'installent comme des applications, depuis le navigateur : une icône sur l'écran d'accueil, le plein écran, et les mises à jour toutes seules." }),
    status,
    tabs,
    installSteps(state.guide, browser, "Epicube Hub mobile"),
    h("section", { class: "block" },
      h("div", { class: "block-head" }, h("h2", { text: "Et les jeux ?" })),
      h("p", { class: "muted", text: "Ouvrez la fiche d'un jeu disponible sur mobile, touchez « Ouvrir », puis refaites les mêmes gestes sur sa page : il s'installe à côté du Hub, avec sa propre icône." })),
  ];
}

function viewMore() {
  const link = (href, title, text, ic = "open") => h("li", {},
    h("a", { href, target: href.startsWith("#") ? null : "_blank", rel: "noopener" },
      h("div", {}, h("strong", { text: title }), text && h("span", { class: "muted", text })), icon(ic)));
  return [
    h("h1", { class: "page-title", text: "Plus" }),
    h("ul", { class: "links" },
      link("https://epicube.ch/compte", "Mon compte Epicube", "Pseudo, e-mail, mot de passe."),
      link("https://epicube.ch/", "Epicube Hub pour ordinateur", "Windows · macOS · Linux"),
      link("https://craft.epicube.ch/", "Epicube Craft dans le navigateur", "craft.epicube.ch"),
      link("https://github.com/Louisdelez/epicube-hub", "Code source", "Epicube Hub sur GitHub"),
      link("#/installer", "Installer sur un autre appareil", "iPhone, Android, ordinateur", "install")),
    h("section", { class: "block about" },
      h("p", { class: "muted small", text: state.updatedAt ? `Catalogue du ${new Date(state.updatedAt).toLocaleString("fr-CH")}.` : "Catalogue pas encore chargé." }),
      h("button", { class: "btn ghost small", type: "button", onclick: refreshAll }, "Actualiser"),
      h("p", { class: "muted small", text: "© 2026 Epicube" })),
  ];
}

async function refreshAll() {
  toast("Actualisation…");
  const reg = navigator.serviceWorker && await navigator.serviceWorker.getRegistration().catch(() => null);
  if (reg) await reg.update().catch(() => {});
  await loadCatalog();
  toast(state.error ? state.error : "Catalogue à jour.");
}

function viewApp(slug) {
  const back = h("a", { class: "back", href: "#/" }, icon("back"), "Store");
  if (!state.apps) return [back, loadingOrError()];
  const app = state.apps.find((a) => a.slug === slug);
  if (!app) return [back, h("p", { class: "empty-line", text: "Cette application n'est pas (ou plus) dans le catalogue." })];

  const desk = desktopPlatforms(app);
  const onMobile = app.mobile === "disponible";
  const soon = app.mobile === "bientot";
  const cell = (label, ok, note) => h("li", { class: ok ? "yes" : soon && note === "Bientôt" ? "soon" : "no" },
    h("strong", { text: label }), h("span", { text: ok ? "Oui" : note || "—" }));
  const mobileNote = soon ? "Bientôt" : "—";
  const avail = h("ul", { class: "avail" },
    cell("iPhone / iPad", onMobile, mobileNote),
    cell("Android", onMobile || (app.platforms || []).includes("android"), mobileNote),
    cell("Navigateur PC", onMobile, mobileNote),
    cell("Windows", desk.includes("windows")),
    cell("macOS", desk.includes("macos")),
    cell("Linux", desk.includes("linux")));

  const facts = h("dl", { class: "facts" },
    app.latest && [h("dt", { text: "Version" }), h("dd", { text: app.latest })],
    app.latest_at && [h("dt", { text: "Mise à jour" }), h("dd", { text: new Date(app.latest_at).toLocaleDateString("fr-CH", { day: "numeric", month: "long", year: "numeric" }) })],
    app.live && app.live.players > 0 && [h("dt", { text: "En jeu" }), h("dd", { text: `${app.live.players} joueur${app.live.players > 1 ? "s" : ""}` })],
    app.github_repo && [h("dt", { text: "Code source" }), h("dd", {}, h("a", { href: `https://github.com/${app.github_repo}`, target: "_blank", rel: "noopener", text: app.github_repo }))],
    app.web_url && [h("dt", { text: "Adresse web" }), h("dd", {}, h("a", { href: app.web_url, target: "_blank", rel: "noopener", text: app.web_url.replace(/^https:\/\//, "").replace(/\/$/, "") }))]);

  const actions = h("div", { class: "detail-actions" }, primaryAction(app, { large: true }),
    onMobile && h("button", {
      class: "btn ghost", type: "button",
      onclick: () => openSheet(`Installer ${app.name}`, installSteps(DEVICE, BROWSER, app.name,
        h("p", { class: "muted", text: `Touchez d'abord « Ouvrir » : la page de ${app.name} s'ouvre. Puis, sur cette page :` }))),
    }, icon("install"), "Installer"),
    !onMobile && desk.length && app.mobile !== "aucune" && h("a", { class: "btn ghost", href: "https://epicube.ch/", target: "_blank", rel: "noopener" }, "Jouer sur PC"),
    soon && app.web_url && h("a", { class: "btn ghost", href: app.web_url, target: "_blank", rel: "noopener" }, "Voir la page"));

  return [
    back,
    h("header", { class: "detail-head" },
      appIcon(app, "xl"),
      h("div", {}, h("h1", { text: app.name }), badge(app), livePlayers(app))),
    actions,
    app.description && h("p", { class: "detail-desc", text: app.description }),
    section("Où y jouer", null, avail),
    facts.children.length ? section("Informations", null, facts) : null,
    desk.length ? h("p", { class: "muted small", text: "Sur ordinateur, le jeu s'installe et se met à jour avec Epicube Hub." }) : null,
  ];
}

// ---------------------------------------------------------------- Feuille, message, navigation

let sheetReturn = null;
function openSheet(title, body) {
  const sheet = $("sheet");
  sheetReturn = document.activeElement;
  sheet.textContent = "";
  sheet.append(
    h("div", { class: "sheet-grip", "aria-hidden": "true" }),
    h("div", { class: "sheet-head" },
      h("h2", { id: "sheet-title", text: title }),
      h("button", { class: "btn ghost small", type: "button", onclick: closeSheet }, "Fermer")),
    body);
  sheet.hidden = false;
  $("sheet-backdrop").hidden = false;
  document.body.classList.add("locked");
  sheet.focus();
}
function closeSheet() {
  if ($("sheet").hidden) return;
  $("sheet").hidden = true;
  $("sheet-backdrop").hidden = true;
  document.body.classList.remove("locked");
  if (sheetReturn && sheetReturn.focus) sheetReturn.focus();
}

let toastTimer = 0;
function toast(text) {
  const t = $("toast");
  t.textContent = text;
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { t.hidden = true; }, 2600);
}

function parseRoute() {
  const hash = decodeURIComponent(location.hash.replace(/^#\/?/, ""));
  if (hash.startsWith("app/")) return { name: "app", slug: hash.slice(4) };
  if (hash === "recherche") return { name: "search" };
  if (hash === "installer") return { name: "install" };
  if (hash === "plus") return { name: "more" };
  return { name: "store" };
}

function render() {
  const view = $("view");
  const r = state.route;
  const content = r.name === "app" ? viewApp(r.slug)
    : r.name === "search" ? viewSearch()
    : r.name === "install" ? viewInstall()
    : r.name === "more" ? viewMore()
    : viewStore();
  view.textContent = "";
  view.append(...[content].flat(Infinity).filter(Boolean));
  const tab = r.name === "app" ? "store" : r.name;
  for (const a of document.querySelectorAll("#tabs a")) {
    if (a.dataset.tab === tab) a.setAttribute("aria-current", "page");
    else a.removeAttribute("aria-current");
  }
  const app = r.name === "app" && state.apps && state.apps.find((a) => a.slug === r.slug);
  document.title = app ? `${app.name} · Hub mobile Epicube` : "Hub mobile · Epicube";
}

window.addEventListener("hashchange", () => {
  const previous = state.route.name;
  state.route = parseRoute();
  closeSheet();
  render();
  if (previous !== state.route.name || state.route.name === "app") window.scrollTo(0, 0);
});

document.addEventListener("keydown", (e) => { if (e.key === "Escape") closeSheet(); });

document.addEventListener("DOMContentLoaded", () => {
  $("sheet-backdrop").addEventListener("click", closeSheet);
  $("install-top").addEventListener("click", install);
  document.documentElement.dataset.device = DEVICE;
  if (isInstalled()) document.documentElement.classList.add("installed");
  state.route = parseRoute();
  refreshInstall();
  render();
  loadCatalog();
  // Retour sur l'application après un moment : catalogue frais (joueurs en jeu, nouveautés).
  document.addEventListener("visibilitychange", () => { if (document.visibilityState === "visible") loadCatalog(); });
  window.addEventListener("online", loadCatalog);

  // Application installable : le service worker n'est actif que sur le nom mobile.*, où l'application
  // est servie à la racine (ailleurs, /mobile/ n'est qu'un aperçu).
  if ("serviceWorker" in navigator && location.hostname.startsWith("mobile.")) {
    navigator.serviceWorker.register("/mobile/sw.js", { scope: "/" }).catch(() => {});
  }
});
