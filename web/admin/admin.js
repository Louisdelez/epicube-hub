// Epicube — panneau d'administration. Du JavaScript simple, sans outil de build ni dépendance.
// La politique de sécurité du site interdit les scripts et styles en ligne : tout est construit ici,
// et les données venues des joueurs ne passent jamais par innerHTML.
"use strict";

// ====================================================================================
// Outils
// ====================================================================================

const $ = (id) => document.getElementById(id);
const SVGNS = "http://www.w3.org/2000/svg";

/** Crée un élément : h("div", { class: "x", onclick: f }, enfant, "texte", …). */
function h(tag, attrs, ...children) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else if (k === "class") el.className = v;
    else if (k === "text") el.textContent = v;
    else if (v === true) el.setAttribute(k, "");
    else el.setAttribute(k, v);
  }
  append(el, children);
  return el;
}
function append(el, children) {
  for (const c of children.flat(Infinity)) {
    if (c === undefined || c === null || c === false) continue;
    el.append(c instanceof Node ? c : document.createTextNode(String(c)));
  }
  return el;
}
function s(tag, attrs) {
  const el = document.createElementNS(SVGNS, tag);
  for (const [k, v] of Object.entries(attrs || {})) if (v !== undefined && v !== null) el.setAttribute(k, v);
  return el;
}

const ICONS = {
  home: "M3 10.5 10 4l7 6.5M5 9v8h10V9",
  live: "M10 10.01M6.5 13.5a5 5 0 0 1 0-7M13.5 6.5a5 5 0 0 1 0 7M4 16a8.5 8.5 0 0 1 0-12M16 4a8.5 8.5 0 0 1 0 12",
  server: "M3 4h14v5H3zM3 11h14v5H3zM6 6.5h.01M6 13.5h.01",
  games: "M6 7h8a4 4 0 0 1 0 8c-1.5 0-2-1.2-4-1.2S7.5 15 6 15A4 4 0 0 1 6 7zM7 10v2M6 11h2M13 10.5h.01M14.5 12h.01",
  download: "M10 3v10M6 9l4 4 4-4M4 16h12",
  users: "M7.5 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM2 17a5.5 5.5 0 0 1 11 0M13 3.3a3 3 0 0 1 0 5.4M15 12.2A5.5 5.5 0 0 1 18 17",
  reports: "M10 3 2 17h16zM10 8v4M10 14.5h.01",
  shield: "M10 2.5 4 5v5c0 3.5 2.5 6.4 6 7.5 3.5-1.1 6-4 6-7.5V5z",
  journal: "M5 3h10v14H5zM8 7h4M8 10h4M8 13h2",
  settings: "M10 12.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM10 2v2M10 16v2M2 10h2M16 10h2M4.3 4.3l1.4 1.4M14.3 14.3l1.4 1.4M4.3 15.7l1.4-1.4M14.3 5.7l1.4-1.4",
  logout: "M8 4H4v12h4M13 6l4 4-4 4M17 10H8",
  plus: "M10 4v12M4 10h12",
  refresh: "M16 10a6 6 0 1 1-1.8-4.3M16 3v4h-4",
  trash: "M4 6h12M8 6V4h4v2M6 6l1 11h6l1-11",
  sync: "M4 8a6 6 0 0 1 11-2M16 4v3h-3M16 12a6 6 0 0 1-11 2M4 16v-3h3",
  edit: "M4 16h3l9-9-3-3-9 9zM11.5 5.5l3 3",
  external: "M11 4h5v5M16 4l-7 7M14 12v4H4V6h4",
  close: "M5 5l10 10M15 5 5 15",
  user: "M10 10a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7zM3.5 17.5a6.5 6.5 0 0 1 13 0",
  copy: "M7 7h9v9H7zM4 13V4h9",
  upload: "M10 14V4M6 8l4-4 4 4M4 16h12",
  search: "M9 15a6 6 0 1 0 0-12 6 6 0 0 0 0 12zM14 14l4 4",
};
function icon(name) {
  const el = s("svg", { viewBox: "0 0 20 20", "aria-hidden": "true" });
  el.append(s("path", { d: ICONS[name] || "" }));
  return el;
}

// ---------- Mise en forme ----------
const nf = new Intl.NumberFormat("fr-CH");
const nf1 = new Intl.NumberFormat("fr-CH", { maximumFractionDigits: 1 });
const num = (n) => (n === null || n === undefined || Number.isNaN(n) ? "—" : nf.format(Math.round(n)));
const num1 = (n) => (n === null || n === undefined ? "—" : nf1.format(n));
/** 12 400 → « 12,4 k » : pour les axes. */
function compact(n) {
  const a = Math.abs(n);
  if (a >= 1e6) return nf1.format(n / 1e6) + " M";
  if (a >= 1e4) return nf1.format(n / 1e3) + " k";
  return nf1.format(n);
}
function bytes(n) {
  if (n === null || n === undefined) return "—";
  const u = ["o", "Ko", "Mo", "Go", "To"];
  let i = 0;
  while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
  return `${nf1.format(n)} ${u[i]}`;
}
const pct = (n) => (n === null || n === undefined ? "—" : `${nf1.format(n)} %`);
function duration(sec) {
  if (!sec && sec !== 0) return "—";
  const d = Math.floor(sec / 86400), hh = Math.floor((sec % 86400) / 3600), m = Math.floor((sec % 3600) / 60);
  if (d) return `${d} j ${hh} h`;
  if (hh) return `${hh} h ${m} min`;
  if (m) return `${m} min`;
  return `${Math.floor(sec)} s`;
}
const dateFmt = new Intl.DateTimeFormat("fr-CH", { day: "numeric", month: "short", year: "numeric" });
const dayFmt = new Intl.DateTimeFormat("fr-CH", { day: "numeric", month: "short" });
const timeFmt = new Intl.DateTimeFormat("fr-CH", { hour: "2-digit", minute: "2-digit" });
const fullFmt = new Intl.DateTimeFormat("fr-CH", { dateStyle: "medium", timeStyle: "short" });
const date = (d) => (d ? dateFmt.format(new Date(d)) : "—");
const full = (d) => (d ? fullFmt.format(new Date(d)) : "—");
function ago(d) {
  if (!d) return "jamais";
  const sec = (Date.now() - new Date(d).getTime()) / 1000;
  if (sec < 45) return "à l'instant";
  if (sec < 3600) return `il y a ${Math.round(sec / 60)} min`;
  if (sec < 86400) return `il y a ${Math.round(sec / 3600)} h`;
  if (sec < 172800) return "hier";
  if (sec < 30 * 86400) return `il y a ${Math.round(sec / 86400)} j`;
  return date(d);
}
const PLATFORMS = { windows: "Windows", macos: "macOS", linux: "Linux", android: "Android", web: "Web", autre: "Autre", "": "Inconnue" };
const EVENTS = { install: "Installation", update: "Mise à jour", uninstall: "Désinstallation", launch: "Lancement", download: "Téléchargement", mod: "Mod téléchargé" };
const plural = (n, one, many) => `${num(n)} ${n > 1 ? many : one}`;

// ====================================================================================
// Session et API
// ====================================================================================

const STORE = "epicube_admin";
const session = {
  get() { try { return JSON.parse(localStorage.getItem(STORE)); } catch { return null; } },
  set(v) { localStorage.setItem(STORE, JSON.stringify(v)); },
  clear() { localStorage.removeItem(STORE); },
};
let renewing = null;
async function renew() {
  const cur = session.get();
  if (!cur || cur.kind !== "account" || !cur.refresh_token) return false;
  renewing ||= (async () => {
    const res = await fetch("/api/auth/refresh", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ refresh_token: cur.refresh_token }) });
    if (!res.ok) return false;
    const r = await res.json();
    session.set({ kind: "account", token: r.token, refresh_token: r.refresh_token || cur.refresh_token, expires_at: r.expires_at });
    return true;
  })().finally(() => { setTimeout(() => { renewing = null; }, 0); });
  return renewing;
}

class ApiError extends Error {
  constructor(message, status) { super(message); this.status = status; }
}

/** Appelle l'API d'administration ; renouvelle la session au besoin. */
async function api(path, { method = "GET", body, form, retry = true } = {}) {
  const cur = session.get();
  if (!cur) throw new ApiError("Session terminée.", 401);
  if (cur.kind === "account" && cur.expires_at && cur.expires_at * 1000 < Date.now() + 60000 && retry) await renew();
  const auth = session.get();
  const headers = {};
  if (auth.kind === "token") headers["x-admin-token"] = auth.token;
  else headers.Authorization = `Bearer ${auth.token}`;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  let res;
  try {
    res = await fetch(path.startsWith("/") ? path : `/api/admin/${path}`, {
      method, headers, body: form || (body === undefined ? undefined : JSON.stringify(body)),
    });
  } catch {
    throw new ApiError("Serveur injoignable. Vérifiez la connexion.", 0);
  }
  if (res.status === 401 && retry && auth.kind === "account" && await renew()) return api(path, { method, body, form, retry: false });
  const data = await res.json().catch(() => null);
  if (res.status === 401 || (res.status === 403 && path === "me")) {
    signOut(data && data.error);
    throw new ApiError((data && data.error) || "Session terminée.", res.status);
  }
  if (!res.ok) throw new ApiError((data && data.error) || `Le serveur a répondu ${res.status}.`, res.status);
  return data;
}

// ====================================================================================
// Interface commune : notifications, fenêtres, tiroir, info-bulles
// ====================================================================================

function toast(text, kind = "ok") {
  const el = h("div", { class: `toast ${kind === "error" ? "error" : ""}` },
    h("span", { class: `dot ${kind === "error" ? "bad" : "good"}` }), h("span", { text }));
  $("toasts").append(el);
  setTimeout(() => el.remove(), kind === "error" ? 6000 : 3200);
}
function fail(e) { toast(e.message || String(e), "error"); }

/** Ouvre une fenêtre ; `build(close)` renvoie son contenu (un <form>). Résout à la fermeture. */
function modal(build, { wide = false } = {}) {
  const dlg = $("modal");
  dlg.className = `modal ${wide ? "wide" : ""}`;
  dlg.textContent = "";
  return new Promise((resolve) => {
    const close = (v) => { dlg.close(); resolve(v); };
    dlg.append(build(close));
    dlg.onclose = () => resolve(undefined);
    dlg.onclick = (e) => { if (e.target === dlg) close(undefined); };
    dlg.showModal();
    const first = dlg.querySelector("input, textarea, select");
    if (first) first.focus();
  });
}

/** Demande une confirmation. `typed` : le texte à recopier pour les actions graves. */
function confirmAction({ title, text, action = "Confirmer", danger = false, typed }) {
  return modal((close) => {
    const input = typed ? h("input", { placeholder: typed, autocomplete: "off" }) : null;
    const go = h("button", { class: `btn ${danger ? "danger" : "primary"}`, type: "submit", disabled: Boolean(typed) }, action);
    if (input) input.addEventListener("input", () => { go.disabled = input.value.trim() !== typed; });
    return h("form", { onsubmit: (e) => { e.preventDefault(); close(true); } },
      h("h2", { text: title }),
      h("p", { class: "lead", text }),
      input && h("label", { class: "field" }, h("span", { text: `Tapez « ${typed} » pour confirmer` }), input),
      h("div", { class: "row end" }, h("button", { class: "btn ghost", type: "button", onclick: () => close(false) }, "Annuler"), go));
  });
}

/** Fenêtre de formulaire : `fields` = [{ name, label, value, type, hint, options, required }]. */
function formModal({ title, lead, fields, action = "Enregistrer", submit, wide }) {
  return modal((close) => {
    const err = h("p", { class: "form-error", hidden: true });
    const btn = h("button", { class: "btn primary", type: "submit" }, action);
    const inputs = {};
    const form = h("form", {
      onsubmit: async (e) => {
        e.preventDefault();
        const values = {};
        for (const [k, el] of Object.entries(inputs)) values[k] = el.type === "checkbox" ? el.checked : el.type === "file" ? el.files[0] : el.value;
        btn.disabled = true; err.hidden = true;
        try { const r = await submit(values, btn); close(r === undefined ? true : r); }
        catch (x) { err.textContent = x.message; err.hidden = false; btn.disabled = false; }
      },
    }, h("h2", { text: title }), lead && h("p", { class: "lead", text: lead }));
    for (const f of fields) {
      let el;
      if (f.type === "textarea") el = h("textarea", { name: f.name, placeholder: f.placeholder || "" });
      else if (f.options) el = h("select", { name: f.name }, f.options.map(([v, l]) => h("option", { value: v, text: l })));
      else el = h("input", { name: f.name, type: f.type || "text", placeholder: f.placeholder || "", required: f.required, autocomplete: "off" });
      if (f.value !== undefined && f.type !== "file") el.value = f.value;
      inputs[f.name] = el;
      form.append(h("label", { class: "field" }, h("span", { text: f.label }), el, f.hint && h("small", { text: f.hint })));
    }
    form.append(err, h("div", { class: "row end" }, h("button", { class: "btn ghost", type: "button", onclick: () => close(false) }, "Annuler"), btn));
    return form;
  }, { wide });
}

const drawer = {
  open(content) {
    const d = $("drawer");
    d.textContent = "";
    d.append(content);
    d.hidden = false;
    $("drawer-backdrop").hidden = false;
    d.focus();
  },
  close() { $("drawer").hidden = true; $("drawer-backdrop").hidden = true; },
  get isOpen() { return !$("drawer").hidden; },
};

const tip = {
  show(x, y, content) {
    const t = $("tooltip");
    t.textContent = "";
    t.append(content);
    t.hidden = false;
    const r = t.getBoundingClientRect();
    let left = x + 16, top = y + 14;
    if (left + r.width > innerWidth - 8) left = x - r.width - 16;
    if (top + r.height > innerHeight - 8) top = y - r.height - 14;
    t.style.left = `${Math.max(8, left)}px`;
    t.style.top = `${Math.max(8, top)}px`;
  },
  hide() { $("tooltip").hidden = true; },
};

// ====================================================================================
// Composants
// ====================================================================================

function card(title, body, { sub, actions, flush = false, cls = "" } = {}) {
  return h("section", { class: `card ${cls}` },
    title !== null && h("header", { class: "card-head" },
      h("h2", {}, title, sub && h("span", { class: "sub", text: sub })),
      actions && h("div", { class: "row" }, actions)),
    h("div", { class: `card-body ${flush ? "flush" : ""}` }, body));
}

function kpi(label, value, foot, { href, unit } = {}) {
  const v = href ? h("a", { class: "value num", href }, value, unit && h("small", { text: unit })) : h("div", { class: "value num" }, value, unit && h("small", { text: unit }));
  return h("div", { class: "kpi" }, h("div", { class: "label" }, label), v, foot && h("div", { class: "foot" }, foot));
}

function badge(text, kind = "") { return h("span", { class: `badge ${kind}` }, text); }
function statusBadge(ok, yes = "En ligne", no = "Hors service") {
  if (ok === null || ok === undefined) return badge("En attente");
  return ok ? badge([h("span", { class: "dot good" }), yes], "good") : badge([h("span", { class: "dot bad" }), no], "bad");
}
function avatar(name, on) { return h("span", { class: `avatar ${on ? "on" : ""}`, "aria-hidden": "true", text: (name || "?").charAt(0).toUpperCase() }); }
function empty(text) { return h("div", { class: "empty", text }); }

function meter(label, value, max, text) {
  const ratio = max ? Math.min(1, value / max) : 0;
  const bar = h("i", { class: ratio > .9 ? "bad" : ratio > .75 ? "warn" : "" });
  bar.style.width = `${(ratio * 100).toFixed(1)}%`;
  return h("div", { class: "meter" }, h("div", { class: "meter-top" }, h("span", { text: label }), h("span", { class: "num", text })), h("div", { class: "bar" }, bar));
}

/** Barres horizontales : [{ label, value, text }]. */
function hbars(rows) {
  if (!rows.length) return empty("Rien pour l'instant.");
  const max = Math.max(1, ...rows.map((r) => r.value));
  return h("div", { class: "hbars" }, rows.map((r) => {
    const i = h("i");
    i.style.width = `${(r.value / max * 100).toFixed(1)}%`;
    return h("div", { class: "hbar" }, h("span", { class: "ellipsis", text: r.label }), h("div", { class: "bar" }, i), h("span", { class: "right num", text: r.text ?? num(r.value) }));
  }));
}

/** Tableau : cols = [{ label, cell: (row) => nœud ou texte, right }]. */
function table(cols, rows, { onrow, emptyText = "Rien à afficher." } = {}) {
  if (!rows.length) return empty(emptyText);
  return h("div", { class: "table-wrap" }, h("table", {},
    h("thead", {}, h("tr", {}, cols.map((c) => h("th", { class: `${c.right ? "right" : ""} ${c.cls || ""}` }, c.label)))),
    h("tbody", {}, rows.map((r) => h("tr", {
      class: onrow ? "clickable" : "",
      onclick: onrow ? (e) => { if (!e.target.closest("button, a")) onrow(r); } : undefined,
    }, cols.map((c) => h("td", { class: `${c.right ? "right num" : ""} ${c.cls || ""}` }, c.cell(r))))))));
}

function seg(options, current, onpick) {
  return h("div", { class: "seg", role: "group" }, options.map(([v, l]) =>
    h("button", { type: "button", "aria-pressed": String(v === current), onclick: () => onpick(v) }, l)));
}

function tabs(list, current, onpick) {
  return h("div", { class: "tabs", role: "tablist" }, list.map(([v, l, n]) =>
    h("button", { type: "button", role: "tab", "aria-selected": String(v === current), onclick: () => onpick(v) },
      l, n !== undefined && h("span", { class: "count", text: num(n) }))));
}

// ---------- Graphiques ----------
const COLORS = ["var(--s1)", "var(--s2)", "var(--s3)", "var(--s4)"];

/** Un maximum « rond » pour l'axe vertical. */
function niceMax(v) {
  if (v <= 0) return 1;
  const p = 10 ** Math.floor(Math.log10(v));
  const n = v / p;
  return (n <= 1 ? 1 : n <= 2 ? 2 : n <= 2.5 ? 2.5 : n <= 5 ? 5 : 10) * p;
}

/**
 * Courbes sur un seul axe, avec réticule et info-bulle au survol.
 * labels : textes de l'axe horizontal (et de l'info-bulle) ; series : [{ name, values, color }].
 */
function lineChart({ labels, tipLabels, series, height = 220, yFmt = compact, tipFmt = num, area = false, yMax }) {
  const wrap = h("div", { class: "chart" });
  const hidden = new Set();
  if (series.length > 1) {
    wrap.append(h("div", { class: "legend" }, series.map((sr, i) => {
      const b = h("button", { type: "button", "aria-pressed": "true" }, h("i"), sr.name);
      b.querySelector("i").style.background = sr.color || COLORS[i];
      b.addEventListener("click", () => {
        if (hidden.has(i)) hidden.delete(i); else if (hidden.size < series.length - 1) hidden.add(i);
        b.setAttribute("aria-pressed", String(!hidden.has(i)));
        draw();
      });
      return b;
    })));
  }
  const holder = h("div");
  wrap.append(holder);
  const M = { l: 46, r: 10, t: 10, b: 26 };
  let width = 0;
  function draw() {
    if (!width) return;
    holder.textContent = "";
    const svg = s("svg", { viewBox: `0 0 ${width} ${height}`, height, role: "img" });
    const W = width - M.l - M.r, H = height - M.t - M.b, n = labels.length;
    const shown = series.map((sr, i) => ({ ...sr, i, color: sr.color || COLORS[i] })).filter((sr) => !hidden.has(sr.i));
    const max = yMax ?? niceMax(Math.max(0, ...shown.flatMap((sr) => sr.values.filter((v) => v !== null))));
    const x = (i) => M.l + (n <= 1 ? W / 2 : (i / (n - 1)) * W);
    const y = (v) => M.t + H - (v / max) * H;
    for (let k = 0; k <= 4; k++) {
      const v = (max / 4) * k, yy = y(v);
      svg.append(s("line", { class: k ? "gridline" : "baseline", x1: M.l, x2: M.l + W, y1: yy, y2: yy }));
      const t = s("text", { class: "tick", x: M.l - 8, y: yy + 4, "text-anchor": "end" });
      t.textContent = yFmt(v);
      svg.append(t);
    }
    const every = Math.max(1, Math.ceil(n / Math.max(2, Math.floor(W / 84))));
    for (let i = 0; i < n; i += every) {
      const t = s("text", { class: "tick", x: x(i), y: height - 6, "text-anchor": i === 0 ? "start" : "middle" });
      t.textContent = labels[i];
      svg.append(t);
    }
    for (const sr of shown) {
      let d = "", started = false;
      sr.values.forEach((v, i) => {
        if (v === null || v === undefined) { started = false; return; }
        d += `${started ? "L" : "M"}${x(i).toFixed(1)},${y(v).toFixed(1)}`;
        started = true;
      });
      if (area && shown.length === 1 && d) {
        const a = s("path", { class: "area", d: `${d}L${x(n - 1)},${y(0)}L${x(0)},${y(0)}Z` });
        a.style.fill = sr.color;
        svg.append(a);
      }
      const p = s("path", { class: "line", d });
      p.style.stroke = sr.color;
      svg.append(p);
    }
    const cross = s("line", { class: "cross", y1: M.t, y2: M.t + H, visibility: "hidden" });
    svg.append(cross);
    const markers = shown.map((sr) => {
      const c = s("circle", { class: "marker", r: 4.5, visibility: "hidden" });
      c.style.fill = sr.color;
      svg.append(c);
      return c;
    });
    const hit = s("rect", { class: "hit", x: M.l - 6, y: 0, width: W + 12, height });
    hit.addEventListener("mousemove", (e) => {
      const box = svg.getBoundingClientRect();
      const px = ((e.clientX - box.left) / box.width) * width;
      const i = Math.max(0, Math.min(n - 1, Math.round(((px - M.l) / W) * (n - 1))));
      cross.setAttribute("x1", x(i)); cross.setAttribute("x2", x(i)); cross.setAttribute("visibility", "visible");
      shown.forEach((sr, k) => {
        const v = sr.values[i];
        markers[k].setAttribute("visibility", v === null || v === undefined ? "hidden" : "visible");
        if (v !== null && v !== undefined) { markers[k].setAttribute("cx", x(i)); markers[k].setAttribute("cy", y(v)); }
      });
      tip.show(e.clientX, e.clientY, h("div", {},
        h("div", { class: "t-head", text: (tipLabels || labels)[i] }),
        shown.map((sr) => {
          const dot = h("i"); dot.style.background = sr.color;
          return h("div", { class: "t-row" }, h("span", {}, dot, sr.name), h("b", { class: "num", text: tipFmt(sr.values[i]) }));
        })));
    });
    hit.addEventListener("mouseleave", () => {
      cross.setAttribute("visibility", "hidden");
      markers.forEach((m) => m.setAttribute("visibility", "hidden"));
      tip.hide();
    });
    svg.append(hit);
    holder.append(svg);
  }
  new ResizeObserver(([e]) => {
    const w = Math.round(e.contentRect.width);
    if (w && w !== width) { width = w; draw(); }
  }).observe(holder);
  return wrap;
}

/** Libellés des jours d'une série quotidienne. */
const dayLabels = (days) => days.map((d) => dayFmt.format(new Date(`${d.day}T12:00:00`)));
const dayTips = (days) => days.map((d) => new Intl.DateTimeFormat("fr-CH", { weekday: "long", day: "numeric", month: "long" }).format(new Date(`${d.day}T12:00:00`)));

// ====================================================================================
// Navigation
// ====================================================================================

const NAV = [
  ["Pilotage", [["", "Vue d'ensemble", "home"], ["direct", "En direct", "live"], ["serveur", "Serveur", "server"]]],
  ["Contenu", [["jeux", "Jeux", "games"], ["telechargements", "Téléchargements", "download"]]],
  ["Communauté", [["joueurs", "Joueurs", "users"], ["rapports", "Rapports", "reports"], ["moderation", "Modération", "shield"]]],
  ["Système", [["journal", "Journal", "journal"], ["reglages", "Réglages", "settings"]]],
];
const TITLES = Object.fromEntries(NAV.flatMap(([, items]) => items.map(([k, l]) => [k, l])));
const counts = { online: null, reports: null };

function renderNav(current) {
  const nav = $("nav");
  nav.textContent = "";
  for (const [group, items] of NAV) {
    nav.append(h("h2", { text: group }));
    for (const [key, label, ic] of items) {
      const extra = key === "rapports" && counts.reports ? h("span", { class: "count alert", text: num(counts.reports) })
        : key === "direct" && counts.online !== null ? h("span", { class: "count", text: num(counts.online) }) : null;
      nav.append(h("a", { href: `#/${key}`, "aria-current": key === current ? "page" : null, onclick: () => $("sidebar").classList.remove("open") }, icon(ic), label, extra));
    }
  }
}

let me = null;
function renderMe() {
  const box = $("me");
  box.textContent = "";
  if (!me) return;
  box.append(avatar(me.name), h("div", { class: "who" }, h("b", { text: me.token ? "Jeton d'administration" : me.name }), h("small", { text: me.token ? "Accès par jeton" : me.email || "Administrateur" })),
    h("button", { class: "icon-btn", type: "button", title: "Se déconnecter", "aria-label": "Se déconnecter", onclick: () => signOut() }, icon("logout")));
}

/** Route courante : « #/jeux/epicube-craft » → ["jeux", "epicube-craft"]. */
function route() {
  const [path, query] = location.hash.replace(/^#\/?/, "").split("?");
  return { parts: path.split("/").filter(Boolean).map(decodeURIComponent), query: new URLSearchParams(query || "") };
}

let current = { key: null, timer: null, seq: 0, refresh: null };
let lastUpdate = 0;

function setCrumbs(...items) {
  const c = $("crumbs");
  c.textContent = "";
  items.forEach((it, i) => {
    if (i) c.append(h("span", { class: "sep", text: "/" }));
    c.append(Array.isArray(it) ? h("a", { href: it[1], text: it[0] }) : h("span", { class: "ellipsis", text: it }));
  });
}
function setActions(...nodes) { const a = $("top-actions"); a.textContent = ""; append(a, nodes); }

async function navigate() {
  const { parts, query } = route();
  const key = parts[0] || "";
  const page = PAGES[key] || PAGES[""];
  clearInterval(current.timer);
  const seq = ++current.seq;
  current = { key, timer: null, seq, refresh: null };
  renderNav(key);
  tip.hide();
  setCrumbs(TITLES[key] || "Vue d'ensemble");
  setActions();
  const root = $("page");
  root.textContent = "";
  root.append(h("div", { class: "kpis" }, [1, 2, 3, 4].map(() => h("div", { class: "kpi skeleton block" }))), h("div", { class: "skeleton tall" }));
  const run = async (silent) => {
    try {
      const view = await page({ parts, query, silent });
      if (seq !== current.seq) return;
      const y = scrollY;
      root.textContent = "";
      root.append(view);
      if (silent) scrollTo(0, y);
      lastUpdate = Date.now();
      freshness();
    } catch (e) {
      if (seq !== current.seq || e.status === 401) return;
      if (silent) { $("fresh").classList.add("stale"); return; }
      root.textContent = "";
      root.append(card(null, h("div", { class: "empty" }, h("p", { text: e.message }), h("p", {}, h("button", { class: "btn small", style: null, onclick: () => run(false) }, "Réessayer")))));
    }
  };
  current.refresh = () => run(true);
  await run(false);
  if (page.every && seq === current.seq) current.timer = setInterval(() => { if (!document.hidden && !drawer.isOpen && !$("modal").open) run(true); }, page.every * 1000);
  if (!query.has("keep")) root.focus({ preventScroll: true });
}

/** Rafraîchit la page en cours, sans tout effacer. */
const reload = () => current.refresh && current.refresh();

function freshness() {
  const f = $("fresh");
  if (!lastUpdate) { f.textContent = ""; return; }
  const sec = Math.round((Date.now() - lastUpdate) / 1000);
  f.textContent = sec < 5 ? "À jour" : `Mis à jour il y a ${duration(sec)}`;
  f.classList.toggle("stale", sec > 120);
}

/** Les compteurs de la barre latérale : en ligne, rapports ouverts. */
async function refreshCounts() {
  try {
    const o = await api("overview");
    counts.online = o.online.now;
    counts.reports = o.open_reports;
    renderNav(current.key);
  } catch { /* sans importance */ }
}

// ====================================================================================
// Pages
// ====================================================================================

const PAGES = {};

// ---------- Vue d'ensemble ----------
PAGES[""] = async () => {
  const [o, g] = await Promise.all([api("overview"), api("games")]);
  counts.online = o.online.now; counts.reports = o.open_reports; renderNav("");
  setActions(h("button", { class: "btn small ghost", onclick: reload }, icon("refresh"), "Actualiser"));
  const delta = o.users.new_7d - o.users.prev_7d;
  const m = o.machine;
  const memRatio = m.mem_total ? (m.mem_used / m.mem_total) * 100 : 0;
  const diskUsed = m.disk_total - m.disk_free;
  return h("div", {},
    h("div", { class: "kpis" },
      kpi("En ligne", num(o.online.now), `${num(o.online.in_game)} en jeu · pic 24 h : ${num(o.online.peak_24h)}`, { href: "#/direct" }),
      kpi("Joueurs inscrits", num(o.users.total), h("span", {}, h("span", { class: delta >= 0 ? "delta-up" : "delta-down", text: `+${num(o.users.new_7d)}` }), " sur 7 jours"), { href: "#/joueurs" }),
      kpi("Joueurs actifs", num(o.active.day), `aujourd'hui · 7 j : ${num(o.active.week)} · 30 j : ${num(o.active.month)}`),
      kpi("Téléchargements", num(o.downloads.total), `Hub ${num(o.downloads.hub)} · jeux ${num(o.downloads.games)}`, { href: "#/telechargements" }),
      kpi("Installations", num(Math.max(0, o.installs.active)), `+${num(o.installs.last_30d)} sur 30 jours`),
      kpi("Parties en cours", num(o.servers.count), plural(o.servers.players, "joueur", "joueurs"), { href: "#/direct" }),
      kpi("Rapports ouverts", num(o.open_reports), o.open_reports ? "à traiter" : "rien à traiter", { href: "#/rapports" })),
    h("div", { class: "grid split section" },
      card("Activité", lineChart({
        labels: dayLabels(o.days), tipLabels: dayTips(o.days), height: 260,
        series: [
          { name: "Joueurs actifs", values: o.days.map((d) => d.active) },
          { name: "Inscriptions", values: o.days.map((d) => d.signups) },
          { name: "Installations", values: o.days.map((d) => d.installs) },
          { name: "Lancements", values: o.days.map((d) => d.launches) },
        ],
      }), { sub: "30 derniers jours" }),
      h("div", { class: "grid" },
        card("Serveur", h("div", {},
          meter("Processeur", m.cpu, 100, pct(m.cpu)),
          meter("Mémoire", m.mem_used, m.mem_total, `${bytes(m.mem_used)} / ${bytes(m.mem_total)}`),
          meter("Disque", diskUsed, m.disk_total, `${bytes(diskUsed)} / ${bytes(m.disk_total)}`),
          h("p", { class: "muted section", text: `Charge ${m.load.map(num1).join(" · ")} — mémoire ${pct(memRatio)}` })),
          { actions: h("a", { class: "btn small ghost", href: "#/serveur" }, "Détails") }),
        card("Services", servicesList(o.services), { flush: true }))),
    card("Jeux", gamesTable(g.items, true), { flush: true, cls: "section", actions: h("a", { class: "btn small ghost", href: "#/jeux" }, "Tout voir") }));
};
PAGES[""].every = 30;

function servicesList(services) {
  if (!services.length) return empty("Aucun service surveillé.");
  return h("ul", { class: "list" }, services.map((sv) => h("li", {},
    h("span", { class: `dot ${sv.ok === null ? "" : sv.ok ? "good" : "bad"}` }),
    h("div", { class: "grow" }, h("div", { class: "ellipsis", text: sv.name }), h("div", { class: "sub ellipsis", text: sv.ok === null ? "Vérification en cours…" : sv.ok ? (sv.latency_ms !== null ? `${num(sv.latency_ms)} ms` : sv.detail) : sv.detail || "Hors service" })),
    h("span", { class: "muted num", text: sv.uptime !== null ? pct(sv.uptime) : "" }))));
}

function gamesTable(items, compactView = false) {
  const cols = [
    { label: "Jeu", cell: (g) => h("div", {}, h("b", { text: g.name }), h("span", { class: "sub", text: g.slug })) },
    { label: "Version", cell: (g) => h("div", {}, g.latest || "—", h("span", { class: "sub", text: g.latest_at ? ago(g.latest_at) : "aucune" })) },
    !compactView && { label: "Plateformes", cls: "hide-sm", cell: (g) => h("div", { class: "chips" }, g.platforms.length ? g.platforms.map((p) => badge(PLATFORMS[p] || p)) : "—") },
    { label: "En ligne", right: true, cell: (g) => num(g.live.players + g.live.in_game ? Math.max(g.live.players, g.live.in_game) : 0) },
    !compactView && { label: "Possesseurs", right: true, cell: (g) => num(g.owners) },
    { label: "Installés", right: true, cell: (g) => num(Math.max(0, g.installs - g.uninstalls)) },
    { label: "Lancements 7 j", right: true, cell: (g) => num(g.launches_7d) },
    { label: "Téléchargements", right: true, cell: (g) => num(g.github_downloads ?? g.downloads) },
    !compactView && { label: "GitHub", cell: (g) => !g.github_repo ? h("span", { class: "faint", text: "—" }) : g.github_error ? badge("Erreur", "bad") : badge("Synchronisé", "good") },
    !compactView && { label: "Rapports", right: true, cell: (g) => g.open_reports ? badge(num(g.open_reports), "warn") : h("span", { class: "faint", text: "0" }) },
  ].filter(Boolean);
  return table(cols, items, { onrow: (g) => { location.hash = `#/jeux/${encodeURIComponent(g.slug)}`; }, emptyText: "Aucun jeu publié." });
}

// ---------- En direct ----------
const liveView = { tab: "parties" };
PAGES.direct = async () => {
  const [l, m] = await Promise.all([api("live"), api("metrics?range=24h")]);
  const inGame = l.online.filter((p) => p.place === "game").length;
  const players = l.servers.reduce((a, s2) => a + s2.players, 0);
  counts.online = l.online.length; renderNav("direct");
  const labels = m.points.map((p) => timeFmt.format(new Date(p.t)));
  const body = liveView.tab === "parties" ? serversTable(l.servers) : onlineList(l.online);
  return h("div", {},
    h("div", { class: "kpis" },
      kpi("En ligne", num(l.online.length), "dans le Hub ou un jeu"),
      kpi("En jeu", num(inGame), "en ce moment"),
      kpi("Parties", num(l.servers.length), `${num(l.servers.filter((x) => x.private).length)} privées`),
      kpi("Joueurs en partie", num(players), "toutes parties confondues"),
      kpi("Relais", num(l.relay.rooms), l.relay.public ? `salles · ${l.relay.public}` : "désactivé")),
    card("Fréquentation", m.points.length ? lineChart({
      labels, tipLabels: m.points.map((p) => full(p.t)), height: 200,
      series: [
        { name: "En ligne", values: m.points.map((p) => p.online) },
        { name: "En jeu", values: m.points.map((p) => p.in_game) },
        { name: "Joueurs en partie", values: m.points.map((p) => p.server_players) },
      ],
    }) : empty("Les mesures commencent : revenez dans quelques minutes."), { sub: "24 dernières heures", cls: "section" }),
    tabs([["parties", "Parties", l.servers.length], ["joueurs", "Joueurs en ligne", l.online.length]], liveView.tab, (t) => { liveView.tab = t; reload(); }),
    card(null, body, { flush: true }));
};
PAGES.direct.every = 10;

function serversTable(list) {
  return table([
    { label: "Partie", cell: (x) => h("div", {}, h("b", { text: x.name }), h("span", { class: "sub", text: x.host_name ? `hébergée par ${x.host_name}` : x.address })) },
    { label: "Jeu", cell: (x) => x.game },
    { label: "Mode", cls: "hide-sm", cell: (x) => x.mode },
    { label: "Joueurs", right: true, cell: (x) => `${num(x.players)} / ${num(x.max_players)}` },
    { label: "Accès", cell: (x) => x.private ? badge("Privée") : badge("Publique", "solid") },
    { label: "Connexion", cell: (x) => x.relayed ? badge("Relais", "solid") : x.reachable ? badge("Directe", "good") : badge("Injoignable", "bad") },
    { label: "Version", cls: "hide-sm", cell: (x) => h("span", { class: "muted", text: x.version || `protocole ${x.protocol}` }) },
    { label: "", right: true, cell: (x) => h("button", {
      class: "btn small ghost", title: "Retirer de l'annuaire",
      onclick: async () => {
        if (!await confirmAction({ title: "Retirer cette partie ?", text: `« ${x.name} » disparaîtra de la liste des parties. Si le serveur tourne encore, il se réannoncera de lui-même.`, action: "Retirer", danger: true })) return;
        try { await api(`live/servers/${encodeURIComponent(x.id)}`, { method: "DELETE" }); toast("Partie retirée."); reload(); } catch (e) { fail(e); }
      },
    }, "Retirer") },
  ], list, { emptyText: "Aucune partie en cours." });
}

function onlineList(list) {
  if (!list.length) return empty("Personne n'est en ligne.");
  return h("ul", { class: "list" }, list.map((p) => h("li", { class: "clickable" },
    avatar(p.username, true),
    h("div", { class: "grow" }, h("button", { class: "link-btn", onclick: () => openUser(p.id), text: p.username || "Compte inconnu" }),
      h("div", { class: "sub", text: p.place === "game" ? (p.label ? `En jeu : ${p.label}` : "En jeu") : "Dans Epicube Hub" })),
    badge(p.place === "game" ? "En jeu" : "Hub", p.place === "game" ? "good" : ""),
    h("span", { class: "faint num", text: `${p.seen_s} s` }))));
}

// ---------- Serveur ----------
const serverView = { range: "24h" };
PAGES.serveur = async () => {
  const [sys, m] = await Promise.all([api("system"), api(`metrics?range=${serverView.range}`)]);
  const mc = sys.machine;
  setActions(seg([["1h", "1 h"], ["24h", "24 h"], ["7d", "7 j"], ["30d", "30 j"], ["90d", "90 j"]], serverView.range, (r) => { serverView.range = r; reload(); }));
  const pts = m.points;
  const short = serverView.range === "1h" || serverView.range === "24h";
  const labels = pts.map((p) => short ? timeFmt.format(new Date(p.t)) : dayFmt.format(new Date(p.t)));
  const tipLabels = pts.map((p) => full(p.t));
  const per = m.bucket_s >= 86400 ? "par jour" : m.bucket_s >= 3600 ? `par ${m.bucket_s / 3600} h` : m.bucket_s >= 600 ? "par 10 min" : "par minute";
  const small = (title, values, fmt, opts = {}) => {
    const last = [...values].reverse().find((v) => v !== null && v !== undefined);
    return h("div", {},
      h("div", { class: "chart-title" }, h("b", { text: title }), h("span", { class: "num", text: last === undefined ? "—" : fmt(last) })),
      lineChart({ labels, tipLabels, height: 150, area: true, series: [{ name: title, values, color: opts.color }], yFmt: opts.yFmt || compact, tipFmt: fmt, yMax: opts.yMax }));
  };
  const diskUsed = mc.disk_total - mc.disk_free;
  const st = sys.storage;
  return h("div", {},
    h("div", { class: "kpis" },
      kpi("Processeur", num1(mc.cpu), `${mc.cores} cœurs · pic 24 h ${pct(sys.cpu_peak_24h)}`, { unit: "%" }),
      kpi("Mémoire", bytes(mc.mem_used), `sur ${bytes(mc.mem_total)} · ${pct(mc.mem_total ? mc.mem_used / mc.mem_total * 100 : 0)}`),
      kpi("Disque", bytes(diskUsed), `libre : ${bytes(mc.disk_free)} sur ${bytes(mc.disk_total)}`),
      kpi("Charge", num1(mc.load[0]), `5 min : ${num1(mc.load[1])} · 15 min : ${num1(mc.load[2])}`),
      kpi("Requêtes 24 h", num(sys.requests_24h), `${num(sys.requests_total)} depuis le démarrage`),
      kpi("Serveur Hub", duration(mc.process_uptime_s), `démarré le ${full(sys.started_at)}`)),
    card("Courbes", pts.length ? h("div", { class: "multiples" },
      small("Processeur", pts.map((p) => p.cpu), pct, { yMax: 100, yFmt: (v) => `${Math.round(v)} %` }),
      small("Mémoire utilisée", pts.map((p) => p.mem), bytes, { yFmt: (v) => bytes(v).replace(",0", "") }),
      small(`Requêtes ${per}`, pts.map((p) => p.requests), num),
      small("Temps de réponse moyen", pts.map((p) => p.latency), (v) => `${num1(v)} ms`, { yFmt: (v) => `${compact(v)} ms` }),
      small(`Erreurs serveur ${per}`, pts.map((p) => p.errors), num, { color: "var(--s2)" }),
      small("Joueurs en ligne", pts.map((p) => p.online), num)) : empty("Les mesures commencent : revenez dans quelques minutes."),
    { flush: true, cls: "section", sub: `moyennes ${per}` }),
    card("Services", table([
      { label: "Service", cell: (x) => h("b", { text: x.name }) },
      { label: "Cible", cls: "hide-sm", cell: (x) => h("span", { class: "muted ellipsis", text: x.target }) },
      { label: "État", cell: (x) => statusBadge(x.ok, "Opérationnel", "En panne") },
      { label: "Réponse", right: true, cell: (x) => x.latency_ms !== null ? `${num(x.latency_ms)} ms` : h("span", { class: "faint", text: x.detail || "—" }) },
      { label: "Disponibilité 24 h", right: true, cell: (x) => x.uptime !== null ? pct(x.uptime) : "—" },
      { label: "Depuis", right: true, cls: "hide-sm", cell: (x) => x.since ? ago(x.since).replace("il y a ", "") : "—" },
    ], sys.services), { flush: true, cls: "section" }),
    h("div", { class: "grid cols-3 section" },
      card("Base de données", h("div", {},
        h("dl", { class: "kv" },
          h("dt", { text: "Taille" }), h("dd", { text: bytes(sys.database.size) }),
          h("dt", { text: "Réponse" }), h("dd", { text: `${num1(sys.database.latency_ms)} ms` }),
          h("dt", { text: "Connexions" }), h("dd", { text: `${sys.database.pool.size} ouvertes · ${sys.database.pool.idle} libres` }),
          h("dt", { text: "PostgreSQL" }), h("dd", { text: sys.database.version || "—" })),
        h("div", { class: "section" }, hbars(sys.database.tables.slice(0, 8).map((t) => ({ label: t.name, value: t.bytes, text: bytes(t.bytes) })))))),
      card("Stockage", hbars([
        { label: "Jeux", value: st.games, text: bytes(st.games) },
        { label: "Application", value: st.hub, text: bytes(st.hub) },
        { label: "Mods", value: st.mods, text: bytes(st.mods) },
        { label: "Skins", value: st.skins, text: bytes(st.skins) },
      ]), { sub: "hébergé ici (hors GitHub)" }),
      card("Machine", h("dl", { class: "kv" },
        h("dt", { text: "Nom" }), h("dd", { text: mc.host || "—" }),
        h("dt", { text: "Système" }), h("dd", { text: mc.os || "—" }),
        h("dt", { text: "Noyau" }), h("dd", { text: mc.kernel || "—" }),
        h("dt", { text: "Allumée depuis" }), h("dd", { text: duration(mc.uptime_s) }),
        h("dt", { text: "Serveur Hub" }), h("dd", { text: `${bytes(mc.process_mem)} · ${pct(mc.process_cpu)} CPU` }),
        mc.container_mem_limit && [h("dt", { text: "Limite conteneur" }), h("dd", { text: bytes(mc.container_mem_limit) })],
        h("dt", { text: "Swap" }), h("dd", { text: `${bytes(mc.swap_used)} / ${bytes(mc.swap_total)}` }),
        h("dt", { text: "Relais" }), h("dd", { text: sys.relay.public || "désactivé" }),
        h("dt", { text: "GitHub" }), h("dd", { text: `${sys.github_sync.hub_repo || "—"}${sys.github_sync.token ? " · jeton configuré" : ""}` })))));
};
PAGES.serveur.every = 30;

// ---------- Jeux ----------
PAGES.jeux = async ({ parts }) => {
  if (parts[1]) return gamePage(parts[1]);
  const g = await api("games");
  setActions(h("button", { class: "btn small primary", onclick: newGame }, icon("plus"), "Nouveau jeu"));
  const total = (k) => g.items.reduce((a, x) => a + (x[k] || 0), 0);
  return h("div", {},
    h("div", { class: "kpis" },
      kpi("Jeux", num(g.items.length), `${num(g.items.filter((x) => x.github_repo).length)} liés à GitHub`),
      kpi("Dans les bibliothèques", num(total("owners")), "jeux obtenus"),
      kpi("Installés", num(Math.max(0, total("installs") - total("uninstalls"))), `${num(total("installs"))} installations au total`),
      kpi("Lancements 7 j", num(total("launches_7d")), `${num(total("launches"))} au total`),
      kpi("Téléchargements", num(g.items.reduce((a, x) => a + (x.github_downloads ?? x.downloads ?? 0), 0)), "releases GitHub et Hub")),
    card("Catalogue", gamesTable(g.items), { flush: true, cls: "section" }));
};

function newGame() {
  formModal({
    title: "Nouveau jeu", lead: "Le jeu apparaît dans la boutique d'Epicube Hub dès qu'une version est publiée.",
    fields: [
      { name: "name", label: "Nom", required: true, placeholder: "Epicube Craft" },
      { name: "slug", label: "Identifiant", required: true, placeholder: "epicube-craft", hint: "Minuscules, chiffres et tirets. Ne change plus ensuite." },
      { name: "description", label: "Description", type: "textarea" },
    ],
    action: "Créer",
    submit: async (v) => {
      await api("games", { method: "POST", body: { slug: v.slug.trim(), name: v.name.trim(), description: v.description.trim() } });
      toast("Jeu créé.");
      location.hash = `#/jeux/${encodeURIComponent(v.slug.trim())}`;
    },
  });
}

const gameView = { tab: "versions", slug: null };
async function gamePage(slug) {
  if (gameView.slug !== slug) { gameView.slug = slug; gameView.tab = "versions"; }
  const d = await api(`games/${encodeURIComponent(slug)}`);
  const g = d.game;
  setCrumbs(["Jeux", "#/jeux"], g.name);
  setActions(
    g.github_repo && h("button", { class: "btn small", onclick: () => syncGame(g) }, icon("sync"), "Synchroniser"),
    h("button", { class: "btn small", onclick: () => editGame(g) }, icon("edit"), "Modifier"),
    h("button", { class: "btn small danger", onclick: () => deleteGame(g) }, icon("trash"), "Supprimer"));
  const per = (event) => d.events.filter((e) => e.event === event);
  const installsByPlatform = {};
  for (const e of [...per("install"), ...per("update")]) installsByPlatform[e.platform] = (installsByPlatform[e.platform] || 0) + e.count;
  const ghPlatforms = d.github ? Object.entries(d.github.platforms).filter(([, n]) => n > 0) : [];
  const tab = gameView.tab;
  let body;
  if (tab === "versions") body = table([
    { label: "Version", cell: (v) => h("b", { text: v.version }) },
    { label: "Plateforme", cell: (v) => `${PLATFORMS[v.platform] || v.platform}${v.arch ? ` · ${v.arch}` : ""}` },
    { label: "Taille", right: true, cell: (v) => bytes(v.size_bytes) },
    { label: "Origine", cell: (v) => v.external ? badge("GitHub") : badge("Hub", "solid") },
    { label: "Exécutable", cls: "hide-sm", cell: (v) => h("span", { class: "mono muted", text: v.executable }) },
    { label: "Publiée", right: true, cell: (v) => h("span", { title: full(v.created_at), text: ago(v.created_at) }) },
    { label: "", right: true, cell: (v) => h("button", {
      class: "icon-btn", title: "Supprimer cette version", "aria-label": "Supprimer cette version",
      onclick: async () => {
        if (!await confirmAction({ title: `Supprimer la version ${v.version} ?`, text: `Elle ne sera plus proposée aux joueurs ${PLATFORMS[v.platform] || v.platform}. Ceux qui l'ont installée la gardent.`, action: "Supprimer", danger: true })) return;
        try { await api(`games/${encodeURIComponent(slug)}/versions/${v.id}`, { method: "DELETE" }); toast("Version supprimée."); reload(); } catch (e) { fail(e); }
      },
    }, icon("trash")) },
  ], d.versions, { emptyText: "Aucune version publiée." });
  else if (tab === "plateformes") body = h("div", { class: "card-body grid cols-2" },
    h("div", {}, h("h3", { class: "chart-title" }, h("b", { text: "Installations et mises à jour par système" })), hbars(Object.entries(installsByPlatform).map(([p, n]) => ({ label: PLATFORMS[p] || p, value: n })))),
    h("div", {}, h("h3", { class: "chart-title" }, h("b", { text: "Versions les plus installées" })), hbars(d.top_versions.map((v) => ({ label: v.version, value: v.count })))),
    ghPlatforms.length > 0 && h("div", {}, h("h3", { class: "chart-title" }, h("b", { text: "Téléchargements GitHub par système" })), hbars(ghPlatforms.map(([p, n]) => ({ label: PLATFORMS[p] || p, value: n })))));
  else if (tab === "mods") body = table([
    { label: "Mod", cell: (x) => h("div", {}, h("b", { text: x.name }), h("span", { class: "sub", text: x.slug })) },
    { label: "Version", cell: (x) => x.version },
    { label: "Auteur", cell: (x) => x.author || "—" },
    { label: "Taille", right: true, cell: (x) => bytes(x.size_bytes) },
    { label: "Téléchargements", right: true, cell: (x) => num(x.downloads) },
    { label: "Mis à jour", right: true, cell: (x) => ago(x.updated_at) },
    { label: "", right: true, cell: (x) => deleteModButton(slug, x.slug, x.name) },
  ], d.mods, { emptyText: "Aucun mod publié pour ce jeu." });
  else if (tab === "parties") body = serversTable(d.servers);
  else if (tab === "github") body = githubTab(g, d.github);
  else body = publishTab(g);
  return h("div", {},
    h("div", { class: "page-head" }, h("div", {}, h("h1", { text: g.name }), h("p", { text: g.description || g.slug }))),
    h("div", { class: "kpis" },
      kpi("En ligne", num(Math.max(d.live.players, d.live.in_game)), `${plural(d.live.servers, "partie", "parties")} en cours`),
      kpi("Possesseurs", num(g.owners), "dans leur bibliothèque"),
      kpi("Installés", num(Math.max(0, g.installs - g.uninstalls)), `${num(g.installs)} installations · ${num(g.uninstalls)} retraits`),
      kpi("Mises à jour", num(g.updates), "installées par les joueurs"),
      kpi("Lancements", num(g.launches), `${num(g.launches_7d)} sur 7 jours`),
      kpi("Téléchargements", num(d.github ? d.github.total : g.downloads), d.github ? "releases GitHub" : "servis par le Hub"),
      kpi("Version", g.latest || "—", g.latest_at ? `publiée ${ago(g.latest_at)}` : "aucune publiée")),
    card("Activité", lineChart({
      labels: dayLabels(d.days), tipLabels: dayTips(d.days), height: 220,
      series: [
        { name: "Installations", values: d.days.map((x) => x.installs) },
        { name: "Mises à jour", values: d.days.map((x) => x.updates) },
        { name: "Lancements", values: d.days.map((x) => x.launches) },
      ],
    }), { sub: "30 derniers jours", cls: "section" }),
    tabs([["versions", "Versions", d.versions.length], ["plateformes", "Systèmes"], ["mods", "Mods", d.mods.length], ["parties", "Parties", d.servers.length], ["github", "GitHub"], ["publier", "Publier une version"]], tab, (t) => { gameView.tab = t; reload(); }),
    card(null, body, { flush: true }));
}

function deleteModButton(game, mod, name) {
  return h("button", {
    class: "icon-btn", title: "Supprimer ce mod", "aria-label": "Supprimer ce mod",
    onclick: async () => {
      if (!await confirmAction({ title: `Supprimer « ${name} » ?`, text: "Le mod ne sera plus proposé dans le jeu. Les joueurs qui l'ont installé le gardent.", action: "Supprimer", danger: true })) return;
      try { await api(`games/${encodeURIComponent(game)}/mods/${encodeURIComponent(mod)}`, { method: "DELETE" }); toast("Mod supprimé."); reload(); } catch (e) { fail(e); }
    },
  }, icon("trash"));
}

function githubTab(g, gh) {
  const form = h("form", { class: "card-body", onsubmit: async (e) => {
    e.preventDefault();
    const f = new FormData(e.target);
    const btn = e.target.querySelector("button[type=submit]");
    btn.disabled = true;
    try {
      const r = await api(`games/${encodeURIComponent(g.slug)}/github`, { method: "POST", body: {
        repo: f.get("repo"), executable: f.get("executable"),
        preserve: String(f.get("preserve")).split(",").map((x) => x.trim()).filter(Boolean),
      } });
      toast(r.version ? `Lié : version ${r.version}.` : "Dépôt lié.");
      reload();
    } catch (x) { fail(x); btn.disabled = false; }
  } },
  h("div", { class: "grid cols-2" },
    h("label", { class: "field" }, h("span", { text: "Dépôt" }), h("input", { name: "repo", value: g.github_repo || "", placeholder: "Louisdelez/epicube-craft", required: true })),
    h("label", { class: "field" }, h("span", { text: "Exécutable" }), h("input", { name: "executable", value: g.github_executable || "", placeholder: "epicube-craft", required: true }), h("small", { text: "« .exe » est ajouté tout seul sous Windows." }))),
  h("label", { class: "field" }, h("span", { text: "Fichiers et dossiers conservés lors des mises à jour" }), h("input", { name: "preserve", value: g.preserve_paths.join(", "), placeholder: "saves, config" })),
  h("div", { class: "row" },
    h("button", { class: "btn primary", type: "submit" }, g.github_repo ? "Enregistrer et synchroniser" : "Lier le dépôt"),
    g.github_repo && h("button", { class: "btn ghost", type: "button", onclick: async () => {
      if (!await confirmAction({ title: "Retirer le lien GitHub ?", text: "Les versions déjà publiées restent ; les nouvelles releases ne seront plus suivies.", action: "Retirer", danger: true })) return;
      try { await api(`games/${encodeURIComponent(g.slug)}/github`, { method: "DELETE" }); toast("Lien retiré."); reload(); } catch (x) { fail(x); }
    } }, "Retirer le lien")));
  const status = g.github_repo && h("div", { class: "card-body" }, h("dl", { class: "kv" },
    h("dt", { text: "Dépôt" }), h("dd", {}, h("a", { href: `https://github.com/${g.github_repo}`, target: "_blank", rel: "noopener", text: g.github_repo })),
    h("dt", { text: "Dernière lecture" }), h("dd", { text: g.github_synced_at ? full(g.github_synced_at) : "jamais" }),
    h("dt", { text: "État" }), h("dd", {}, g.github_error ? badge(g.github_error, "bad") : badge("Synchronisé", "good"))));
  const releases = gh && gh.releases.length ? table([
    { label: "Release", cell: (r) => h("div", {}, h("b", { text: r.tag }), r.prerelease && h("span", { class: "sub", text: "préversion" })) },
    { label: "Publiée", cell: (r) => date(r.published_at) },
    { label: "Fichiers", right: true, cell: (r) => num(r.assets.length) },
    { label: "Téléchargements", right: true, cell: (r) => num(r.downloads) },
  ], gh.releases.slice(0, 12)) : null;
  return h("div", {}, status, releases, form);
}

function publishTab(g) {
  const progress = h("div", { class: "bar", hidden: true }, h("i"));
  const out = h("p", { class: "muted", hidden: true });
  return h("form", { class: "card-body", onsubmit: (e) => {
    e.preventDefault();
    const form = new FormData(e.target);
    const btn = e.target.querySelector("button[type=submit]");
    btn.disabled = true; progress.hidden = false; out.hidden = true;
    const auth = session.get();
    const xhr = new XMLHttpRequest();
    xhr.open("POST", `/api/admin/games/${encodeURIComponent(g.slug)}/versions`);
    if (auth.kind === "token") xhr.setRequestHeader("x-admin-token", auth.token); else xhr.setRequestHeader("Authorization", `Bearer ${auth.token}`);
    xhr.upload.onprogress = (ev) => { if (ev.lengthComputable) progress.firstChild.style.width = `${(ev.loaded / ev.total * 100).toFixed(1)}%`; };
    xhr.onload = () => {
      btn.disabled = false;
      let r = {};
      try { r = JSON.parse(xhr.responseText); } catch { /* vide */ }
      if (xhr.status >= 200 && xhr.status < 300) { toast(`Version ${r.version} publiée.`); gameView.tab = "versions"; reload(); }
      else { out.textContent = r.error || `Échec (${xhr.status}).`; out.hidden = false; progress.hidden = true; }
    };
    xhr.onerror = () => { btn.disabled = false; out.textContent = "Envoi interrompu."; out.hidden = false; };
    xhr.send(form);
  } },
  h("p", { class: "muted", text: "Pour un jeu lié à GitHub, publiez plutôt une release sur le dépôt : le Hub la suit tout seul." }),
  h("div", { class: "grid cols-3 section" },
    h("label", { class: "field" }, h("span", { text: "Version" }), h("input", { name: "version", required: true, placeholder: "1.4.0" })),
    h("label", { class: "field" }, h("span", { text: "Système" }), h("select", { name: "platform" }, ["windows", "macos", "linux"].map((p) => h("option", { value: p, text: PLATFORMS[p] })))),
    h("label", { class: "field" }, h("span", { text: "Exécutable dans l'archive" }), h("input", { name: "executable", required: true, placeholder: "bin/jeu" }))),
  h("label", { class: "field" }, h("span", { text: "Nouveautés" }), h("textarea", { name: "changelog" })),
  h("label", { class: "field" }, h("span", { text: "Archive .zip" }), h("input", { name: "file", type: "file", accept: ".zip", required: true })),
  progress, out,
  h("div", { class: "row section" }, h("button", { class: "btn primary", type: "submit" }, icon("upload"), "Publier")));
}

const MOBILE_STATES = [["aucune", "Pas de version mobile (ordinateur seulement)"], ["bientot", "Bientôt sur mobile"], ["disponible", "Disponible sur mobile"]];

function editGame(g) {
  formModal({
    title: "Modifier le jeu",
    fields: [
      { name: "name", label: "Nom", value: g.name, required: true },
      { name: "description", label: "Description", type: "textarea", value: g.description },
      { name: "mobile", label: "Hub mobile (mobile.epicube.ch)", options: MOBILE_STATES, value: g.mobile || "aucune" },
      { name: "web_url", label: "Version web installable", value: g.web_url || "", placeholder: "https://craft.epicube.ch/", hint: "Adresse de la PWA du jeu, ouverte depuis le Hub mobile. Vide : aucune." },
      { name: "icon_url", label: "Icône", value: g.icon_url || "", placeholder: "https://craft.epicube.ch/icone.png", hint: "Image carrée en https://. Vide : les initiales du jeu." },
    ],
    submit: async (v) => {
      await api("games", { method: "POST", body: {
        slug: g.slug, name: v.name.trim(), description: v.description.trim(),
        mobile: v.mobile, web_url: v.web_url.trim(), icon_url: v.icon_url.trim(),
      } });
      toast("Jeu enregistré."); reload();
    },
  });
}

async function syncGame(g) {
  toast("Lecture de la dernière release…");
  try {
    const r = await api(`games/${encodeURIComponent(g.slug)}/sync`, { method: "POST" });
    toast(r.version ? `Version ${r.version} : ${r.targets.join(", ")}.` : "Déjà à jour.");
    reload();
  } catch (e) { fail(e); }
}

async function deleteGame(g) {
  const ok = await confirmAction({ title: `Supprimer ${g.name} ?`, text: "Le jeu disparaît de la boutique et de toutes les bibliothèques, avec ses versions et ses mods. C'est définitif.", action: "Supprimer définitivement", danger: true, typed: g.slug });
  if (!ok) return;
  try { await api(`games/${encodeURIComponent(g.slug)}`, { method: "DELETE" }); toast("Jeu supprimé."); location.hash = "#/jeux"; } catch (e) { fail(e); }
}

// ---------- Téléchargements ----------
const dlView = { days: 30 };
PAGES.telechargements = async () => {
  const d = await api(`downloads?days=${dlView.days}`);
  setActions(seg([[30, "30 j"], [90, "90 j"], [365, "1 an"]], dlView.days, (n) => { dlView.days = n; reload(); }));
  const sum = (k) => d.days.reduce((a, x) => a + x[k], 0);
  const hub = d.sources.find((x) => x.slug === "epicube-hub");
  const ghTotal = d.sources.reduce((a, x) => a + x.github.total, 0);
  const plat = {};
  for (const e of d.by_event.filter((e) => e.event === "install")) plat[e.platform] = (plat[e.platform] || 0) + e.count;
  const p = (src, k) => num(src.github.platforms[k] || 0);
  return h("div", {},
    h("div", { class: "kpis" },
      kpi("Téléchargements", num(ghTotal), "toutes les releases GitHub"),
      kpi("Epicube Hub", num(hub ? hub.github.total : 0), "installateurs et mises à jour"),
      kpi("Jeux", num(ghTotal - (hub ? hub.github.total : 0)), "archives des jeux"),
      kpi("Installations", num(sum("installs")), `sur ${dlView.days} jours`),
      kpi("Mises à jour", num(sum("updates")), `sur ${dlView.days} jours`),
      kpi("Lancements", num(sum("launches")), `sur ${dlView.days} jours`)),
    card("Par jour", lineChart({
      labels: dayLabels(d.days), tipLabels: dayTips(d.days), height: 240,
      series: [
        { name: "Installations", values: d.days.map((x) => x.installs) },
        { name: "Mises à jour", values: d.days.map((x) => x.updates) },
        { name: "Servis par le Hub", values: d.days.map((x) => x.downloads) },
      ],
    }), { sub: `${dlView.days} derniers jours`, cls: "section" }),
    card("Par source", table([
      { label: "Source", cell: (x) => h("div", {}, h("b", { text: x.name }), h("span", { class: "sub", text: x.github.repo })) },
      { label: "Windows", right: true, cell: (x) => p(x, "windows") },
      { label: "macOS", right: true, cell: (x) => p(x, "macos") },
      { label: "Linux", right: true, cell: (x) => p(x, "linux") },
      { label: "Autres", right: true, cls: "hide-sm", cell: (x) => num(Object.entries(x.github.platforms).filter(([k]) => !["windows", "macos", "linux"].includes(k)).reduce((a, [, n]) => a + n, 0)) },
      { label: "Releases", right: true, cls: "hide-sm", cell: (x) => num(x.github.releases.length) },
      { label: "Total", right: true, cell: (x) => h("b", { text: num(x.github.total) }) },
    ], d.sources, { emptyText: "GitHub ne répond pas pour l'instant, ou aucun dépôt n'est lié.", onrow: (x) => { if (x.slug !== "epicube-hub") location.hash = `#/jeux/${encodeURIComponent(x.slug)}`; } }),
    { flush: true, cls: "section", sub: "compteurs des releases GitHub" }),
    h("div", { class: "grid cols-2 section" },
      card("Installations par système", hbars(Object.entries(plat).sort((a, b) => b[1] - a[1]).map(([k, n]) => ({ label: PLATFORMS[k] || k, value: n }))), { sub: `${dlView.days} j` }),
      card("Par jeu", table([
        { label: "Jeu", cell: (x) => x.game },
        { label: "Installations", right: true, cell: (x) => num(x.installs) },
        { label: "Mises à jour", right: true, cell: (x) => num(x.updates) },
        { label: "Retraits", right: true, cell: (x) => num(x.uninstalls) },
      ], d.per_game, { emptyText: "Rien sur cette période." }), { flush: true, sub: `${dlView.days} j` })),
    h("div", { class: "grid cols-2 section" },
      card("Versions d'Epicube Hub", hub && hub.github.releases.length ? table([
        { label: "Version", cell: (r) => h("b", { text: r.tag }) },
        { label: "Publiée", cell: (r) => date(r.published_at) },
        { label: "Téléchargements", right: true, cell: (r) => num(r.downloads) },
      ], hub.github.releases.slice(0, 12)) : empty("Aucune release lue."), { flush: true }),
      card("Activité récente", d.recent.length ? h("ul", { class: "list" }, d.recent.map((e) => h("li", {},
        h("div", { class: "grow" }, h("div", { class: "ellipsis" }, h("b", { text: EVENTS[e.event] || e.event }), ` · ${e.game} ${e.version}`),
          h("div", { class: "sub", text: `${e.user || "anonyme"} · ${PLATFORMS[e.platform] || e.platform || "système inconnu"}` })),
        h("span", { class: "faint nowrap", text: ago(e.at) })))) : empty("Rien pour l'instant."), { flush: true })));
};

// ---------- Joueurs ----------
const userView = { q: "", filter: "", sort: "recent", page: 0 };
PAGES.joueurs = async ({ query }) => {
  if (query.get("u")) setTimeout(() => openUser(query.get("u")), 0);
  const params = new URLSearchParams({ q: userView.q, filter: userView.filter, sort: userView.sort, page: userView.page });
  const r = await api(`users?${params}`);
  const searchInput = h("input", { type: "search", placeholder: "Pseudo, e-mail ou identifiant", value: userView.q, "aria-label": "Chercher un joueur" });
  let t;
  searchInput.addEventListener("input", () => {
    clearTimeout(t);
    t = setTimeout(async () => {
      userView.q = searchInput.value; userView.page = 0;
      const pos = searchInput.selectionStart;
      await reload();
      const again = $("page").querySelector("input[type=search]");
      if (again) { again.focus(); again.setSelectionRange(pos, pos); }
    }, 280);
  });
  const filters = [["", "Tous"], ["online", "En ligne"], ["new", "Nouveaux"], ["admins", "Admins"], ["suspended", "Suspendus"], ["inactive", "Inactifs"]];
  const pages = Math.max(1, Math.ceil(r.total / r.per_page));
  return card(null, h("div", {},
    h("div", { class: "toolbar" },
      h("div", { class: "search" }, icon("search"), searchInput),
      h("div", { class: "chips" }, filters.map(([v, l]) => h("button", { class: "chip", type: "button", "aria-pressed": String(userView.filter === v), onclick: () => { userView.filter = v; userView.page = 0; reload(); } }, l))),
      h("select", { "aria-label": "Trier", onchange: (e) => { userView.sort = e.target.value; reload(); } },
        [["recent", "Inscription récente"], ["seen", "Activité récente"], ["name", "Pseudo"], ["games", "Nombre de jeux"]].map(([v, l]) => h("option", { value: v, selected: userView.sort === v, text: l })))),
    table([
      { label: "Joueur", cell: (u) => h("div", { class: "who-cell" }, avatar(u.username, u.online), h("div", { class: "ellipsis" }, h("b", { text: u.username }), h("span", { class: "sub ellipsis", text: u.email }))) },
      { label: "Inscrit", cls: "hide-sm", cell: (u) => h("span", { title: full(u.created_at), text: date(u.created_at) }) },
      { label: "Dernière activité", cell: (u) => u.online ? badge([h("span", { class: "dot good" }), "En ligne"], "good") : h("span", { class: "muted", text: ago(u.last_seen_at) }) },
      { label: "Jeux", right: true, cell: (u) => num(u.games) },
      { label: "", right: true, cell: (u) => h("div", { class: "row end" }, u.is_admin && badge("Admin", "solid"), u.suspended && badge("Suspendu", "bad")) },
    ], r.items, { onrow: (u) => openUser(u.id), emptyText: "Aucun joueur ne correspond." }),
    h("div", { class: "pager" },
      h("span", { text: `${plural(r.total, "joueur", "joueurs")}${pages > 1 ? ` · page ${r.page + 1} sur ${pages}` : ""}` }),
      pages > 1 && h("div", { class: "row" },
        h("button", { class: "btn small", disabled: r.page === 0, onclick: () => { userView.page--; reload(); } }, "Précédent"),
        h("button", { class: "btn small", disabled: r.page + 1 >= pages, onclick: () => { userView.page++; reload(); } }, "Suivant")))), { flush: true });
};

async function openUser(id) {
  drawer.open(h("div", { class: "drawer-section" }, h("div", { class: "skeleton tall" })));
  let d;
  try { d = await api(`users/${id}`); } catch (e) { drawer.close(); fail(e); return; }
  const u = d.profile;
  const isMe = me && me.id === u.id;
  const change = async (body, msg) => {
    try { await api(`users/${u.id}`, { method: "POST", body }); toast(msg); openUser(u.id); if (current.key === "joueurs") reload(); }
    catch (e) { fail(e); }
  };
  const actions = h("div", { class: "row" },
    h("button", { class: "btn small", onclick: () => formModal({
      title: "Renommer le joueur", fields: [{ name: "username", label: "Pseudo", value: u.username, required: true, hint: "3 à 16 caractères : lettres, chiffres, _ et -." }],
      submit: async (v) => { await api(`users/${u.id}`, { method: "POST", body: { username: v.username } }); toast("Pseudo changé."); openUser(u.id); if (current.key === "joueurs") reload(); },
    }) }, icon("edit"), "Renommer"),
    !u.admin_by_email && !isMe && h("button", { class: "btn small", onclick: async () => {
      const on = !u.is_admin;
      if (await confirmAction({ title: on ? `Donner l'accès admin à ${u.username} ?` : `Retirer l'accès admin de ${u.username} ?`, text: on ? "Ce compte pourra ouvrir ce panneau et tout y modifier." : "Ce compte ne pourra plus ouvrir ce panneau.", action: on ? "Donner l'accès" : "Retirer l'accès", danger: !on })) change({ is_admin: on }, on ? "Accès admin donné." : "Accès admin retiré.");
    } }, icon("shield"), u.is_admin ? "Retirer l'accès admin" : "Rendre admin"),
    !isMe && (u.suspended_at
      ? h("button", { class: "btn small", onclick: () => change({ suspended: false }, "Compte réactivé.") }, "Réactiver le compte")
      : h("button", { class: "btn small danger", onclick: () => formModal({
        title: `Suspendre ${u.username} ?`, lead: "Le joueur ne peut plus se connecter, ni au Hub, ni au site, ni aux jeux. Vous pourrez le réactiver.",
        fields: [{ name: "reason", label: "Motif (montré au joueur)", placeholder: "Triche, comportement…" }], action: "Suspendre",
        submit: async (v) => { await api(`users/${u.id}`, { method: "POST", body: { suspended: true, reason: v.reason } }); toast("Compte suspendu."); openUser(u.id); if (current.key === "joueurs") reload(); },
      }) }, "Suspendre")));
  drawer.open(h("div", {},
    h("header", { class: "drawer-head" },
      h("span", { class: `avatar big ${d.presence.online ? "on" : ""}`, text: u.username.charAt(0).toUpperCase() }),
      h("div", { class: "grow" }, h("h2", { class: "ellipsis", text: u.username }), h("div", { class: "muted ellipsis", text: u.email }),
        h("div", { class: "row section" }, d.presence.online ? badge([h("span", { class: "dot good" }), d.presence.status], "good") : badge("Hors ligne"),
          (u.is_admin || u.admin_by_email) && badge("Admin", "solid"), u.suspended_at && badge("Suspendu", "bad"))),
      h("button", { class: "icon-btn", "aria-label": "Fermer", onclick: () => drawer.close() }, icon("close"))),
    h("div", { class: "drawer-section" }, h("div", { class: "mini-stats" },
      h("div", {}, h("b", { class: "num", text: num(d.library.length) }), h("span", { text: "jeux" })),
      h("div", {}, h("b", { class: "num", text: num(u.friends) }), h("span", { text: "amis" })),
      h("div", {}, h("b", { class: "num", text: num(u.skins) }), h("span", { text: "skins" })),
      h("div", {}, h("b", { class: "num", text: num(u.active_days_30) }), h("span", { text: "jours actifs / 30" })))),
    u.suspended_at && h("div", { class: "drawer-section" }, h("h3", { text: "Suspension" }), h("p", { text: `Depuis le ${full(u.suspended_at)}${u.suspended_reason ? ` — ${u.suspended_reason}` : ""}` })),
    h("div", { class: "drawer-section" }, h("h3", { text: "Compte" }), h("dl", { class: "kv" },
      h("dt", { text: "Inscrit" }), h("dd", { text: full(u.created_at) }),
      h("dt", { text: "Dernière activité" }), h("dd", { text: u.last_seen_at ? `${ago(u.last_seen_at)} (${full(u.last_seen_at)})` : "jamais" }),
      h("dt", { text: "Messages envoyés" }), h("dd", { text: num(u.messages) }),
      h("dt", { text: "Identifiant" }), h("dd", { class: "mono", text: u.id }))),
    h("div", { class: "drawer-section" }, h("h3", { text: "Actions" }), actions),
    h("div", { class: "drawer-section" }, h("h3", { text: "Bibliothèque" }), d.library.length
      ? h("ul", { class: "list" }, d.library.map((g) => h("li", {}, h("a", { class: "grow", href: `#/jeux/${encodeURIComponent(g.slug)}`, onclick: () => drawer.close(), text: g.name }), h("span", { class: "faint", text: `ajouté ${ago(g.at)}` }))))
      : h("p", { class: "faint", text: "Aucun jeu." })),
    h("div", { class: "drawer-section" }, h("h3", { text: "Activité récente" }), d.events.length
      ? h("ul", { class: "list" }, d.events.map((e) => h("li", {}, h("div", { class: "grow" }, h("b", { text: EVENTS[e.event] || e.event }), ` · ${e.game} ${e.version}`), h("span", { class: "faint nowrap", text: ago(e.at) }))))
      : h("p", { class: "faint", text: "Rien pour l'instant." })),
    d.reports.length > 0 && h("div", { class: "drawer-section" }, h("h3", { text: "Rapports" }), h("ul", { class: "list" }, d.reports.map((r) => h("li", {},
      h("a", { class: "grow", href: `#/rapports?id=${r.id}`, onclick: () => drawer.close() }, `${r.kind === "crash" ? "Plantage" : "Problème"} · ${r.game}`),
      r.status === "ouvert" ? badge("Ouvert", "warn") : badge("Traité"), h("span", { class: "faint nowrap", text: ago(r.at) })))))));
}

// ---------- Rapports ----------
const repView = { status: "ouvert", game: "", id: null };
PAGES.rapports = async ({ query }) => {
  if (query.get("id")) { repView.id = query.get("id"); repView.status = ""; history.replaceState(null, "", "#/rapports"); }
  const params = new URLSearchParams({ limit: 300 });
  if (repView.status) params.set("status", repView.status);
  if (repView.game) params.set("game", repView.game);
  const [list, games] = await Promise.all([api(`reports?${params}`), api("games")]);
  if (!list.find((r) => r.id === repView.id)) repView.id = list.length ? list[0].id : repView.id;
  const detail = repView.id ? await api(`reports/${repView.id}`).catch(() => null) : null;
  if (repView.status === "ouvert") { counts.reports = list.length; renderNav("rapports"); }
  setActions(
    h("select", { "aria-label": "Jeu", onchange: (e) => { repView.game = e.target.value; repView.id = null; reload(); } },
      h("option", { value: "", text: "Tous les jeux" }), games.items.map((g) => h("option", { value: g.slug, selected: repView.game === g.slug, text: g.name }))),
    seg([["ouvert", "Ouverts"], ["traite", "Traités"], ["", "Tous"]], repView.status, (v) => { repView.status = v; repView.id = null; reload(); }));
  const items = h("div", { class: "r-list" }, list.length ? list.map((r) => h("button", {
    class: "r-item", type: "button", "aria-current": String(r.id === repView.id),
    onclick: () => { repView.id = r.id; reload(); },
  },
  h("div", { class: "r-top" }, h("b", { text: `${r.game}${r.game_version ? ` ${r.game_version}` : ""}` }), r.kind === "crash" ? badge("Plantage", "bad") : badge("Problème", "warn")),
  h("div", { class: "r-msg", text: r.message || "Plantage sans message." }),
  h("div", { class: "sub faint", text: `${r.username || "compte supprimé"} · ${ago(r.created_at)}` }))) : empty(repView.status === "ouvert" ? "Aucun rapport ouvert. Tout est traité." : "Aucun rapport."));
  return card(null, h("div", { class: "reports" }, items, h("div", { class: "r-detail" }, detail ? reportDetail(detail) : empty("Choisissez un rapport."))), { flush: true });
};

function reportDetail(r) {
  const open = r.status === "ouvert";
  const copy = () => {
    const text = `${r.game} ${r.game_version} — ${r.kind}\n${r.platform} ${r.arch} · Hub ${r.hub_version} · code ${r.exit_code}\n\n${r.message}\n\n${r.crash}\n\n${r.log}`;
    navigator.clipboard.writeText(text).then(() => toast("Rapport copié."), () => fail(new Error("Copie impossible.")));
  };
  return h("div", {},
    h("div", { class: "page-head" },
      h("div", {}, h("h1", { text: `${r.kind === "crash" ? "Plantage" : "Problème"} · ${r.game}` }), h("p", { text: `${full(r.created_at)} · ${r.username || "compte supprimé"}` })),
      h("div", { class: "row" },
        h("button", { class: "btn small", onclick: copy }, icon("copy"), "Copier"),
        h("button", { class: `btn small ${open ? "primary" : ""}`, onclick: async () => {
          try { await api(`reports/${r.id}/status`, { method: "POST", body: { status: open ? "traite" : "ouvert" } }); toast(open ? "Rapport traité." : "Rapport rouvert."); reload(); } catch (e) { fail(e); }
        } }, open ? "Marquer traité" : "Rouvrir"),
        h("button", { class: "icon-btn", title: "Supprimer", "aria-label": "Supprimer", onclick: async () => {
          if (!await confirmAction({ title: "Supprimer ce rapport ?", text: "Il sera effacé définitivement.", action: "Supprimer", danger: true })) return;
          try { await api(`reports/${r.id}`, { method: "DELETE" }); toast("Rapport supprimé."); repView.id = null; reload(); } catch (e) { fail(e); }
        } }, icon("trash")))),
    h("dl", { class: "kv" },
      h("dt", { text: "Version du jeu" }), h("dd", { text: r.game_version || "—" }),
      h("dt", { text: "Système" }), h("dd", { text: `${PLATFORMS[r.platform] || r.platform || "—"} ${r.arch}` }),
      h("dt", { text: "Epicube Hub" }), h("dd", { text: r.hub_version || "—" }),
      h("dt", { text: "Code de fin" }), h("dd", { class: "mono", text: r.exit_code || "—" }),
      h("dt", { text: "État" }), h("dd", {}, open ? badge("Ouvert", "warn") : badge("Traité"))),
    r.message && [h("h3", { text: "Message du joueur" }), h("p", { text: r.message })],
    r.crash && [h("h3", { text: "Plantage" }), h("pre", { class: "block", text: r.crash })],
    r.log && [h("h3", { text: "Journal du jeu" }), h("pre", { class: "block", text: r.log })]);
}

// ---------- Modération ----------
const modView = { tab: "skins", q: "", page: 0 };
PAGES.moderation = async () => {
  if (modView.tab === "mods") {
    const m = await api("mods");
    return h("div", {},
      tabs([["skins", "Skins"], ["mods", "Mods", m.items.length]], "mods", (t) => { modView.tab = t; reload(); }),
      card(null, table([
        { label: "Mod", cell: (x) => h("div", {}, h("b", { text: x.name }), h("span", { class: "sub", text: x.slug })) },
        { label: "Jeu", cell: (x) => h("a", { href: `#/jeux/${encodeURIComponent(x.game)}`, text: x.game_name }) },
        { label: "Version", cell: (x) => x.version },
        { label: "Taille", right: true, cls: "hide-sm", cell: (x) => bytes(x.size) },
        { label: "Téléchargements", right: true, cell: (x) => num(x.downloads) },
        { label: "Mis à jour", right: true, cell: (x) => ago(x.at) },
        { label: "", right: true, cell: (x) => deleteModButton(x.game, x.slug, x.name) },
      ], m.items, { emptyText: "Aucun mod publié." }), { flush: true }));
  }
  const r = await api(`skins?${new URLSearchParams({ q: modView.q, page: modView.page })}`);
  const input = h("input", { type: "search", placeholder: "Nom du skin ou du joueur", value: modView.q, "aria-label": "Chercher un skin" });
  let t;
  input.addEventListener("input", () => { clearTimeout(t); t = setTimeout(async () => { modView.q = input.value; modView.page = 0; await reload(); const again = $("page").querySelector("input[type=search]"); if (again) { again.focus(); again.setSelectionRange(again.value.length, again.value.length); } }, 280); });
  const pages = Math.max(1, Math.ceil(r.total / r.per_page));
  return h("div", {},
    tabs([["skins", "Skins", r.total], ["mods", "Mods"]], "skins", (v) => { modView.tab = v; reload(); }),
    card(null, h("div", {},
      h("div", { class: "toolbar" }, h("div", { class: "search" }, icon("search"), input)),
      r.items.length ? h("div", { class: "skins" }, r.items.map((x) => h("div", { class: "skin" },
        h("img", { src: `/api/skins/${x.id}/png`, alt: "", loading: "lazy" }),
        h("div", {}, h("div", { class: "skin-name ellipsis", text: x.name }), h("button", { class: "link-btn skin-owner", onclick: () => openUser(x.owner_id), text: x.owner })),
        h("button", { class: "icon-btn", title: "Retirer ce skin", "aria-label": `Retirer ${x.name}`, onclick: async () => {
          if (!await confirmAction({ title: `Retirer « ${x.name} » ?`, text: `Le skin de ${x.owner} disparaîtra de la bibliothèque.`, action: "Retirer", danger: true })) return;
          try { await api(`skins/${x.id}`, { method: "DELETE" }); toast("Skin retiré."); reload(); } catch (e) { fail(e); }
        } }, icon("trash"))))) : empty("Aucun skin."),
      pages > 1 && h("div", { class: "pager" }, h("span", { text: `page ${modView.page + 1} sur ${pages}` }), h("div", { class: "row" },
        h("button", { class: "btn small", disabled: modView.page === 0, onclick: () => { modView.page--; reload(); } }, "Précédent"),
        h("button", { class: "btn small", disabled: modView.page + 1 >= pages, onclick: () => { modView.page++; reload(); } }, "Suivant")))), { flush: true }));
};

// ---------- Journal ----------
const logView = { q: "" };
PAGES.journal = async () => {
  const r = await api(`log?${new URLSearchParams({ q: logView.q })}`);
  const input = h("input", { type: "search", placeholder: "Chercher une action, un compte, un jeu…", value: logView.q, "aria-label": "Chercher dans le journal" });
  let t;
  input.addEventListener("input", () => { clearTimeout(t); t = setTimeout(async () => { logView.q = input.value; await reload(); const again = $("page").querySelector("input[type=search]"); if (again) { again.focus(); again.setSelectionRange(again.value.length, again.value.length); } }, 280); });
  return card(null, h("div", {},
    h("div", { class: "toolbar" }, h("div", { class: "search" }, icon("search"), input), h("span", { class: "muted", text: "Toutes les actions faites depuis ce panneau et par l'outil de publication." })),
    table([
      { label: "Quand", cell: (x) => h("span", { class: "nowrap", title: full(x.at), text: ago(x.at) }) },
      { label: "Qui", cell: (x) => x.actor === "jeton" ? badge("Jeton") : h("b", { text: x.actor }) },
      { label: "Action", cell: (x) => x.action },
      { label: "Sur", cell: (x) => h("span", { class: "ellipsis", text: x.target }) },
      { label: "Détail", cls: "hide-sm", cell: (x) => h("span", { class: "muted", text: x.detail }) },
    ], r.items, { emptyText: "Le journal est vide." })), { flush: true });
};

// ---------- Réglages ----------
PAGES.reglages = async () => {
  const [a, o] = await Promise.all([api("admins"), api("overview")]);
  return h("div", { class: "grid cols-2" },
    card("Administrateurs", h("div", {},
      h("ul", { class: "list" }, a.items.map((x) => h("li", {},
        avatar(x.username),
        h("div", { class: "grow" }, h("b", { text: x.username }), h("div", { class: "sub ellipsis", text: x.email })),
        x.by_email ? badge("ADMIN_EMAILS") : me && me.id === x.id ? badge("Vous", "solid") : h("button", { class: "btn small ghost", onclick: async () => {
          if (!await confirmAction({ title: `Retirer l'accès de ${x.username} ?`, text: "Ce compte ne pourra plus ouvrir ce panneau.", action: "Retirer", danger: true })) return;
          try { await api(`users/${x.id}`, { method: "POST", body: { is_admin: false } }); toast("Accès retiré."); reload(); } catch (e) { fail(e); }
        } }, "Retirer")))),
      h("form", { class: "card-body row", onsubmit: async (e) => {
        e.preventDefault();
        const input = e.target.querySelector("input");
        if (!await confirmAction({ title: `Donner l'accès admin à « ${input.value.trim()} » ?`, text: "Ce compte pourra ouvrir ce panneau et tout y modifier.", action: "Donner l'accès" })) return;
        try { const r = await api("admins", { method: "POST", body: { login: input.value } }); toast(`${r.username} est administrateur.`); reload(); } catch (x) { fail(x); }
      } }, h("input", { class: "grow", placeholder: "Pseudo ou e-mail d'un compte Epicube", required: true }), h("button", { class: "btn primary", type: "submit" }, icon("plus"), "Ajouter"))),
    { flush: true, sub: `${a.items.length}` }),
    h("div", { class: "grid" },
      card("Votre session", h("dl", { class: "kv" },
        h("dt", { text: "Compte" }), h("dd", { text: me.token ? "Jeton d'administration" : me.name }),
        !me.token && [h("dt", { text: "E-mail" }), h("dd", { text: me.email || "—" })],
        h("dt", { text: "Sur cet appareil" }), h("dd", {}, h("button", { class: "link-btn", onclick: () => signOut(), text: "Se déconnecter" })))),
      installCard(),
      card("Accès", h("div", { class: "muted" },
        h("p", { text: "On entre ici avec un compte Epicube administrateur, ou avec le jeton d'administration (celui de l'outil de publication)." }),
        h("p", { class: "section", text: "Les adresses de la variable ADMIN_EMAILS sont toujours administratrices : c'est le recours si plus personne n'a accès." }),
        a.emails.length > 0 && h("p", { class: "section" }, "ADMIN_EMAILS : ", h("span", { class: "mono", text: a.emails.join(", ") })))),
      card("Services surveillés", servicesList(o.services), { flush: true, sub: "réglables par MONITOR_URLS" })));
};

// ====================================================================================
// Application installable (PWA)
// ====================================================================================

const pwa = { prompt: null };
const standalone = () => matchMedia("(display-mode: standalone)").matches || navigator.standalone === true;
const isIOS = () => !/Android/.test(navigator.userAgent) && (/iPhone|iPad|iPod/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1));

function setupPwa() {
  // Seulement sur admin.epicube.ch (ou admin.localhost en essai) : ailleurs, le service worker
  // piloterait le site public.
  if ("serviceWorker" in navigator && location.hostname.startsWith("admin.")) {
    navigator.serviceWorker.register("/admin/sw.js", { scope: "/" }).catch(() => {});
  }
  window.addEventListener("beforeinstallprompt", (e) => { e.preventDefault(); pwa.prompt = e; });
  window.addEventListener("appinstalled", () => { pwa.prompt = null; toast("Application installée."); });
}

function installCard() {
  let body;
  if (standalone()) {
    body = h("p", { class: "muted", text: "Vous utilisez l'application installée." });
  } else if (pwa.prompt) {
    body = h("div", {},
      h("p", { class: "muted", text: "Installez le panneau comme une application : une icône sur l'écran d'accueil, en plein écran, sans barre du navigateur." }),
      h("button", { class: "btn primary section", type: "button", onclick: async () => {
        const p = pwa.prompt; pwa.prompt = null;
        await p.prompt();
        const r = await p.userChoice.catch(() => null);
        if (r && r.outcome !== "accepted") pwa.prompt = p;
      } }, "Installer l'application"));
  } else if (isIOS()) {
    body = h("div", { class: "muted" },
      h("p", { text: "Sur iPhone ou iPad, dans Safari :" }),
      h("ol", { class: "steps" },
        h("li", { text: "touchez le bouton Partager (le carré avec une flèche) ;" }),
        h("li", { text: "choisissez « Sur l'écran d'accueil » ;" }),
        h("li", { text: "touchez « Ajouter »." })),
      h("p", { class: "section", text: "L'icône Epicube Admin apparaît sur l'écran d'accueil et s'ouvre en plein écran." }));
  } else {
    body = h("div", { class: "muted" },
      h("p", { text: "Sur Android, dans Chrome : menu ⋮ puis « Installer l'application » (ou « Ajouter à l'écran d'accueil »)." }),
      h("p", { class: "section", text: "Sur ordinateur, dans Chrome ou Edge : l'icône d'installation au bout de la barre d'adresse." }));
  }
  return card("Application", body, { sub: standalone() ? "installée" : "iPhone, Android, ordinateur" });
}

// ====================================================================================
// Recherche rapide (⌘K)
// ====================================================================================

const palette = { items: [], index: 0, games: null, seq: 0 };
function openPalette() {
  const dlg = $("palette");
  const input = $("palette-input");
  input.value = "";
  dlg.showModal();
  input.focus();
  fillPalette("");
  if (!palette.games) api("games").then((g) => { palette.games = g.items; }).catch(() => {});
}
async function fillPalette(q) {
  const seq = ++palette.seq;
  const t = q.trim().toLowerCase();
  const pages = NAV.flatMap(([, items]) => items).filter(([, l]) => !t || l.toLowerCase().includes(t))
    .map(([k, l, ic]) => ({ label: l, hint: "Page", ic, go: () => { location.hash = `#/${k}`; } }));
  const games = (palette.games || []).filter((g) => t && (g.name.toLowerCase().includes(t) || g.slug.includes(t)))
    .map((g) => ({ label: g.name, hint: "Jeu", ic: "games", go: () => { location.hash = `#/jeux/${encodeURIComponent(g.slug)}`; } }));
  render([...pages, ...games]);
  if (t.length >= 2) {
    try {
      const r = await api(`users?${new URLSearchParams({ q: t })}`);
      if (seq !== palette.seq) return;
      render([...pages, ...games, ...r.items.slice(0, 8).map((u) => ({ label: u.username, hint: u.email, ic: "user", go: () => openUser(u.id) }))]);
    } catch { /* tant pis */ }
  }
  function render(items) {
    palette.items = items; palette.index = 0;
    const list = $("palette-list");
    list.textContent = "";
    if (!items.length) { list.append(h("li", { class: "faint", text: "Aucun résultat." })); return; }
    items.forEach((it, i) => list.append(h("li", {
      role: "option", "aria-selected": String(i === 0),
      onclick: () => { $("palette").close(); it.go(); },
      onmousemove: () => select(i),
    }, icon(it.ic), h("span", { text: it.label }), h("small", { class: "ellipsis", text: it.hint }))));
  }
}
function select(i) {
  palette.index = i;
  [...$("palette-list").children].forEach((li, k) => li.setAttribute("aria-selected", String(k === i)));
  const el = $("palette-list").children[i];
  if (el) el.scrollIntoView({ block: "nearest" });
}

// ====================================================================================
// Démarrage
// ====================================================================================

function showLogin(message) {
  $("app").hidden = true;
  $("login").hidden = false;
  const err = $("login-error");
  err.textContent = message || "";
  err.hidden = !message;
  const first = $("login").querySelector("input:not([type=hidden])");
  if (first && !$("login-account").hidden) first.focus();
}

function signOut(message) {
  const cur = session.get();
  if (cur && cur.kind === "account") fetch("/api/auth/logout", { method: "POST", headers: { Authorization: `Bearer ${cur.token}` } }).catch(() => {});
  session.clear();
  me = null;
  clearInterval(current.timer);
  current.seq++;
  drawer.close();
  showLogin(message);
}

async function start() {
  if (!session.get()) { showLogin(); return; }
  try {
    me = await api("me");
  } catch (e) {
    if (e.status !== 401 && e.status !== 403) showLogin(e.message);
    return;
  }
  $("login").hidden = true;
  $("app").hidden = false;
  renderMe();
  navigate();
  refreshCounts();
}

function setupLogin() {
  let tokenMode = false;
  $("login-switch").addEventListener("click", () => {
    tokenMode = !tokenMode;
    $("login-account").hidden = tokenMode;
    $("login-token").hidden = !tokenMode;
    $("login-switch").textContent = tokenMode ? "Utiliser un compte Epicube" : "Utiliser le jeton d'administration";
    $("login-account").querySelectorAll("input").forEach((i) => { i.required = !tokenMode; });
    $("login-token").querySelector("input").required = tokenMode;
    $("login-error").hidden = true;
    ($(tokenMode ? "login-token" : "login-account").querySelector("input")).focus();
  });
  $("login-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const f = new FormData(e.target);
    const btn = e.target.querySelector("button[type=submit]");
    btn.disabled = true;
    $("login-error").hidden = true;
    try {
      if (tokenMode) {
        session.set({ kind: "token", token: String(f.get("token")) });
      } else {
        const res = await fetch("/api/admin/session", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ login: f.get("login"), password: f.get("password") }) });
        const r = await res.json().catch(() => ({}));
        if (!res.ok) throw new Error(r.error || `Le serveur a répondu ${res.status}.`);
        session.set({ kind: "account", token: r.token, refresh_token: r.refresh_token, expires_at: r.expires_at });
      }
      e.target.reset();
      await start();
    } catch (x) {
      session.clear();
      showLogin(x.message === "Jeton administrateur invalide." ? "Ce jeton n'est pas le bon." : x.message);
    } finally {
      btn.disabled = false;
    }
  });
}

document.addEventListener("DOMContentLoaded", () => {
  setupPwa();
  setupLogin();
  window.addEventListener("hashchange", () => { if (me) { drawer.close(); navigate(); } });
  $("drawer-backdrop").addEventListener("click", () => drawer.close());
  $("menu-btn").addEventListener("click", () => $("sidebar").classList.toggle("open"));
  $("open-palette").addEventListener("click", openPalette);
  $("palette-input").addEventListener("input", (e) => fillPalette(e.target.value));
  $("palette-input").addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown") { e.preventDefault(); select(Math.min(palette.items.length - 1, palette.index + 1)); }
    if (e.key === "ArrowUp") { e.preventDefault(); select(Math.max(0, palette.index - 1)); }
    if (e.key === "Enter") { e.preventDefault(); const it = palette.items[palette.index]; if (it) { $("palette").close(); it.go(); } }
  });
  $("palette").addEventListener("click", (e) => { if (e.target === $("palette")) $("palette").close(); });
  document.addEventListener("keydown", (e) => {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k" && me) { e.preventDefault(); openPalette(); }
    if (e.key === "Escape" && drawer.isOpen && !$("modal").open) drawer.close();
  });
  if (/Win|Linux/.test(navigator.platform)) $("open-palette").querySelector("kbd").textContent = "Ctrl K";
  setInterval(freshness, 1000);
  setInterval(() => { if (me && !document.hidden) refreshCounts(); }, 60000);
  start();
});
