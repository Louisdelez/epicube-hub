// Epicube Hub — site web. Aucun outil de build : du JavaScript simple.
"use strict";

const TOKEN_KEY = "epicube_hub_token";
// Dépôt GitHub dont les releases fournissent les téléchargements d'Epicube Hub.
const GITHUB_REPO = "Louisdelez/epicube-hub";
// Installateur de la dernière release à proposer pour chaque système.
const DOWNLOADS = {
  windows: { label: "Windows", file: "epicube-hub-windows-x86_64-setup.exe" },
  macos: { label: "macOS", file: "epicube-hub-macos-universal.dmg" },
  linux: { label: "Linux", file: "epicube-hub-linux-amd64.deb" },
};
const $ = (id) => document.getElementById(id);

const session = {
  get token() { return localStorage.getItem(TOKEN_KEY); },
  set token(value) {
    if (value) localStorage.setItem(TOKEN_KEY, value);
    else localStorage.removeItem(TOKEN_KEY);
  },
};

/** Appelle l'API du serveur. Lève une Error dont le message est lisible par l'utilisateur. */
async function api(path, { method = "GET", body, auth = false } = {}) {
  const headers = {};
  if (body !== undefined) headers["Content-Type"] = "application/json";
  if (auth && session.token) headers["Authorization"] = `Bearer ${session.token}`;
  let res;
  try {
    res = await fetch(path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  } catch {
    throw new Error("Impossible de joindre le serveur. Vérifiez votre connexion.");
  }
  const data = await res.json().catch(() => null);
  if (!res.ok) {
    const error = new Error((data && data.error) || `Le serveur a répondu ${res.status}.`);
    error.status = res.status;
    throw error;
  }
  return data;
}

function detectPlatform() {
  const hint = (navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || navigator.userAgent;
  // Android se présente comme Linux et l'iPad comme un Mac : ce ne sont pas des ordinateurs.
  if (/android|iphone|ipad|mobile/i.test(navigator.userAgent) || navigator.maxTouchPoints > 1 && /mac/i.test(String(hint))) return null;
  const value = String(hint).toLowerCase();
  if (value.includes("win")) return "windows";
  if (value.includes("mac")) return "macos";
  if (value.includes("linux") || value.includes("x11")) return "linux";
  return null; // téléphone, tablette…
}

function show(element, visible) { element.hidden = !visible; }

function setMessage(element, text, kind = "error") {
  element.textContent = text || "";
  element.className = `message ${kind}`;
  show(element, Boolean(text));
}

/** En-tête : « Se connecter » ou l'avatar du compte. */
async function renderNav() {
  const nav = $("nav");
  if (!nav) return null;
  let user = null;
  if (session.token) {
    try {
      user = await api("/api/auth/me", { auth: true });
    } catch (error) {
      if (error.status === 401) session.token = null;
    }
  }
  nav.textContent = "";
  const link = document.createElement("a");
  if (user) {
    link.className = "account-link";
    link.href = "/compte";
    const avatar = document.createElement("span");
    avatar.className = "avatar";
    avatar.setAttribute("aria-hidden", "true");
    avatar.textContent = user.username.charAt(0).toUpperCase();
    link.append(avatar, user.username);
  } else {
    link.className = "btn ghost";
    link.href = "/connexion";
    link.textContent = "Se connecter";
  }
  nav.append(link);
  return user;
}

// ---------- Accueil ----------
async function initHome() {
  renderNav();
  setupDownload($("download"));
}

/**
 * Pointe le bouton vers la dernière release GitHub, avec le fichier du système du visiteur.
 * L'adresse « releases/latest/download/… » suit toujours la release la plus récente.
 */
function setupDownload(button) {
  const releases = `https://github.com/${GITHUB_REPO}/releases/latest`;
  const target = DOWNLOADS[detectPlatform()];
  if (target) {
    button.textContent = `Télécharger pour ${target.label}`;
    button.href = `${releases}/download/${target.file}`;
  } else {
    // Téléphone, tablette ou système inconnu : la page des téléchargements.
    button.textContent = "Télécharger";
    button.href = releases;
  }
  button.removeAttribute("aria-disabled");
}

// ---------- Connexion / inscription ----------
function initAuth() {
  if (session.token) {
    api("/api/auth/me", { auth: true }).then(() => location.replace("/compte")).catch(() => { session.token = null; });
  }
  let register = location.hash === "#inscription";
  const form = $("auth-form"), message = $("auth-message"), submit = $("auth-submit");

  function render() {
    $("auth-title").textContent = register ? "Créer un compte" : "Connexion";
    $("username-label").textContent = register ? "Nom d'utilisateur" : "Nom d'utilisateur ou e-mail";
    $("password-label").textContent = register ? "Mot de passe (8 caractères minimum)" : "Mot de passe";
    $("password").autocomplete = register ? "new-password" : "current-password";
    show($("email-field"), register);
    show($("confirm-field"), register);
    submit.textContent = register ? "Créer mon compte" : "Se connecter";
    $("switch-text").textContent = register ? "Déjà inscrit ?" : "Pas encore de compte ?";
    $("switch").textContent = register ? "Se connecter" : "Créer un compte";
    setMessage(message, "");
  }

  $("switch").addEventListener("click", () => {
    register = !register;
    history.replaceState(null, "", register ? "#inscription" : location.pathname);
    render();
    $("username").focus();
  });

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const username = $("username").value.trim(), password = $("password").value;
    if (!username || !password || (register && !$("email").value.trim())) {
      return setMessage(message, "Remplissez tous les champs.");
    }
    if (register && password !== $("confirm").value) {
      return setMessage(message, "Les deux mots de passe ne correspondent pas.");
    }
    submit.disabled = true;
    const label = submit.textContent;
    submit.textContent = "Un instant…";
    try {
      const result = register
        ? await api("/api/auth/register", { method: "POST", body: { username, email: $("email").value.trim(), password } })
        : await api("/api/auth/login", { method: "POST", body: { login: username, password } });
      session.token = result.token;
      location.assign("/compte");
    } catch (error) {
      setMessage(message, error.message);
      submit.disabled = false;
      submit.textContent = label;
    }
  });

  render();
  $("username").focus();
}

// ---------- Compte ----------
async function initAccount() {
  const user = await renderNav();
  if (!user) return location.replace("/connexion");

  $("acc-username").textContent = user.username;
  $("acc-email").textContent = user.email;
  show($("account"), true);

  // Boutons « Modifier » : ouvrent ou referment le formulaire de leur ligne.
  document.querySelectorAll("[data-toggle]").forEach((button) => {
    const form = $(button.dataset.toggle);
    button.addEventListener("click", () => {
      const open = form.hidden;
      show(form, open);
      button.textContent = open ? "Annuler" : "Modifier";
      form.reset();
      setMessage(form.querySelector(".message"), "");
      if (open) form.querySelector("input").focus();
    });
  });

  async function submitForm(form, action) {
    const message = form.querySelector(".message"), button = form.querySelector("button[type=submit]");
    button.disabled = true;
    try {
      setMessage(message, await action(), "ok");
      form.querySelectorAll("input").forEach((input) => { input.value = ""; });
    } catch (error) {
      setMessage(message, error.message);
    } finally {
      button.disabled = false;
    }
  }

  $("email-form").addEventListener("submit", (event) => {
    event.preventDefault();
    submitForm(event.target, async () => {
      const email = $("new-email").value.trim(), password = $("email-password").value;
      if (!email || !password) throw new Error("Remplissez tous les champs.");
      const updated = await api("/api/auth/email", { method: "POST", auth: true, body: { email, current_password: password } });
      $("acc-email").textContent = updated.email;
      return "Adresse e-mail modifiée.";
    });
  });

  $("password-form").addEventListener("submit", (event) => {
    event.preventDefault();
    submitForm(event.target, async () => {
      const current = $("current-password").value, next = $("new-password").value;
      if (!current || !next) throw new Error("Remplissez tous les champs.");
      if (next.length < 8) throw new Error("Le nouveau mot de passe doit faire au moins 8 caractères.");
      if (next !== $("confirm-password").value) throw new Error("Les deux mots de passe ne correspondent pas.");
      await api("/api/auth/password", { method: "POST", auth: true, body: { current_password: current, new_password: next } });
      return "Mot de passe modifié.";
    });
  });

  $("logout").addEventListener("click", () => {
    session.token = null;
    location.assign("/");
  });

  setupDownload($("download"));
}

({ home: initHome, auth: initAuth, account: initAccount })[document.body.dataset.page]?.();
