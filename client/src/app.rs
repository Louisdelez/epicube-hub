//! État de l'application et interface.

use std::{
    collections::{HashMap, HashSet},
    future::Future,
    sync::{
        mpsc::{channel, Receiver, Sender},
        Arc,
    },
    time::{Duration, Instant},
};

use eframe::egui::{
    self, Align, Align2, Button, Color32, CornerRadius, CursorIcon, Frame, Label, Layout, Margin,
    ProgressBar, RichText, Sense, Stroke, TextEdit, UiBuilder,
};
use epicube_hub_shared::{
    AuthResponse, GameInfo, GameVersionInfo, HubRelease, LoginRequest, RegisterRequest, User,
    REPORT_CRASH, REPORT_MESSAGE_MAX, REPORT_PROBLEM,
};

use crate::{
    api::{Api, ApiFail, ApiResult, ChatMessage, Friend, FriendList},
    chunks::{self, Control, Order},
    game_auth::{self, GameSession},
    config::{Installed, InstalledGame, Paths, Session, Settings},
    disks::{self, Disk},
    icons::{CLOUD_OFF, DISK, DOWNLOAD, FOLDER, LIBRARY, LOG_OUT, PAUSE, PLAY, REFRESH, SEARCH, SETTINGS, STOP, STORE, USERS},
    installer::{self, Step},
    offline::SavedAccount,
    report, VERSION,
};

const BG: Color32 = Color32::from_rgb(10, 10, 10);
const SURFACE: Color32 = Color32::from_rgb(22, 22, 22);
const RAISED: Color32 = Color32::from_rgb(38, 38, 38);
const BORDER: Color32 = Color32::from_rgb(48, 48, 48);
const TEXT: Color32 = Color32::from_rgb(245, 245, 245);
const MUTED: Color32 = Color32::from_rgb(140, 140, 140);
/// Couleur des actions principales : blanc, avec texte noir.
const ACCENT: Color32 = Color32::from_rgb(245, 245, 245);
const ON_ACCENT: Color32 = Color32::from_rgb(10, 10, 10);

/// Largeur du panneau des amis.
const FRIENDS_W: f32 = 300.0;
/// Rythme des signes de vie, de la liste d'amis et de la conversation ouverte.
const PRESENCE_EVERY: Duration = Duration::from_secs(30);
const FRIENDS_EVERY: Duration = Duration::from_secs(15);
const FRIENDS_OPEN_EVERY: Duration = Duration::from_secs(5);
const CHAT_EVERY: Duration = Duration::from_secs(3);

const CARD_W: f32 = 250.0;
const SIDEBAR_W: f32 = 230.0;
const SETTINGS_W: f32 = 660.0;
const COVER_H: f32 = 132.0;
/// Rayon des coins de toute l'interface (0 = angles droits).
const RADIUS: u8 = 0;

const REFRESH_EVERY: Duration = Duration::from_secs(60);
/// Intervalle entre deux recherches de mise à jour de l'application (GitHub limite le
/// nombre de requêtes sans compte : on reste très en dessous).
const HUB_CHECK_EVERY: Duration = Duration::from_secs(30 * 60);
/// Rythme de relecture des disques, quand l'écran en dépend : on peut en brancher un à tout moment.
const DISKS_EVERY: Duration = Duration::from_secs(3);
/// Hors ligne : intervalle entre deux tentatives de reconnexion au serveur.
const RECONNECT_EVERY: Duration = Duration::from_secs(20);
/// Gros jeu dont la mise à jour automatique a échoué : attente avant de la reprendre, ce qui
/// oblige à relire tout ce qui est déjà téléchargé.
const RESUME_EVERY: Duration = Duration::from_secs(10 * 60);
/// En dessous, une archive n'est sans doute que la liste d'un jeu publié par morceaux.
const SMALL_ARCHIVE: i64 = 5_000_000;

// ---------- Messages renvoyés par les tâches de fond ----------

enum Event {
    Session(ApiResult<User>),
    Auth(ApiResult<AuthResponse>),
    Games(ApiResult<Vec<GameInfo>>),
    /// Avancement d'une installation ou d'une réparation.
    Step { slug: String, step: Step },
    Installed { slug: String, repair: bool, result: anyhow::Result<installer::Done> },
    Uninstalled { slug: String, result: Result<(), String> },
    /// Un téléchargement interrompu a été effacé.
    Discarded { slug: String, result: Result<(), String> },
    /// La session de jeu est prête (ou indisponible) : on peut lancer le jeu.
    GameReady { slug: String, session: Option<GameSession> },
    GameExited { slug: String, ended: report::Ended },
    ReportSent(ApiResult<()>),
    HubLatest(Option<HubRelease>),
    LibraryChanged(ApiResult<()>),
    PasswordChanged(ApiResult<()>),
    Disks(Vec<Disk>),
    UpdateProgress { done: u64, total: u64 },
    UpdateDone(Result<(), String>),
    Friends(ApiResult<FriendList>),
    /// Une demande d'ami a abouti : ce qu'il faut en dire.
    FriendDone(Result<String, String>),
    /// Messages de la conversation avec cet ami, arrivés depuis le dernier connu.
    Messages { with: String, result: ApiResult<Vec<ChatMessage>> },
    MessageSent(ApiResult<()>),
}

/// Envoie des événements à l'interface et la réveille pour qu'elle se redessine.
#[derive(Clone)]
struct Emitter {
    tx: Sender<Event>,
    ctx: egui::Context,
}

impl Emitter {
    fn emit(&self, event: Event) {
        let _ = self.tx.send(event);
        self.ctx.request_repaint();
    }
}

struct Backend {
    rt: tokio::runtime::Runtime,
    emitter: Emitter,
}

impl Backend {
    fn spawn(&self, task: impl Future<Output = Event> + Send + 'static) {
        let emitter = self.emitter.clone();
        self.rt.spawn(async move { emitter.emit(task.await) });
    }
}

// ---------- État ----------

enum Screen {
    Restoring,
    Auth,
    Library,
}

#[derive(Default)]
struct AuthForm {
    register: bool,
    username: String,
    email: String,
    password: String,
    confirm: String,
    server_url: String,
    show_server: bool,
    /// Case « Se souvenir de moi ».
    remember: bool,
    focused_once: bool,
    busy: bool,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Nav {
    Store,
    Library,
    Settings,
}

#[derive(Clone, Copy, PartialEq)]
enum LibFilter {
    All,
    Installed,
    Updates,
}

/// Formulaire de changement de mot de passe (page Paramètres).
#[derive(Default)]
struct PwForm {
    open: bool,
    current: String,
    new: String,
    confirm: String,
    busy: bool,
    /// (succès, message)
    message: Option<(bool, String)>,
}

/// Fenêtre d'envoi d'un rapport : après un plantage, ou à la demande du joueur.
struct ReportForm {
    slug: String,
    version: String,
    /// `REPORT_CRASH` ou `REPORT_PROBLEM`.
    kind: &'static str,
    ended: report::Ended,
    message: String,
    /// Le joueur a déplié le détail de ce qui sera envoyé.
    details: bool,
    busy: bool,
    error: Option<String>,
}

/// Fenêtre d'installation : le jeu demandé et le disque choisi.
struct InstallForm {
    slug: String,
    version: GameVersionInfo,
    /// Dossier de jeux du disque choisi, comme `Disk::library`.
    library: Option<std::path::PathBuf>,
}

enum Op {
    Downloading { done: u64, total: u64 },
    Extracting,
    /// Gros jeu : relecture des fichiers déjà là.
    Checking { done: u64, total: u64 },
    /// Gros jeu : téléchargement de ce qui manque, que l'on peut mettre en pause.
    Fetching { done: u64, total: u64, rate: Rate },
    Uninstalling,
}

/// Vitesse d'un téléchargement, lissée sur quelques secondes.
struct Rate {
    at: Instant,
    done: u64,
    speed: f64,
}

impl Rate {
    fn new(done: u64) -> Self {
        Self { at: Instant::now(), done, speed: 0.0 }
    }

    fn update(&mut self, done: u64) {
        let elapsed = self.at.elapsed().as_secs_f64();
        if elapsed < 1.0 {
            return;
        }
        let now = done.saturating_sub(self.done) as f64 / elapsed;
        let speed = if self.speed == 0.0 { now } else { self.speed * 0.7 + now * 0.3 };
        *self = Self { at: Instant::now(), done, speed };
    }
}

enum UpdateState {
    None,
    Available(HubRelease),
    Downloading { done: u64, total: u64 },
}

pub struct HubApp {
    paths: Paths,
    settings: Settings,
    backend: Backend,
    rx: Receiver<Event>,
    api: Api,
    screen: Screen,
    form: AuthForm,
    user: Option<User>,
    games: Vec<GameInfo>,
    games_loaded: bool,
    loading_games: bool,
    last_refresh: Instant,
    last_hub_check: Instant,
    /// Jeu dont la fiche détaillée est ouverte.
    selected: Option<String>,
    nav: Nav,
    lib_filter: LibFilter,
    pw: PwForm,
    /// Vrai une fois la version d'Epicube Hub vérifiée auprès du serveur.
    hub_checked: bool,
    search: String,
    installed: Installed,
    /// Disques où installer des jeux. Vide tant qu'ils n'ont pas été lus.
    disks: Vec<Disk>,
    last_disks: Instant,
    /// Jeux installés sur un disque débranché.
    unplugged: HashSet<String>,
    /// Installation demandée : le joueur choisit le disque.
    install_form: Option<InstallForm>,
    ops: HashMap<String, Op>,
    /// De quoi mettre en pause ou arrêter les installations en cours.
    controls: HashMap<String, Arc<Control>>,
    /// Ce que le disque dit de chaque jeu : installé par morceaux, interrompu…
    locals: HashMap<String, chunks::Local>,
    /// Mises à jour automatiques suspendues, jusqu'à quand (`None` : jusqu'à la fermeture, le
    /// joueur les a arrêtées).
    held: HashMap<String, Option<Instant>>,
    running: HashSet<String>,
    confirm_uninstall: Option<String>,
    /// Case « supprimer aussi mes sauvegardes » de la fenêtre de désinstallation.
    uninstall_wipe: bool,
    notice: Option<String>,
    update: UpdateState,
    /// Rapport en cours de rédaction.
    report: Option<ReportForm>,
    /// Amis : le panneau, la liste, et la conversation ouverte.
    friends_open: bool,
    friends: FriendList,
    friend_input: String,
    friends_note: Option<String>,
    chat_with: Option<Friend>,
    chat: Vec<ChatMessage>,
    chat_input: String,
    last_friends: Instant,
    last_presence: Instant,
    last_chat: Instant,
    /// Aide au développement : ami dont la conversation s'ouvre au démarrage.
    demo_chat: Option<String>,
    /// Compte gardé sur cet ordinateur (« Se souvenir de moi »), pour le mode hors ligne.
    account: Option<SavedAccount>,
    /// Mode hors ligne : le serveur ne répond pas, on joue aux jeux installés.
    offline: bool,
    /// Connexion faite hors ligne avec le mot de passe : il sert à rouvrir une vraie session
    /// dès que le serveur répond. Gardé en mémoire seulement.
    offline_password: Option<String>,
    last_reconnect: Instant,
    /// Aide au développement : EPICUBE_HUB_CAPTURE=fichier.ppm enregistre une capture de la
    /// fenêtre quelques secondes après le démarrage.
    capture: Option<(std::path::PathBuf, Instant, bool)>,
    /// Avertissement avant de lancer un jeu en alpha : le jeu, et la case « ne plus afficher ».
    alpha_notice: Option<(String, bool)>,
}

impl HubApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_theme(&cc.egui_ctx);

        let paths = Paths::new();
        let settings = Settings::load(&paths);
        // Sans « Se souvenir de moi », aucune session n'est reprise.
        let session = if settings.remember_me { Session::load(&paths) } else { Session::default() };
        let (tx, rx) = channel();
        let backend = Backend {
            rt: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("runtime tokio"),
            emitter: Emitter {
                tx,
                ctx: cc.egui_ctx.clone(),
            },
        };
        let api = Api::restore(&settings.server_url, session.clone(), &paths);

        let mut app = Self {
            installed: Installed::load(&paths),
            form: AuthForm {
                server_url: settings.server_url.clone(),
                remember: settings.remember_me,
                username: if settings.remember_me { settings.last_login.clone() } else { String::new() },
                ..Default::default()
            },
            account: SavedAccount::load(&paths),
            offline: false,
            offline_password: None,
            last_reconnect: Instant::now(),
            // Aide au développement : EPICUBE_HUB_OUVRIR=alpha:jeu ouvre l'avertissement alpha de ce jeu.
            alpha_notice: std::env::var("EPICUBE_HUB_OUVRIR").ok().and_then(|v| v.strip_prefix("alpha:").map(|s| (s.to_string(), false))),
            capture: std::env::var_os("EPICUBE_HUB_CAPTURE").map(|p| (p.into(), Instant::now(), false)),
            screen: Screen::Auth,
            paths,
            settings,
            backend,
            rx,
            api,
            user: None,
            games: Vec::new(),
            games_loaded: false,
            loading_games: false,
            last_refresh: Instant::now(),
            last_hub_check: Instant::now(),
            selected: None,
            // Aide au développement : EPICUBE_HUB_OUVRIR=parametres ouvre cette page au démarrage.
            nav: if std::env::var("EPICUBE_HUB_OUVRIR").is_ok_and(|v| v == "parametres") { Nav::Settings } else { Nav::Library },
            lib_filter: LibFilter::All,
            pw: PwForm::default(),
            hub_checked: false,
            search: String::new(),
            disks: Vec::new(),
            last_disks: Instant::now() - DISKS_EVERY,
            unplugged: HashSet::new(),
            install_form: None,
            ops: HashMap::new(),
            controls: HashMap::new(),
            locals: HashMap::new(),
            held: HashMap::new(),
            running: HashSet::new(),
            confirm_uninstall: None,
            uninstall_wipe: false,
            notice: None,
            update: UpdateState::None,
            report: None,
            // Aide au développement : EPICUBE_HUB_OUVRIR=amis ouvre le panneau des amis au démarrage.
            friends_open: std::env::var("EPICUBE_HUB_OUVRIR").is_ok_and(|v| v.starts_with("amis")),
            demo_chat: std::env::var("EPICUBE_HUB_OUVRIR").ok().and_then(|v| v.strip_prefix("amis:").map(str::to_string)),
            friends: FriendList::default(),
            friend_input: String::new(),
            friends_note: None,
            chat_with: None,
            chat: Vec::new(),
            chat_input: String::new(),
            last_friends: Instant::now() - FRIENDS_EVERY,
            last_presence: Instant::now() - PRESENCE_EVERY,
            last_chat: Instant::now(),
        };

        app.refresh_locals();
        app.check_hub_update();
        if session.token.is_some() {
            app.screen = Screen::Restoring;
            let api = app.api.clone();
            app.backend
                .spawn(async move { Event::Session(api.me().await) });
        }
        app
    }

    // ---------- Actions ----------

    /// Cherche une nouvelle version d'Epicube Hub dans les releases GitHub. Si GitHub ne
    /// répond pas, on demande au serveur Epicube Hub, qui suit les mêmes releases.
    fn check_hub_update(&mut self) {
        self.last_hub_check = Instant::now();
        let api = self.api.clone();
        self.backend.spawn(async move {
            let release = match api.hub_latest_github().await {
                Ok(release) => release,
                Err(_) => api.hub_latest().await.ok().flatten(),
            };
            Event::HubLatest(release)
        });
    }

    fn submit_auth(&mut self) {
        let f = &mut self.form;
        if f.busy {
            return;
        }
        if f.register && f.password != f.confirm {
            f.error = Some("Les deux mots de passe ne correspondent pas.".into());
            return;
        }
        if f.username.trim().is_empty() || f.password.is_empty() {
            f.error = Some("Remplissez tous les champs.".into());
            return;
        }
        f.busy = true;
        f.error = None;

        // L'adresse du serveur peut avoir été modifiée sur l'écran de connexion.
        let url = crate::server_defaults::normalize_server_url(&f.server_url);
        f.server_url = url.clone();
        if !url.is_empty() && url != self.settings.server_url {
            self.settings.server_url = url;
            self.settings.save(&self.paths);
        }
        if self.settings.remember_me != f.remember {
            self.settings.remember_me = f.remember;
            self.settings.save(&self.paths);
        }
        self.api = Api::new(&self.settings.server_url, None);

        let api = self.api.clone();
        if f.register {
            let req = RegisterRequest {
                username: f.username.trim().into(),
                email: f.email.trim().into(),
                password: f.password.clone(),
            };
            self.backend
                .spawn(async move { Event::Auth(api.register(&req).await) });
        } else {
            let req = LoginRequest {
                login: f.username.trim().into(),
                password: f.password.clone(),
            };
            self.backend
                .spawn(async move { Event::Auth(api.login(&req).await) });
        }
    }

    fn refresh_friends(&mut self) {
        self.last_friends = Instant::now();
        let api = self.api.clone();
        self.backend.spawn(async move { Event::Friends(api.friends().await) });
    }

    /// Lance une demande au sujet d'un ami, puis relit la liste ; `done` est ce qu'on en dira.
    fn friend_action<F>(&mut self, done: String, action: impl FnOnce(Api) -> F + Send + 'static)
    where
        F: Future<Output = ApiResult<()>> + Send,
    {
        let api = self.api.clone();
        self.backend.spawn(async move { Event::FriendDone(action(api).await.map(|_| done).map_err(|e| e.message)) });
    }

    fn ask_friend(&mut self) {
        let name = self.friend_input.trim().to_string();
        if name.is_empty() {
            return;
        }
        self.friend_input.clear();
        let api = self.api.clone();
        self.backend.spawn(async move { Event::FriendDone(api.ask_friend(&name).await.map(|n| format!("Demande envoyée à {n}.")).map_err(|e| e.message)) });
    }

    fn open_chat(&mut self, friend: &Friend) {
        self.chat_with = Some(friend.clone());
        self.chat.clear();
        self.chat_input.clear();
        self.poll_chat();
    }

    /// Demande ce qui est arrivé dans la conversation ouverte depuis le dernier message connu.
    fn poll_chat(&mut self) {
        let Some(friend) = &self.chat_with else { return };
        self.last_chat = Instant::now();
        let (api, id, after) = (self.api.clone(), friend.id.clone(), self.chat.last().map_or(0, |m| m.id));
        self.backend.spawn(async move {
            let result = api.messages(&id, after).await;
            Event::Messages { with: id, result }
        });
    }

    fn send_chat(&mut self) {
        let (Some(friend), body) = (&self.chat_with, self.chat_input.trim().to_string()) else { return };
        if body.is_empty() {
            return;
        }
        self.chat_input.clear();
        let (api, id) = (self.api.clone(), friend.id.clone());
        self.backend.spawn(async move { Event::MessageSent(api.send_message(&id, &body).await) });
    }

    /// Le panneau des amis, à droite : la liste, ou la conversation ouverte.
    fn friends_panel(&mut self, ui: &mut egui::Ui) {
        if !self.friends_open {
            return;
        }
        egui::Panel::right("friends")
            .exact_size(FRIENDS_W)
            .resizable(false)
            .frame(Frame::new().fill(SURFACE).inner_margin(Margin::symmetric(16, 18)))
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                if self.chat_with.is_some() {
                    self.chat_view(ui);
                } else {
                    self.friends_view(ui);
                }
            });
    }

    fn friends_view(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Amis").size(18.0).strong().color(TEXT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(Button::new(RichText::new("Fermer").color(MUTED)).frame(false)).clicked() {
                    self.friends_open = false;
                }
            });
        });
        ui.add_space(6.0);
        // Ajouter un ami par son pseudo.
        ui.horizontal(|ui| {
            let field = ui.add(TextEdit::singleline(&mut self.friend_input).hint_text(RichText::new("Pseudo d'un ami").color(MUTED)).desired_width(170.0).margin(Margin::symmetric(10, 8)));
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if action_button(ui, "Ajouter", ACCENT, ON_ACCENT, egui::vec2(76.0, 34.0), true).clicked() || enter {
                self.ask_friend();
            }
        });
        if let Some(note) = &self.friends_note {
            ui.label(RichText::new(note).small().color(MUTED));
        }
        ui.add_space(8.0);
        let list = self.friends.clone();
        let mut open: Option<Friend> = None;
        // (compte, accepter ?) ; accepter = None : retirer, refuser ou annuler.
        let mut decided: Option<(Friend, bool)> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if !list.received.is_empty() {
                section(ui, &format!("Demandes reçues ({})", list.received.len()));
                for f in &list.received {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&f.username).color(TEXT));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(Button::new(RichText::new("Refuser").color(MUTED)).frame(false)).clicked() {
                                decided = Some((f.clone(), false));
                            }
                            if ui.add(Button::new(RichText::new("Accepter").color(TEXT))).clicked() {
                                decided = Some((f.clone(), true));
                            }
                        });
                    });
                }
                ui.add_space(8.0);
            }
            let online = list.friends.iter().filter(|f| f.online).count();
            section(ui, &format!("Mes amis ({online} en ligne sur {})", list.friends.len()));
            if list.friends.is_empty() {
                ui.label(RichText::new("Ajoutez un ami par son pseudo : il verra votre demande dans Epicube Hub ou dans le jeu.").small().color(MUTED));
            }
            for f in &list.friends {
                let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 44.0), Sense::click());
                let hovered = response.hovered();
                if hovered {
                    ui.painter().rect_filled(rect, CornerRadius::same(RADIUS), RAISED);
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                // Pastille : pleine en ligne, creuse hors ligne.
                let dot = egui::pos2(rect.left() + 14.0, rect.center().y);
                if f.online {
                    ui.painter().circle_filled(dot, 5.0, ACCENT);
                } else {
                    ui.painter().circle_stroke(dot, 4.5, Stroke::new(1.5, MUTED));
                }
                ui.painter().text(egui::pos2(rect.left() + 30.0, rect.top() + 7.0), Align2::LEFT_TOP, &f.username, egui::FontId::proportional(14.5), TEXT);
                ui.painter().text(egui::pos2(rect.left() + 30.0, rect.top() + 25.0), Align2::LEFT_TOP, &f.status, egui::FontId::proportional(11.5), MUTED);
                if f.unread > 0 {
                    // Messages non lus : un rond blanc avec leur nombre.
                    let at = egui::pos2(rect.right() - 18.0, rect.center().y);
                    ui.painter().circle_filled(at, 10.0, ACCENT);
                    ui.painter().text(at, Align2::CENTER_CENTER, f.unread.min(99).to_string(), egui::FontId::proportional(11.5), ON_ACCENT);
                }
                if response.clicked() {
                    open = Some(f.clone());
                }
            }
            if !list.sent.is_empty() {
                ui.add_space(8.0);
                section(ui, &format!("Demandes envoyées ({})", list.sent.len()));
                for f in &list.sent {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&f.username).color(MUTED));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(Button::new(RichText::new("Annuler").color(MUTED)).frame(false)).clicked() {
                                decided = Some((f.clone(), false));
                            }
                        });
                    });
                }
            }
        });
        if let Some(f) = open {
            self.open_chat(&f);
        }
        if let Some((f, accept)) = decided {
            let id = f.id.clone();
            if accept {
                self.friend_action(format!("{} est maintenant votre ami.", f.username), move |api| async move { api.accept_friend(&id).await });
            } else {
                self.friend_action(format!("{} : retiré.", f.username), move |api| async move { api.remove_friend(&id).await });
            }
        }
    }

    fn chat_view(&mut self, ui: &mut egui::Ui) {
        let Some(friend) = self.chat_with.clone() else { return };
        // L'état de l'ami suit la liste, qui se rafraîchit toute seule.
        let status = self.friends.friends.iter().find(|f| f.id == friend.id).map_or(friend.status.clone(), |f| f.status.clone());
        let mut back = false;
        let mut removed = false;
        ui.horizontal(|ui| {
            if ui.add(Button::new(RichText::new("< Amis").color(MUTED)).frame(false)).clicked() {
                back = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(Button::new(RichText::new("Retirer").small().color(MUTED)).frame(false)).on_hover_text("Retirer de mes amis").clicked() {
                    removed = true;
                }
            });
        });
        ui.label(RichText::new(&friend.username).size(18.0).strong().color(TEXT));
        ui.label(RichText::new(status).small().color(MUTED));
        ui.add_space(4.0);
        // La saisie reste en bas ; les messages occupent le reste.
        let mut send = false;
        egui::Panel::bottom("chat_input").frame(Frame::new().fill(SURFACE).inner_margin(Margin { left: 0, right: 0, top: 8, bottom: 0 })).show_separator_line(false).show(ui, |ui| {
            ui.horizontal(|ui| {
                let field = ui.add(TextEdit::singleline(&mut self.chat_input).hint_text(RichText::new("Écrire un message").color(MUTED)).desired_width(ui.available_width() - 84.0).margin(Margin::symmetric(10, 8)));
                if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    send = true;
                    field.request_focus();
                }
                if action_button(ui, "Envoyer", ACCENT, ON_ACCENT, egui::vec2(76.0, 34.0), true).clicked() {
                    send = true;
                }
            });
        });
        egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            if self.chat.is_empty() {
                ui.label(RichText::new("Aucun message pour le moment.").small().color(MUTED));
            }
            for m in &self.chat {
                // Les miens à droite, en clair ; les siens à gauche.
                let layout = if m.mine { Layout::right_to_left(Align::Min) } else { Layout::left_to_right(Align::Min) };
                ui.with_layout(layout, |ui| {
                    let (fill, color) = if m.mine { (ACCENT, ON_ACCENT) } else { (RAISED, TEXT) };
                    Frame::new().fill(fill).corner_radius(CornerRadius::same(RADIUS)).inner_margin(Margin::symmetric(10, 7)).show(ui, |ui| {
                        ui.set_max_width(FRIENDS_W - 90.0);
                        ui.add(Label::new(RichText::new(&m.body).color(color)).wrap());
                    });
                });
            }
        });
        if send {
            self.send_chat();
        }
        if back {
            self.chat_with = None;
            self.refresh_friends();
        }
        if removed {
            let id = friend.id.clone();
            self.chat_with = None;
            self.friend_action(format!("{} : retiré.", friend.username), move |api| async move { api.remove_friend(&id).await });
        }
    }

    fn logout(&mut self, message: Option<String>) {
        let api=self.api.disconnect();
        // On n'est plus en ligne pour ses amis.
        let gone = self.api.clone();
        self.backend.rt.spawn(async move { let _ = gone.presence(true).await; });
        self.friends_open = false;
        self.friends = FriendList::default();
        self.chat_with = None;
        self.chat.clear();
        self.backend.rt.spawn(async move { let _=api.logout().await; });
        Session::default().save(&self.paths);
        // Avec « Se souvenir de moi », le compte reste connu de cet ordinateur : on pourra
        // s'y reconnecter (même hors ligne) et les jeux garderont leur session solo.
        if !self.settings.remember_me {
            game_auth::forget(&self.paths);
            SavedAccount::forget(&self.paths);
            self.account = None;
            self.form.username.clear();
        }
        self.offline = false;
        self.offline_password = None;
        self.api = Api::new(&self.settings.server_url, None);
        self.user = None;
        self.games.clear();
        self.games_loaded = false;
        self.selected = None;
        self.pw = PwForm::default();
        self.nav = Nav::Library;
        self.search.clear();
        self.form.password.clear();
        self.form.confirm.clear();
        self.form.busy = false;
        self.form.focused_once = false;
        self.form.error = message;
        self.screen = Screen::Auth;
    }

    /// Passe en mode hors ligne : on garde le compte et les jeux connus, on peut jouer aux
    /// jeux installés, et l'on retente la connexion régulièrement.
    fn enter_offline(&mut self, user: User, password: Option<String>) {
        self.offline = true;
        self.offline_password = password;
        self.last_reconnect = Instant::now();
        if self.games.is_empty() {
            self.games = self.account.as_ref().map(|a| a.games.clone()).unwrap_or_default();
        }
        // Un jeu installé dont la fiche n'est pas connue reste jouable.
        for (slug, game) in &self.installed.games {
            if !self.games.iter().any(|g| &g.slug == slug) {
                self.games.push(GameInfo {
                    slug: slug.clone(),
                    name: slug.clone(),
                    description: String::new(),
                    preserve: game.preserve.clone(),
                    owned: true,
                    latest: None,
                });
            }
        }
        self.refresh_locals();
        self.games_loaded = true;
        self.loading_games = false;
        self.user = Some(user);
        self.friends_open = false;
        self.chat_with = None;
        if self.nav == Nav::Store {
            self.nav = Nav::Library;
        }
        self.form.busy = false;
        self.form.password.clear();
        self.form.confirm.clear();
        self.form.error = None;
        self.screen = Screen::Library;
    }

    /// Hors ligne : retente d'ouvrir une vraie session auprès du serveur.
    fn try_reconnect(&mut self) {
        self.last_reconnect = Instant::now();
        let api = self.api.clone();
        if api.has_session() {
            self.backend.spawn(async move { Event::Session(api.me().await) });
        } else if let (Some(password), Some(user)) = (self.offline_password.clone(), self.user.clone()) {
            let req = LoginRequest { login: user.username, password };
            self.backend.spawn(async move { Event::Auth(api.login(&req).await) });
        }
    }

    /// Garde le compte sur cet ordinateur (« Se souvenir de moi »), avec l'empreinte du mot de
    /// passe quand on vient de le saisir.
    fn remember_account(&mut self, user: &User, password: Option<&str>) {
        if !self.settings.remember_me {
            return;
        }
        let server = self.settings.server_url.clone();
        let mut account = match self.account.take() {
            Some(a) if a.user.id == user.id && a.server_url == server => a,
            _ => SavedAccount::new(user.clone(), &server),
        };
        account.user = user.clone();
        if let Some(password) = password.filter(|p| !p.is_empty()) {
            account.set_password(password);
        }
        account.save(&self.paths);
        self.account = Some(account);
    }

    fn refresh_games(&mut self) {
        if self.loading_games {
            return;
        }
        self.loading_games = true;
        self.last_refresh = Instant::now();
        let api = self.api.clone();
        self.backend
            .spawn(async move { Event::Games(api.games().await) });
    }

    /// Emplacements d'un jeu, sur le disque où il est installé (ou en train de l'être).
    fn paths_of(&self, slug: &str) -> Paths {
        self.paths.in_library(self.installed.library(slug))
    }

    /// Relit les disques en arrière-plan : l'un d'eux peut être en veille.
    fn refresh_disks(&mut self) {
        self.last_disks = Instant::now();
        let (paths, rt) = (self.paths.clone(), self.backend.rt.handle().clone());
        self.backend.spawn(async move {
            Event::Disks(rt.spawn_blocking(move || disks::list(&paths)).await.unwrap_or_default())
        });
    }

    /// Suit les disques branchés et débranchés tant que l'écran en dépend.
    fn watch_disks(&mut self, ctx: &egui::Context) {
        let shown = self.nav == Nav::Settings || self.install_form.is_some();
        if !shown && self.unplugged.is_empty() {
            return;
        }
        if self.last_disks.elapsed() >= DISKS_EVERY {
            self.last_disks = Instant::now();
            self.refresh_locals();
            if shown {
                self.refresh_disks();
            }
        }
        ctx.request_repaint_after(DISKS_EVERY);
    }

    /// Première installation d'un jeu : le joueur choisit d'abord le disque.
    fn ask_install(&mut self, slug: &str, version: GameVersionInfo) {
        let library = self.settings.default_library.clone();
        self.install_form = Some(InstallForm { slug: slug.into(), version, library });
        self.refresh_disks();
    }

    /// Installe un jeu dans le dossier de jeux `library` (`None` : celui de l'application).
    fn install_in(&mut self, slug: &str, version: GameVersionInfo, library: Option<std::path::PathBuf>) {
        // Retenu tout de suite : une installation interrompue reprend sur le même disque.
        match library {
            Some(library) => self.installed.started.insert(slug.into(), library),
            None => self.installed.started.remove(slug),
        };
        self.installed.save(&self.paths);
        self.install(slug, version);
    }

    /// Installe, met à jour ou reprend un jeu, là où il est déjà.
    fn install(&mut self, slug: &str, version: GameVersionInfo) {
        if self.ops.contains_key(slug) || self.is_unplugged(slug) {
            return;
        }
        self.notice = None;
        self.held.remove(slug);
        let (control, on_step) = self.start_op(slug, Op::Downloading { done: 0, total: version.size_bytes as u64 });
        // Éléments à conserver : ceux annoncés par le serveur, sinon ceux de l'installation actuelle.
        let preserve: Vec<String> = self
            .games
            .iter()
            .find(|g| g.slug == slug)
            .map(|g| g.preserve.clone())
            .or_else(|| self.installed.games.get(slug).map(|i| i.preserve.clone()))
            .unwrap_or_default();
        // Sauvegardes laissées sur un autre disque : seulement si le jeu n'est pas déjà installé.
        let elsewhere = if self.installed.games.contains_key(slug) {
            Vec::new()
        } else {
            self.disks.iter().map(|d| d.folder.clone()).collect()
        };
        let (api, paths, slug) = (self.api.clone(), self.paths_of(slug), slug.to_string());
        self.backend.spawn(async move {
            let result = installer::install_game(&api, &paths, &slug, &version, &preserve, elsewhere, control, on_step).await;
            Event::Installed { slug, repair: false, result }
        });
    }

    /// Enregistre une opération qui peut durer : de quoi la suivre, et de quoi l'arrêter.
    fn start_op(&mut self, slug: &str, op: Op) -> (Arc<Control>, installer::Report) {
        let control = Arc::new(Control::new());
        self.ops.insert(slug.into(), op);
        self.controls.insert(slug.into(), control.clone());
        let (emitter, slug) = (self.backend.emitter.clone(), slug.to_string());
        (control, Arc::new(move |step| emitter.emit(Event::Step { slug: slug.clone(), step })))
    }

    /// Relit un jeu installé par morceaux et ne retélécharge que ce qui est abîmé.
    fn repair(&mut self, slug: &str) {
        let Some(game) = self.installed.games.get(slug).cloned() else { return };
        if self.ops.contains_key(slug) || self.running.contains(slug) || self.is_unplugged(slug) {
            return;
        }
        self.notice = None;
        let (control, on_step) = self.start_op(slug, Op::Checking { done: 0, total: 0 });
        let (paths, slug) = (self.paths_of(slug), slug.to_string());
        self.backend.spawn(async move {
            let result = installer::repair_game(&paths, &slug, &game, control, on_step).await;
            Event::Installed { slug, repair: true, result }
        });
    }

    /// Efface un téléchargement interrompu ; le jeu déjà installé reste intact.
    fn discard(&mut self, slug: &str) {
        self.ops.insert(slug.into(), Op::Uninstalling);
        let (dir, slug) = (self.paths_of(slug).game_dir(slug), slug.to_string());
        let rt = self.backend.rt.handle().clone();
        self.backend.spawn(async move {
            let result = rt
                .spawn_blocking(move || chunks::discard(&dir))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| format!("{e:#}")));
            Event::Discarded { slug, result }
        });
    }

    fn local(&self, slug: &str) -> chunks::Local {
        self.locals.get(slug).copied().unwrap_or_default()
    }

    /// Relit sur le disque où en est chaque jeu. Gardé en mémoire : l'écran en a besoin à chaque image.
    fn refresh_locals(&mut self) {
        let slugs = self.games.iter().map(|g| &g.slug).chain(self.installed.games.keys());
        self.locals = slugs.map(|s| (s.clone(), chunks::local(&self.paths_of(s).game_dir(s)))).collect();
        let missing = self.installed.games.iter().filter(|(_, game)| game.unplugged());
        self.unplugged = missing.map(|(slug, _)| slug.clone()).collect();
    }

    /// Vrai, en le disant au joueur, si ce jeu est sur un disque débranché.
    fn is_unplugged(&mut self, slug: &str) -> bool {
        let Some(library) = self.installed.games.get(slug).filter(|g| g.unplugged()).and_then(|g| g.library.as_ref()) else {
            return false;
        };
        self.notice = Some(format!("Branchez le disque « {} » : ce jeu y est installé.", disks::label(library)));
        self.unplugged.insert(slug.into());
        true
    }

    /// Faux si le joueur a arrêté cette mise à jour, ou si elle vient d'échouer.
    fn auto_update_allowed(&self, slug: &str) -> bool {
        self.held.get(slug).is_none_or(|until| until.is_some_and(|t| Instant::now() >= t))
    }

    /// `wipe` supprime aussi les sauvegardes et réglages du jeu.
    fn uninstall(&mut self, slug: &str, wipe: bool) {
        // Disque débranché : on ne peut qu'oublier le jeu, ses fichiers restent là-bas.
        if self.installed.games.get(slug).is_some_and(InstalledGame::unplugged) {
            self.installed.games.remove(slug);
            self.installed.save(&self.paths);
            self.refresh_locals();
            return;
        }
        self.ops.insert(slug.into(), Op::Uninstalling);
        let preserve = self
            .installed
            .games
            .get(slug)
            .map(|i| i.preserve.clone())
            .unwrap_or_default();
        let (paths, slug) = (self.paths_of(slug), slug.to_string());
        let rt = self.backend.rt.handle().clone();
        self.backend.spawn(async move {
            let s = slug.clone();
            let result = rt
                .spawn_blocking(move || installer::uninstall_game(&paths, &s, &preserve, wipe))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| format!("{e:#}")));
            Event::Uninstalled { slug, result }
        });
    }

    fn add_to_library(&mut self, slug: &str) {
        // Mise à jour immédiate de l'affichage ; le serveur confirme ensuite.
        if let Some(game) = self.games.iter_mut().find(|g| g.slug == slug) {
            game.owned = true;
        }
        let (api, slug) = (self.api.clone(), slug.to_string());
        self.backend
            .spawn(async move { Event::LibraryChanged(api.add_to_library(&slug).await) });
    }

    fn remove_from_library(&mut self, slug: &str) {
        if let Some(game) = self.games.iter_mut().find(|g| g.slug == slug) {
            game.owned = false;
        }
        let (api, slug) = (self.api.clone(), slug.to_string());
        self.backend
            .spawn(async move { Event::LibraryChanged(api.remove_from_library(&slug).await) });
    }

    fn submit_password(&mut self) {
        let f = &mut self.pw;
        if f.busy {
            return;
        }
        if f.new.len() < 8 {
            f.message = Some((false, "Le nouveau mot de passe doit faire au moins 8 caractères.".into()));
            return;
        }
        if f.new != f.confirm {
            f.message = Some((false, "Les deux mots de passe ne correspondent pas.".into()));
            return;
        }
        f.busy = true;
        f.message = None;
        let (api, current, new) = (self.api.clone(), f.current.clone(), f.new.clone());
        self.backend
            .spawn(async move { Event::PasswordChanged(api.change_password(current, new).await) });
    }

    /// Lance un jeu. On obtient d'abord la session de jeu du compte, pour que le joueur
    /// y soit connecté sans rien saisir.
    fn play(&mut self, slug: &str) {
        if !self.can_start(slug) {
            return;
        }
        // Jeu en alpha : on prévient d'abord, sauf si le joueur a demandé à ne plus le voir.
        if stage(slug) == Stage::Alpha && !self.settings.alpha_notice_hidden.iter().any(|s| s == slug) {
            self.alpha_notice = Some((slug.to_string(), false));
            return;
        }
        self.start_game(slug);
    }

    fn can_start(&mut self, slug: &str) -> bool {
        if self.running.contains(slug) || self.ops.contains_key(slug) || !self.installed.games.contains_key(slug) {
            return false;
        }
        if self.is_unplugged(slug) {
            return false;
        }
        if self.local(slug).broken {
            self.notice = Some("La dernière mise à jour n'est pas terminée : reprenez-la avant de jouer.".into());
            return false;
        }
        true
    }

    fn start_game(&mut self, slug: &str) {
        if !self.can_start(slug) {
            return;
        }
        self.notice = None;
        // Marqué « en cours » tout de suite : un double clic ne lance pas le jeu deux fois.
        self.running.insert(slug.into());
        let (api, paths, slug) = (self.api.clone(), self.paths.clone(), slug.to_string());
        let user_id = self.user.as_ref().map(|u| u.id);
        self.backend.spawn(async move {
            let session = match user_id {
                Some(id) => game_auth::obtain(&api, &paths, id).await,
                None => None,
            };
            Event::GameReady { slug, session }
        });
    }

    /// Signale au serveur ce qui arrive à un jeu (installation, mise à jour, lancement…), pour les
    /// statistiques de l'administration. Sans connexion, tant pis : rien n'est retenté.
    fn track(&self, event: &'static str, slug: &str, version: &str) {
        let (api, slug, version) = (self.api.clone(), slug.to_string(), version.to_string());
        self.backend.rt.spawn(async move {
            let _ = api.track(event, &slug, &version).await;
        });
    }

    fn launch(&mut self, slug: &str, session: Option<GameSession>) {
        let Some(game) = self.installed.games.get(slug) else {
            self.running.remove(slug);
            return;
        };
        // Le jeu reçoit le compte du joueur, et l'adresse du Hub pour sa bibliothèque de mods.
        let mut env: Vec<(&str, &str)> = session.as_ref().map(|s| s.env().to_vec()).unwrap_or_default();
        env.push((game_auth::HUB_ENV, self.settings.server_url.as_str()));
        let paths = self.paths_of(slug);
        match installer::launch_game(&paths, slug, game, &env) {
            Ok(mut child) => {
                self.track("launch", slug, &game.version);
                if self.settings.minimize_on_launch {
                    self.backend
                        .emitter
                        .ctx
                        .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
                let (emitter, slug) = (self.backend.emitter.clone(), slug.to_string());
                let (game, started) = (game.clone(), std::time::SystemTime::now());
                std::thread::spawn(move || {
                    let status = child.wait().ok();
                    let ended = report::collect(&paths, &slug, &game, started, status);
                    emitter.emit(Event::GameExited { slug, ended });
                });
            }
            Err(e) => {
                self.running.remove(slug);
                self.notice = Some(format!("{e:#}"));
            }
        }
    }

    fn open_report(&mut self, slug: &str, kind: &'static str, ended: report::Ended) {
        let Some(game) = self.installed.games.get(slug) else {
            return;
        };
        self.report = Some(ReportForm {
            slug: slug.to_string(),
            version: game.version.clone(),
            kind,
            ended,
            message: String::new(),
            details: false,
            busy: false,
            error: None,
        });
    }

    /// Le joueur signale lui-même un problème : on joint ce qu'on sait de sa dernière partie.
    fn report_problem(&mut self, slug: &str) {
        let Some(game) = self.installed.games.get(slug) else {
            return;
        };
        let ended = report::last_run(&self.paths_of(slug), slug, game);
        self.open_report(slug, REPORT_PROBLEM, ended);
    }

    fn submit_report(&mut self) {
        let Some(form) = &mut self.report else {
            return;
        };
        if form.busy {
            return;
        }
        if form.kind == REPORT_PROBLEM && form.message.trim().is_empty() {
            form.error = Some("Décrivez le problème en quelques mots.".into());
            return;
        }
        form.busy = true;
        form.error = None;
        let request = report::build(&form.slug, &form.version, form.kind, &form.ended, &form.message);
        let api = self.api.clone();
        self.backend
            .spawn(async move { Event::ReportSent(api.send_report(&request).await) });
    }

    /// Installe la nouvelle version d'Epicube Hub sans rien demander, quand c'est possible
    /// sans rien interrompre. Sinon, le bouton de mise à jour reste proposé.
    fn auto_update_hub(&mut self) {
        let UpdateState::Available(release) = &self.update else {
            return;
        };
        let idle = self.running.is_empty() && self.ops.is_empty();
        // Une seule tentative automatique par version : si elle n'a pas abouti, on ne
        // recommence pas en boucle à chaque démarrage.
        let already_tried = self.settings.last_auto_update.as_deref() == Some(release.version.as_str());
        if !idle || already_tried || !installer::can_self_update() {
            return;
        }
        let release = release.clone();
        self.settings.last_auto_update = Some(release.version.clone());
        self.settings.save(&self.paths);
        self.start_self_update(release);
    }

    fn start_self_update(&mut self, release: HubRelease) {
        // Installation gérée par le système : on renvoie vers la page de téléchargement.
        if !installer::can_self_update() {
            open_url(crate::RELEASES_URL);
            return;
        }
        self.update = UpdateState::Downloading { done: 0, total: release.size_bytes as u64 };
        let (api, paths) = (self.api.clone(), self.paths.clone());
        let emitter = self.backend.emitter.clone();
        self.backend.spawn(async move {
            let result = installer::self_update(&api, &paths, &release, move |done, total| {
                emitter.emit(Event::UpdateProgress { done, total })
            })
            .await
            .map_err(|e| format!("{e:#}"));
            Event::UpdateDone(result)
        });
    }

    // ---------- Événements ----------

    fn handle_events(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Friends(Ok(list)) => {
                    self.friends = list;
                    // Aide au développement : EPICUBE_HUB_OUVRIR=amis:Pseudo ouvre la conversation avec cet ami.
                    if let Some(name) = self.demo_chat.take() {
                        match self.friends.friends.iter().find(|f| f.username == name).cloned() {
                            Some(f) => self.open_chat(&f),
                            None => self.demo_chat = Some(name),
                        }
                    }
                }
                Event::Friends(Err(_)) => {}
                Event::FriendDone(result) => {
                    self.friends_note = Some(result.unwrap_or_else(|e| e));
                    self.refresh_friends();
                }
                Event::Messages { with, result } => {
                    // Une réponse arrivée après qu'on a changé de conversation ne compte plus.
                    if let (Ok(new), true) = (result, self.chat_with.as_ref().is_some_and(|f| f.id == with)) {
                        let last = self.chat.last().map_or(0, |m| m.id);
                        self.chat.extend(new.into_iter().filter(|m| m.id > last));
                    }
                }
                Event::MessageSent(result) => {
                    if let Err(e) = result {
                        self.notice = Some(e.message);
                    }
                    self.poll_chat();
                }
                Event::Session(Ok(user)) => {
                    if self.offline {
                        self.offline = false;
                        self.notice = Some("De nouveau en ligne.".into());
                    }
                    self.remember_account(&user, None);
                    self.user = Some(user);
                    self.screen = Screen::Library;
                    self.loading_games = false;
                    self.refresh_games();
                }
                Event::Session(Err(e)) => {
                    if e.unauthorized {
                        self.logout(Some("Votre session a expiré, reconnectez-vous.".into()));
                    } else if self.offline {
                        // Toujours pas de serveur : on reste hors ligne.
                    } else if let (true, Some(account)) = (e.offline, self.account.clone()) {
                        self.enter_offline(account.user, None);
                    } else {
                        self.form.error = Some(e.message);
                        self.screen = Screen::Auth;
                    }
                }
                Event::Auth(Ok(auth)) => {
                    if auth.verification_required {
                        self.form.busy=false;
                        self.form.error=Some("Compte créé. Confirmez votre e-mail, puis connectez-vous.".into());
                        self.form.password.clear(); self.form.confirm.clear();
                        continue;
                    }
                    let remember = self.settings.remember_me;
                    self.api = self.api.clone().with_auth(&auth, remember.then_some(&self.paths));
                    let password = self.offline_password.take().unwrap_or_else(|| self.form.password.clone());
                    if remember {
                        let login = self.form.username.trim();
                        self.settings.last_login = if login.is_empty() { auth.user.username.clone() } else { login.to_string() };
                        self.remember_account(&auth.user, Some(&password));
                    } else {
                        // Rien ne reste sur cet ordinateur.
                        Session::default().save(&self.paths);
                        SavedAccount::forget(&self.paths);
                        self.account = None;
                        self.settings.last_login.clear();
                    }
                    self.settings.save(&self.paths);
                    if self.offline {
                        self.offline = false;
                        self.notice = Some("De nouveau en ligne.".into());
                    }
                    self.user = Some(auth.user);
                    self.loading_games = false;
                    self.form.busy = false;
                    self.form.password.clear();
                    self.form.confirm.clear();
                    self.screen = Screen::Library;
                    self.refresh_games();
                    // Le serveur a peut-être changé : revérifier la version d'Epicube Hub.
                    self.check_hub_update();
                }
                Event::Auth(Err(e)) => {
                    if self.offline {
                        // Reconnexion automatique : sans serveur, on reste hors ligne ; si le
                        // serveur refuse le mot de passe (changé entre-temps), on se reconnecte.
                        if !e.offline {
                            self.logout(Some(e.message));
                        }
                        continue;
                    }
                    self.form.busy = false;
                    let login = self.form.username.clone();
                    let server = self.settings.server_url.clone();
                    let saved = self.account.clone().filter(|a| a.matches(&login, &server) && a.can_login_offline());
                    self.form.error = Some(match (e.offline, saved) {
                        (true, Some(account)) if !self.form.register => {
                            if account.check_password(&self.form.password) {
                                let password = std::mem::take(&mut self.form.password);
                                self.enter_offline(account.user, Some(password));
                                continue;
                            }
                            "Mot de passe incorrect.".into()
                        }
                        (true, _) => "Impossible de joindre le serveur. Le mode hors ligne n'est possible \
                            qu'après une première connexion en ligne avec « Se souvenir de moi »."
                            .into(),
                        (false, _) => e.message,
                    });
                }
                Event::Games(result) => {
                    self.loading_games = false;
                    match result {
                        Ok(games) => {
                            if self.settings.remember_me {
                                if let Some(account) = &mut self.account {
                                    account.games = games.clone();
                                    account.save(&self.paths);
                                }
                            }
                            self.games = games;
                            self.refresh_locals();
                            self.games_loaded = true;
                            if self.settings.auto_update_games {
                                let outdated: Vec<(String, GameVersionInfo)> = self
                                    .games
                                    .iter()
                                    .filter(|g| self.needs_update(g) && !self.unplugged.contains(&g.slug) && !self.running.contains(&g.slug) && self.auto_update_allowed(&g.slug))
                                    .filter_map(|g| g.latest.clone().map(|l| (g.slug.clone(), l)))
                                    .collect();
                                for (slug, latest) in outdated {
                                    self.install(&slug, latest);
                                }
                            }
                        }
                        Err(ApiFail { unauthorized: true, .. }) => {
                            self.logout(Some("Votre session a expiré, reconnectez-vous.".into()))
                        }
                        // Le serveur ne répond plus : on bascule hors ligne sans rien perdre.
                        Err(ApiFail { offline: true, .. }) if !self.offline => {
                            if let Some(user) = self.user.clone() {
                                self.enter_offline(user, None);
                            }
                        }
                        Err(_) if self.offline => {}
                        Err(e) => self.notice = Some(e.message),
                    }
                }
                Event::Step { slug, step } => {
                    if let Some(op) = self.ops.get_mut(&slug) {
                        match (step, op) {
                            (Step::Fetching { done, total }, Op::Fetching { done: d, total: t, rate }) => {
                                (*d, *t) = (done, total);
                                rate.update(done);
                            }
                            (Step::Fetching { done, total }, op) => *op = Op::Fetching { done, total, rate: Rate::new(done) },
                            (Step::Downloading { done, total }, op) => *op = Op::Downloading { done, total },
                            (Step::Checking { done, total }, op) => *op = Op::Checking { done, total },
                            (Step::Extracting | Step::Placing, op) => *op = Op::Extracting,
                        }
                    }
                }
                Event::Disks(disks) => self.disks = disks,
                Event::Installed { slug, repair, result } => {
                    self.ops.remove(&slug);
                    self.controls.remove(&slug);
                    self.refresh_locals();
                    // Le disque choisi n'est retenu que s'il reste quelque chose à y reprendre.
                    if (result.is_ok() || !self.local(&slug).unfinished) && self.installed.started.remove(&slug).is_some() {
                        self.installed.save(&self.paths);
                    }
                    match result {
                        Ok(done) => {
                            if repair {
                                self.notice = Some(match done.rebuilt {
                                    0 => "Vérification terminée : tous les fichiers sont en bon état.".into(),
                                    1 => "Réparation terminée : 1 fichier remis en état.".into(),
                                    n => format!("Réparation terminée : {n} fichiers remis en état."),
                                });
                            } else {
                                let event = if self.installed.games.contains_key(&slug) { "update" } else { "install" };
                                self.track(event, &slug, &done.game.version);
                            }
                            self.installed.games.insert(slug, done.game);
                            self.installed.save(&self.paths);
                        }
                        // Arrêtée par le joueur : elle reprendra quand il le demandera.
                        Err(e) if e.is::<chunks::Stopped>() => {
                            self.held.insert(slug, None);
                        }
                        Err(e) => {
                            if self.local(&slug).unfinished {
                                self.held.insert(slug, Some(Instant::now() + RESUME_EVERY));
                            }
                            let what = if repair { "Réparation" } else { "Installation" };
                            self.notice = Some(format!("{what} échouée : {e:#}"));
                        }
                    }
                }
                Event::Discarded { slug, result } => {
                    self.ops.remove(&slug);
                    match result {
                        Ok(()) => {
                            self.installed.started.remove(&slug);
                            self.installed.save(&self.paths);
                        }
                        Err(e) => self.notice = Some(format!("Suppression échouée : {e}")),
                    }
                    self.refresh_locals();
                }
                Event::Uninstalled { slug, result } => {
                    self.ops.remove(&slug);
                    self.refresh_locals();
                    match result {
                        Ok(()) => {
                            if let Some(game) = self.installed.games.remove(&slug) {
                                self.track("uninstall", &slug, &game.version);
                            }
                            self.installed.save(&self.paths);
                        }
                        Err(e) => self.notice = Some(format!("Désinstallation échouée : {e}")),
                    }
                }
                Event::GameReady { slug, session } => self.launch(&slug, session),
                Event::GameExited { slug, ended } => {
                    self.running.remove(&slug);
                    // Le jeu s'est arrêté tout seul : on propose d'envoyer un rapport.
                    if ended.failed && self.report.is_none() {
                        self.open_report(&slug, REPORT_CRASH, ended);
                        let ctx = &self.backend.emitter.ctx;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                }
                Event::ReportSent(result) => match result {
                    Ok(()) => {
                        self.report = None;
                        self.notice = Some("Rapport envoyé. Merci !".into());
                    }
                    Err(ApiFail { unauthorized: true, .. }) => {
                        self.report = None;
                        self.logout(Some("Votre session a expiré, reconnectez-vous.".into()));
                    }
                    Err(e) => {
                        if let Some(form) = &mut self.report {
                            form.busy = false;
                            form.error = Some(e.message);
                        }
                    }
                },
                Event::LibraryChanged(result) => {
                    match result {
                        Err(ApiFail { unauthorized: true, .. }) => {
                            self.logout(Some("Votre session a expiré, reconnectez-vous.".into()));
                            continue;
                        }
                        Err(e) => self.notice = Some(e.message),
                        Ok(()) => {}
                    }
                    // Dans tous les cas, on se resynchronise avec le serveur.
                    self.loading_games = false;
                    self.refresh_games();
                }
                Event::PasswordChanged(result) => {
                    self.pw.busy = false;
                    match result {
                        Ok(()) => {
                            self.pw = PwForm {
                                message: Some((true, "Mot de passe modifié.".into())),
                                ..Default::default()
                            };
                        }
                        Err(e) => self.pw.message = Some((false, e.message)),
                    }
                }
                Event::HubLatest(release) => {
                    self.hub_checked = true;
                    if !matches!(self.update, UpdateState::Downloading { .. }) {
                        self.update = match release {
                            Some(r) if is_newer(&r.version) => UpdateState::Available(r),
                            _ => UpdateState::None,
                        };
                        self.auto_update_hub();
                    }
                }
                Event::UpdateProgress { done, total } => {
                    self.update = UpdateState::Downloading { done, total };
                }
                Event::UpdateDone(Ok(())) => installer::restart(),
                Event::UpdateDone(Err(e)) => {
                    // On repropose la mise à jour au prochain contrôle.
                    self.update = UpdateState::None;
                    self.notice = Some(format!("Mise à jour d'Epicube Hub échouée : {e}"));
                    self.check_hub_update();
                }
            }
        }
    }

    // ---------- Interface ----------

    /// Indicateur de mise à jour d'Epicube Hub : bouton, ou progression pendant le téléchargement.
    fn update_control(&mut self, ui: &mut egui::Ui) {
        let mut start = None;
        match &self.update {
            UpdateState::None => {}
            UpdateState::Available(release) => {
                let label = format!("Mettre à jour ({})", release.version);
                let hint = if release.notes.is_empty() {
                    "Installe la nouvelle version et redémarre Epicube Hub".to_string()
                } else {
                    release.notes.clone()
                };
                let width = label.chars().count() as f32 * 7.6 + 32.0;
                let size = egui::vec2(width.min(ui.available_width()), 36.0);
                if action_button(ui, &label, ACCENT, ON_ACCENT, size, true)
                    .on_hover_text(hint)
                    .clicked()
                {
                    start = Some(release.clone());
                }
            }
            UpdateState::Downloading { done, total } => {
                ui.add(
                    ProgressBar::new(fraction(*done, *total))
                        .desired_width(120.0)
                        .desired_height(6.0)
                        .corner_radius(CornerRadius::same(RADIUS))
                        .fill(ACCENT),
                );
                ui.label(RichText::new("Mise à jour d'Epicube Hub…").small().color(MUTED));
            }
        }
        if let Some(release) = start {
            self.start_self_update(release);
        }
    }

    fn auth_screen(&mut self, ui: &mut egui::Ui) {
        let mut submit = false;
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG))
            .show(ui, |ui| {
                // Pied de page discret : version, réglage du serveur, mise à jour éventuelle.
                let full = ui.max_rect();
                let footer = egui::Rect::from_min_max(
                    egui::pos2(full.left(), full.bottom() - 56.0),
                    full.right_bottom(),
                );
                ui.scope_builder(UiBuilder::new().max_rect(footer), |ui| {
                    ui.vertical_centered(|ui| {
                        ui.horizontal(|ui| {
                            let w = if matches!(self.update, UpdateState::None) { 170.0 } else { 380.0 };
                            ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                            ui.label(RichText::new(format!("v{VERSION}")).small().color(MUTED));
                            ui.label(RichText::new("·").small().color(MUTED));
                            let link = ui.add(
                                Label::new(RichText::new("Réglages du serveur").small().color(MUTED))
                                    .sense(Sense::click()),
                            );
                            if link.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                self.form.show_server = !self.form.show_server;
                            }
                            ui.add_space(8.0);
                            self.update_control(ui);
                        });
                    });
                });

                let f = &mut self.form;
                let fields = if f.register { 4.0 } else { 2.0 } + if f.show_server { 1.0 } else { 0.0 };
                let size = egui::vec2(340.0, 290.0 + fields * 56.0);
                let center = egui::pos2(full.center().x, full.center().y - 20.0);
                let rect = egui::Rect::from_center_size(center, size);
                ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 12.0);
                    ui.vertical_centered(|ui| {
                        logo(ui, 52.0);
                        ui.add_space(6.0);
                        let (title, subtitle) = if f.register {
                            ("Créer un compte", "Quelques secondes suffisent.")
                        } else {
                            ("Bon retour", "Connectez-vous pour retrouver vos jeux.")
                        };
                        ui.label(RichText::new(title).size(26.0).strong().color(TEXT));
                        ui.label(RichText::new(subtitle).color(MUTED));
                        ui.label(RichText::new(format!("Serveur : {}", f.server_url)).small().color(MUTED));
                    });
                    ui.add_space(10.0);

                    let mut enter = false;
                    let mut first = true;
                    let mut field = |ui: &mut egui::Ui, hint: &str, value: &mut String, password: bool| {
                        let resp = ui.add(
                            TextEdit::singleline(value)
                                .hint_text(RichText::new(hint).color(MUTED))
                                .password(password)
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(14, 12)),
                        );
                        if first && !f.focused_once {
                            resp.request_focus();
                            f.focused_once = true;
                        }
                        first = false;
                        enter |= resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    };
                    if f.register {
                        field(ui, "Nom d'utilisateur", &mut f.username, false);
                        field(ui, "Adresse e-mail", &mut f.email, false);
                        field(ui, "Mot de passe (8 caractères minimum)", &mut f.password, true);
                        field(ui, "Confirmer le mot de passe", &mut f.confirm, true);
                    } else {
                        field(ui, "Nom d'utilisateur ou e-mail", &mut f.username, false);
                        field(ui, "Mot de passe", &mut f.password, true);
                    }
                    if f.show_server {
                        field(ui, "Adresse du serveur", &mut f.server_url, false);
                    }
                    ui.checkbox(&mut f.remember, RichText::new("Se souvenir de moi").color(TEXT))
                        .on_hover_text(
                            "Reste connecté sur cet ordinateur, et permet de se connecter \
                             sans Internet (mode hors ligne).",
                        );

                    if let Some(err) = &f.error {
                        ui.label(RichText::new(err).color(TEXT));
                    }

                    ui.add_space(4.0);
                    let label = match (f.busy, f.register) {
                        (true, _) => "Un instant…",
                        (false, true) => "Créer mon compte",
                        (false, false) => "Se connecter",
                    };
                    let size = egui::vec2(ui.available_width(), 46.0);
                    if action_button(ui, label, ACCENT, ON_ACCENT, size, !f.busy).clicked() || enter {
                        submit = true;
                    }

                    ui.add_space(4.0);
                    ui.vertical_centered(|ui| {
                        let (question, action) = if f.register {
                            ("Déjà inscrit ?", "Se connecter")
                        } else {
                            ("Pas encore de compte ?", "Créer un compte")
                        };
                        ui.horizontal(|ui| {
                            let w = (question.chars().count() + action.chars().count()) as f32 * 7.4 + 8.0;
                            ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                            ui.label(RichText::new(question).color(MUTED));
                            if ui.link(action).clicked() {
                                f.register = !f.register;
                                f.error = None;
                                f.focused_once = false;
                            }
                        });
                    });
                });
            });
        if submit {
            self.submit_auth();
        }
    }

    fn needs_update(&self, game: &GameInfo) -> bool {
        matches!(
            (self.installed.games.get(&game.slug), &game.latest),
            (Some(i), Some(l)) if i.version != l.version
        )
    }

    /// Un jeu fait partie de la bibliothèque s'il a été obtenu, ou s'il est déjà installé ici.
    fn in_library(&self, game: &GameInfo) -> bool {
        game.owned || self.installed.games.contains_key(&game.slug)
    }

    /// Barre latérale : navigation, lancement rapide, paramètres, version d'Epicube Hub.
    fn sidebar(&mut self, ui: &mut egui::Ui, games: &[GameInfo]) {
        egui::Panel::left("sidebar")
            .exact_size(SIDEBAR_W)
            .resizable(false)
            .frame(Frame::new().fill(SURFACE).inner_margin(Margin::symmetric(0, 20)))
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 2.0);
                ui.horizontal(|ui| {
                    ui.add_space(20.0);
                    logo(ui, 30.0);
                    ui.add_space(4.0);
                    ui.label(RichText::new("Epicube Hub").size(16.0).strong().color(TEXT));
                });
                ui.add_space(24.0);

                let owned = games.iter().filter(|g| self.in_library(g)).count();
                let updates = games.iter().filter(|g| self.needs_update(g)).count();
                if side_item(ui, &format!("{STORE}   Boutique"), None, self.nav == Nav::Store, 42.0).clicked() {
                    self.nav = Nav::Store;
                }
                let badge = match (owned, updates) {
                    (0, _) => None,
                    (n, 0) => Some(n.to_string()),
                    (_, u) => Some(format!("{u} à mettre à jour")),
                };
                if side_item(ui, &format!("{LIBRARY}   Bibliothèque"), badge.as_deref(), self.nav == Nav::Library, 42.0).clicked() {
                    self.nav = Nav::Library;
                }

                let quick: Vec<&GameInfo> = games
                    .iter()
                    .filter(|g| self.installed.games.contains_key(&g.slug))
                    .collect();
                if !quick.is_empty() {
                    ui.add_space(24.0);
                    ui.horizontal(|ui| {
                        ui.add_space(20.0);
                        ui.label(RichText::new("LANCEMENT RAPIDE").small().color(MUTED));
                    });
                    ui.add_space(6.0);
                    for game in quick {
                        let running = self.running.contains(&game.slug);
                        let hint = if running { "En cours d'exécution" } else { "Lancer le jeu" };
                        let badge = running.then_some("en cours");
                        let resp = side_item(ui, &game.name, badge, false, 36.0).on_hover_text(hint);
                        if resp.clicked() && !running && !self.ops.contains_key(&game.slug) {
                            self.play(&game.slug);
                        }
                    }
                }

                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    Frame::new()
                        .inner_margin(Margin { left: 20, right: 20, top: 0, bottom: 0 })
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(8.0, 10.0);
                            ui.label(RichText::new(format!("Version {VERSION}")).small().color(MUTED));
                            if self.offline && offline_badge(ui).clicked() {
                                self.try_reconnect();
                            }
                            self.update_control(ui);
                        });
                    ui.add_space(10.0);
                    if side_item(ui, &format!("{SETTINGS}   Paramètres"), None, self.nav == Nav::Settings, 42.0).clicked() {
                        self.nav = Nav::Settings;
                    }
                });
            });
    }

    fn library_screen(&mut self, ui: &mut egui::Ui) {
        let mut logout = false;
        let mut refresh = false;
        let games = self.games.clone();

        self.sidebar(ui, &games);
        self.friends_panel(ui);

        // Barre du haut : recherche à gauche, profil à droite.
        egui::Panel::top("top_bar")
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(32, 18)))
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if self.nav != Nav::Settings {
                        ui.add(
                            TextEdit::singleline(&mut self.search)
                                .hint_text(RichText::new(format!("{SEARCH}   Rechercher un jeu")).color(MUTED))
                                .desired_width(280.0)
                                .margin(Margin::symmetric(14, 10)),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.set_min_height(38.0);
                        let name = self.user.as_ref().map(|u| u.username.clone()).unwrap_or_default();
                        ui.scope(|ui| {
                            ui.spacing_mut().button_padding = egui::vec2(12.0, 9.0);
                            ui.menu_button(RichText::new(&name).color(TEXT), |ui| {
                                ui.set_min_width(200.0);
                                if let Some(user) = &self.user {
                                    ui.label(RichText::new(&user.email).small().color(MUTED));
                                    ui.separator();
                                }
                                if ui.button(format!("{SETTINGS}   Paramètres")).clicked() {
                                    self.nav = Nav::Settings;
                                    ui.close();
                                }
                                let label = if self.offline { "Réessayer la connexion" } else { "Actualiser" };
                                if ui.button(format!("{REFRESH}   {label}")).clicked() {
                                    refresh = true;
                                    ui.close();
                                }
                                if ui.button(format!("{LOG_OUT}   Se déconnecter")).clicked() {
                                    logout = true;
                                    ui.close();
                                }
                            });
                        });
                        // Amis : le bouton ouvre le panneau ; il porte le nombre de messages et de demandes en attente.
                        let waiting = self.friends.friends.iter().map(|f| f.unread).sum::<i64>() + self.friends.received.len() as i64;
                        let label = if waiting > 0 { format!("{USERS}   Amis ({waiting})") } else { format!("{USERS}   Amis") };
                        if !self.offline { ui.scope(|ui| {
                            ui.spacing_mut().button_padding = egui::vec2(12.0, 9.0);
                            if ui.add(Button::new(RichText::new(label).color(TEXT))).clicked() {
                                self.friends_open = !self.friends_open;
                                if self.friends_open {
                                    self.refresh_friends();
                                }
                            }
                        }); }
                        // Avatar : initiale du nom d'utilisateur.
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), Sense::hover());
                        ui.painter().circle_filled(rect.center(), 18.0, ACCENT);
                        let initial: String = name.chars().take(1).flat_map(|c| c.to_uppercase()).collect();
                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            initial,
                            egui::FontId::proportional(17.0),
                            ON_ACCENT,
                        );
                        if self.loading_games {
                            ui.add_space(8.0);
                            ui.spinner();
                        }
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(Margin { left: 32, right: 12, top: 8, bottom: 0 }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    match self.nav {
                        Nav::Store => self.store_page(ui, &games),
                        Nav::Library => self.library_page(ui, &games),
                        Nav::Settings => self.settings_page(ui, &mut logout),
                    }
                    ui.add_space(32.0);
                });
            });

        let ctx = ui.ctx().clone();
        self.details_modal(&ctx, &games);
        self.install_modal(&ctx, &games);
        self.uninstall_modal(&ctx, &games);
        self.alpha_modal(&ctx, &games);
        self.report_modal(&ctx, &games);
        self.toast(&ctx);

        if logout {
            self.logout(None);
        } else if refresh && self.offline {
            self.try_reconnect();
        } else if refresh {
            self.refresh_games();
            self.check_hub_update();
        }
    }

    fn matches_search(&self, game: &GameInfo) -> bool {
        let query = self.search.trim().to_lowercase();
        query.is_empty() || game.name.to_lowercase().contains(&query)
    }

    /// Boutique : tous les jeux publiés, à ajouter à sa bibliothèque.
    fn store_page(&mut self, ui: &mut egui::Ui, games: &[GameInfo]) {
        if self.offline {
            page_title(ui, "Boutique", 0);
            empty_state(ui, "La boutique n'est pas disponible hors ligne.");
            return;
        }
        let shown: Vec<&GameInfo> = games.iter().filter(|g| self.matches_search(g)).collect();
        page_title(ui, "Boutique", shown.len());
        if shown.is_empty() {
            let text = if !self.games_loaded {
                "Chargement…"
            } else if games.is_empty() {
                "Aucun jeu pour le moment. Ils apparaîtront ici dès leur publication."
            } else {
                "Aucun jeu ne correspond à cette recherche."
            };
            empty_state(ui, text);
            return;
        }
        ui.with_layout(Layout::left_to_right(Align::Min).with_main_wrap(true), |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(20.0, 20.0);
            for game in shown {
                self.store_card(ui, game);
            }
        });
    }

    fn store_card(&mut self, ui: &mut egui::Ui, game: &GameInfo) {
        let slug = game.slug.as_str();
        let owned = self.in_library(game);
        let inner_w = CARD_W - 32.0;
        ui.allocate_ui_with_layout(
            egui::vec2(CARD_W, COVER_H + 124.0),
            Layout::top_down(Align::Min),
            |ui| {
                Frame::new().fill(SURFACE).show(ui, |ui| {
                    ui.set_width(CARD_W);
                    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                    let (rect, cover) =
                        ui.allocate_exact_size(egui::vec2(CARD_W, COVER_H), Sense::click());
                    paint_cover(ui, rect, game, cover.hovered());
                    if cover
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("Voir la fiche du jeu")
                        .clicked()
                    {
                        self.selected = Some(slug.to_string());
                    }
                    Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                        ui.add(
                            Label::new(RichText::new(&game.name).size(17.0).strong().color(TEXT))
                                .truncate(),
                        );
                        let blurb = if game.description.is_empty() {
                            "Gratuit"
                        } else {
                            game.description.as_str()
                        };
                        ui.add(Label::new(RichText::new(blurb).small().color(MUTED)).truncate());
                        ui.add_space(10.0);
                        let size = egui::vec2(inner_w, 40.0);
                        if owned {
                            if action_button(ui, "Dans la bibliothèque", RAISED, TEXT, size, true).clicked() {
                                self.nav = Nav::Library;
                                self.lib_filter = LibFilter::All;
                            }
                        } else if action_button(ui, "Obtenir", ACCENT, ON_ACCENT, size, true).clicked() {
                            self.add_to_library(slug);
                        }
                    });
                });
            },
        );
    }

    /// Bibliothèque : les jeux obtenus, avec leurs actions d'installation et de lancement.
    fn library_page(&mut self, ui: &mut egui::Ui, games: &[GameInfo]) {
        let library: Vec<&GameInfo> = games.iter().filter(|g| self.in_library(g)).collect();
        let updates = library.iter().filter(|g| self.needs_update(g)).count();
        let shown: Vec<&GameInfo> = library
            .iter()
            .copied()
            .filter(|g| match self.lib_filter {
                LibFilter::All => true,
                LibFilter::Installed => self.installed.games.contains_key(&g.slug),
                LibFilter::Updates => self.needs_update(g),
            })
            .filter(|g| self.matches_search(g))
            .collect();

        page_title(ui, "Bibliothèque", shown.len());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 24.0;
            let updates_label = match updates {
                0 => "Mises à jour".to_string(),
                n => format!("Mises à jour ({n})"),
            };
            for (filter, label) in [
                (LibFilter::All, "Tous"),
                (LibFilter::Installed, "Installés"),
                (LibFilter::Updates, updates_label.as_str()),
            ] {
                if tab(ui, label, self.lib_filter == filter).clicked() {
                    self.lib_filter = filter;
                }
            }
        });
        ui.add_space(22.0);

        if shown.is_empty() {
            if !self.games_loaded {
                empty_state(ui, "Chargement…");
            } else if library.is_empty() {
                empty_state(ui, "Votre bibliothèque est vide. Ajoutez des jeux depuis la boutique.");
                ui.add_space(12.0);
                if action_button(ui, "Parcourir la boutique", ACCENT, ON_ACCENT, egui::vec2(220.0, 42.0), true)
                    .clicked()
                {
                    self.nav = Nav::Store;
                }
            } else if !self.search.trim().is_empty() {
                empty_state(ui, "Aucun jeu ne correspond à cette recherche.");
            } else {
                empty_state(ui, match self.lib_filter {
                    LibFilter::Updates => "Tous vos jeux sont à jour.",
                    _ => "Aucun jeu installé pour le moment.",
                });
            }
            return;
        }
        ui.with_layout(Layout::left_to_right(Align::Min).with_main_wrap(true), |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(20.0, 20.0);
            for game in shown {
                self.game_card(ui, game);
            }
        });
    }

    fn settings_page(&mut self, ui: &mut egui::Ui, logout: &mut bool) {
        ui.set_max_width(SETTINGS_W);
        ui.label(RichText::new("Paramètres").size(28.0).strong().color(TEXT));
        ui.add_space(8.0);

        // ----- Compte -----
        section(ui, "COMPTE");
        let (username, email) = self
            .user
            .as_ref()
            .map(|u| (u.username.clone(), u.email.clone()))
            .unwrap_or_default();
        setting_row(ui, "Nom d'utilisateur", None, |ui| {
            ui.label(RichText::new(&username).color(MUTED));
        });
        setting_row(ui, "Adresse e-mail", None, |ui| {
            ui.label(RichText::new(&email).color(MUTED));
        });
        let mut toggle_pw = false;
        let pw_open = self.pw.open;
        let offline = self.offline;
        setting_row(ui, "Mot de passe", Some("Au moins 8 caractères."), |ui| {
            let label = if pw_open { "Annuler" } else { "Modifier" };
            toggle_pw = action_button(ui, label, RAISED, TEXT, egui::vec2(120.0, 36.0), !offline).clicked();
        });
        if toggle_pw {
            self.pw = PwForm {
                open: !pw_open,
                ..Default::default()
            };
        }
        if self.pw.open {
            let mut submit = false;
            Frame::new()
                .fill(SURFACE)
                .inner_margin(Margin::symmetric(18, 16))
                .show(ui, |ui| {
                    ui.set_width(SETTINGS_W - 36.0);
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 10.0);
                    let f = &mut self.pw;
                    let mut enter = false;
                    for (hint, value) in [
                        ("Mot de passe actuel", &mut f.current),
                        ("Nouveau mot de passe", &mut f.new),
                        ("Confirmer le nouveau mot de passe", &mut f.confirm),
                    ] {
                        let resp = ui.add(
                            TextEdit::singleline(value)
                                .hint_text(RichText::new(hint).color(MUTED))
                                .password(true)
                                .desired_width(340.0)
                                .margin(Margin::symmetric(14, 10)),
                        );
                        enter |= resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    }
                    let label = if f.busy { "Un instant…" } else { "Enregistrer" };
                    let clicked =
                        action_button(ui, label, ACCENT, ON_ACCENT, egui::vec2(160.0, 38.0), !f.busy).clicked();
                    submit = clicked || enter;
                });
            ui.add_space(2.0);
            if submit {
                self.submit_password();
            }
        }
        if let Some((ok, message)) = &self.pw.message {
            ui.add_space(4.0);
            ui.label(RichText::new(message).color(if *ok { TEXT } else { MUTED }));
            ui.add_space(4.0);
        }
        setting_row(ui, "Session", Some("Vos jeux installés restent sur cet ordinateur."), |ui| {
            if action_button(ui, "Se déconnecter", RAISED, TEXT, egui::vec2(150.0, 36.0), true).clicked() {
                *logout = true;
            }
        });

        // ----- Jeux -----
        section(ui, "JEUX");
        let mut changed = false;
        setting_row(
            ui,
            "Mises à jour automatiques",
            Some("Installe les nouvelles versions des jeux dès qu'elles sont détectées."),
            |ui| changed |= toggle(ui, &mut self.settings.auto_update_games).changed(),
        );
        setting_row(
            ui,
            "Réduire au lancement d'un jeu",
            Some("Réduit la fenêtre d'Epicube Hub quand un jeu démarre."),
            |ui| changed |= toggle(ui, &mut self.settings.minimize_on_launch).changed(),
        );
        if changed {
            self.settings.save(&self.paths);
        }
        // ----- Disques -----
        section(ui, "DISQUE D'INSTALLATION PAR DÉFAUT");
        ui.label(
            RichText::new(
                "Proposé d'office pour télécharger et installer un jeu. Vous pouvez en choisir un autre à chaque \
                 installation. Les jeux déjà installés ne bougent pas.",
            )
            .small()
            .color(MUTED),
        );
        ui.add_space(6.0);
        if self.disks.is_empty() {
            ui.spinner();
        }
        let mut chosen = None;
        for disk in &self.disks {
            let default = disk.library == self.settings.default_library;
            let desc = format!("{}\n{}", disk_space(disk), disk.folder.display());
            setting_row(ui, &disk.name, Some(&desc), |ui| {
                let size = egui::vec2(120.0, 36.0);
                if default {
                    action_button(ui, "Par défaut", ACCENT, ON_ACCENT, size, true);
                } else if action_button(ui, "Choisir", RAISED, TEXT, size, disk.writable).clicked() {
                    chosen = Some(disk.library.clone());
                }
                if disk.folder.is_dir()
                    && action_button(ui, &FOLDER.to_string(), RAISED, TEXT, egui::vec2(40.0, 36.0), true)
                        .on_hover_text("Ouvrir le dossier des jeux")
                        .clicked()
                {
                    open_folder(&disk.folder);
                }
            });
        }
        if let Some(library) = self.settings.default_library.as_ref().filter(|_| !self.disks.is_empty()) {
            if !self.disks.iter().any(|d| d.library.as_ref() == Some(library)) {
                setting_row(ui, &disks::label(library), Some("Disque débranché : un autre sera proposé en attendant."), |ui| {
                    action_button(ui, "Par défaut", RAISED, MUTED, egui::vec2(120.0, 36.0), false);
                });
            }
        }
        if let Some(library) = chosen {
            self.settings.default_library = library;
            self.settings.save(&self.paths);
        }

        // ----- Hub -----
        section(ui, "APPLICATION");
        let status = match (&self.update, self.hub_checked) {
            (UpdateState::Available(r), _) => format!("Version {VERSION} · la {} est disponible", r.version),
            (UpdateState::Downloading { .. }, _) => format!("Version {VERSION} · mise à jour en cours"),
            (UpdateState::None, true) => format!("Version {VERSION} · à jour"),
            (UpdateState::None, false) => format!("Version {VERSION}"),
        };
        let mut check = false;
        let up_to_date = matches!(self.update, UpdateState::None);
        setting_row(ui, "Epicube Hub", Some(&status), |ui| {
            if up_to_date {
                check = action_button(ui, "Vérifier", RAISED, TEXT, egui::vec2(120.0, 36.0), true).clicked();
            } else {
                self.update_control(ui);
            }
        });
        if check {
            self.hub_checked = false;
            self.check_hub_update();
        }
        let server = self.settings.server_url.clone();
        setting_row(ui, "Serveur", Some("Modifiable depuis l'écran de connexion."), |ui| {
            ui.label(RichText::new(&server).color(MUTED));
        });
    }

    /// Couleur et libellé d'état d'un jeu.
    fn status(&self, game: &GameInfo) -> (Color32, String) {
        let installed = self.installed.games.get(&game.slug);
        if self.running.contains(&game.slug) {
            return (TEXT, "En cours d'exécution".into());
        }
        if let Some(library) = installed.and_then(|i| i.library.as_ref()).filter(|_| self.unplugged.contains(&game.slug)) {
            return (MUTED, format!("Disque « {} » débranché", disks::label(library)));
        }
        let local = self.local(&game.slug);
        match (self.ops.get(&game.slug), installed, &game.latest) {
            (Some(Op::Checking { done, total }), _, _) => {
                (ACCENT, format!("Vérification · {:.0} %", fraction(*done, *total) * 100.0))
            }
            (Some(Op::Fetching { done, total, rate }), _, _) => {
                let left = total.saturating_sub(*done);
                if self.paused(&game.slug) {
                    (MUTED, format!("En pause · reste {}", bytes(left)))
                } else if rate.speed < 1000.0 {
                    (ACCENT, format!("Téléchargement · reste {}", bytes(left)))
                } else {
                    let time = remaining(left as f64 / rate.speed);
                    (ACCENT, format!("Reste {} · {}/s · {time}", bytes(left), bytes(rate.speed as u64)))
                }
            }
            (Some(Op::Downloading { done, total }), _, _) => {
                (ACCENT, format!("Téléchargement · {} / {}", bytes(*done), bytes(*total)))
            }
            (Some(Op::Extracting), _, _) => (ACCENT, "Installation…".into()),
            (Some(Op::Uninstalling), _, _) => (MUTED, "Désinstallation…".into()),
            (None, Some(_), _) if local.broken => (TEXT, "Mise à jour interrompue".into()),
            (None, Some(i), Some(l)) if i.version != l.version => {
                (TEXT, format!("Mise à jour · v{}", l.version))
            }
            (None, Some(i), _) => (TEXT, format!("Installé · v{}", i.version)),
            (None, None, _) if local.unfinished => (MUTED, "Installation interrompue".into()),
            // La liste d'un jeu publié par morceaux ne dit rien de sa vraie taille.
            (None, None, Some(l)) if l.size_bytes < SMALL_ARCHIVE => (MUTED, "Non installé".into()),
            (None, None, Some(l)) => (MUTED, format!("Non installé · {}", bytes(l.size_bytes as u64))),
            (None, None, None) => (MUTED, "Bientôt disponible".into()),
        }
    }

    fn game_card(&mut self, ui: &mut egui::Ui, game: &GameInfo) {
        let slug = game.slug.as_str();
        let installed = self.installed.games.contains_key(slug);
        let running = self.running.contains(slug);
        let (color, status) = self.status(game);
        let inner_w = CARD_W - 32.0;

        ui.allocate_ui_with_layout(
            egui::vec2(CARD_W, COVER_H + 124.0),
            Layout::top_down(Align::Min),
            |ui| {
                Frame::new()
                    .fill(SURFACE)
                    .corner_radius(CornerRadius::same(RADIUS))
                    .show(ui, |ui| {
                        ui.set_width(CARD_W);
                        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;

                        // Jaquette cliquable : ouvre la fiche du jeu.
                        let (rect, cover) =
                            ui.allocate_exact_size(egui::vec2(CARD_W, COVER_H), Sense::click());
                        paint_cover(ui, rect, game, cover.hovered());
                        if cover
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text("Voir la fiche du jeu")
                            .clicked()
                        {
                            self.selected = Some(slug.to_string());
                        }

                        Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
                            ui.set_width(inner_w);
                            ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                            ui.add(
                                Label::new(RichText::new(&game.name).size(17.0).strong().color(TEXT))
                                    .truncate(),
                            );
                            ui.horizontal(|ui| {
                                let (dot, _) = ui.allocate_exact_size(egui::vec2(8.0, 14.0), Sense::hover());
                                ui.painter().rect_filled(
                                    egui::Rect::from_center_size(dot.center(), egui::vec2(6.0, 6.0)),
                                    CornerRadius::ZERO,
                                    color,
                                );
                                ui.add(Label::new(RichText::new(status).small().color(MUTED)).truncate());
                            });
                            ui.add_space(10.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(inner_w, 40.0),
                                Layout::right_to_left(Align::Center),
                                |ui| self.card_action(ui, game, installed, running),
                            );
                        });
                    });
            },
        );
    }

    fn paused(&self, slug: &str) -> bool {
        self.controls.get(slug).is_some_and(|c| c.get() == Order::Pause)
    }

    /// Progression d'un gros jeu : la barre, et de quoi mettre en pause ou arrêter.
    fn chunks_progress(&self, ui: &mut egui::Ui, slug: &str, done: u64, total: u64, can_pause: bool) {
        let Some(control) = self.controls.get(slug) else { return };
        let size = egui::vec2(36.0, 36.0);
        if action_button(ui, &STOP.to_string(), RAISED, TEXT, size, true)
            .on_hover_text("Arrêter. Ce qui est déjà téléchargé est gardé.")
            .clicked()
        {
            control.set(Order::Stop);
        }
        if can_pause {
            let paused = self.paused(slug);
            let (icon, hint, order) = if paused { (PLAY, "Reprendre", Order::Run) } else { (PAUSE, "Mettre en pause", Order::Pause) };
            if action_button(ui, &icon.to_string(), RAISED, TEXT, size, true).on_hover_text(hint).clicked() {
                control.set(order);
            }
        }
        ui.add(
            ProgressBar::new(fraction(done, total))
                .desired_width(ui.available_width())
                .desired_height(6.0)
                .corner_radius(CornerRadius::same(RADIUS))
                .fill(ACCENT),
        );
    }

    /// Zone d'action d'une carte : un seul bouton principal, ou la progression en cours.
    fn card_action(&mut self, ui: &mut egui::Ui, game: &GameInfo, installed: bool, running: bool) {
        let slug = game.slug.as_str();
        match self.ops.get(slug) {
            Some(Op::Downloading { done, total }) => {
                ui.add(
                    ProgressBar::new(fraction(*done, *total))
                        .desired_width(ui.available_width())
                        .desired_height(6.0)
                        .corner_radius(CornerRadius::same(RADIUS))
                        .fill(ACCENT),
                );
                return;
            }
            Some(Op::Checking { done, total }) => {
                self.chunks_progress(ui, slug, *done, *total, false);
                return;
            }
            Some(Op::Fetching { done, total, .. }) => {
                self.chunks_progress(ui, slug, *done, *total, true);
                return;
            }
            Some(Op::Extracting) | Some(Op::Uninstalling) => {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spinner();
                    ui.label(RichText::new("Un instant…").color(MUTED));
                });
                return;
            }
            None => {}
        }

        // Hors ligne, pas de mise à jour possible : on joue à la version installée.
        let unplugged = self.unplugged.contains(slug);
        let needs_update = !self.offline && !unplugged && self.needs_update(game);
        let local = self.local(slug);

        // Menu secondaire (à droite) : actions rares, hors du chemin principal.
        if !running {
            ui.scope(|ui| {
                ui.spacing_mut().button_padding = egui::vec2(12.0, 11.0);
                ui.menu_button(RichText::new("•••").color(MUTED), |ui| {
                    ui.set_min_width(190.0);
                    if needs_update && !local.broken && ui.button("Jouer sans mettre à jour").clicked() {
                        self.play(slug);
                        ui.close();
                    }
                    if ui.button("Voir la fiche").clicked() {
                        self.selected = Some(slug.to_string());
                        ui.close();
                    }
                    if local.unfinished && !local.broken && ui.button("Effacer le téléchargement").clicked() {
                        self.discard(slug);
                        ui.close();
                    }
                    if installed {
                        if local.chunked
                            && !self.offline
                            && ui
                                .button("Réparer")
                                .on_hover_text("Relit tous les fichiers du jeu et retélécharge ce qui est abîmé.")
                                .clicked()
                        {
                            self.repair(slug);
                            ui.close();
                        }
                        if ui.button("Désinstaller").clicked() {
                            self.confirm_uninstall = Some(slug.to_string());
                            self.uninstall_wipe = false;
                            ui.close();
                        }
                    } else if !self.offline && ui.button("Retirer de la bibliothèque").clicked() {
                        self.remove_from_library(slug);
                        ui.close();
                    }
                });
            });
        }

        let size = egui::vec2(ui.available_width(), 40.0);
        match (installed, &game.latest) {
            (true, _) if running => {
                action_button(ui, "En cours…", RAISED, MUTED, size, false);
            }
            (true, _) if unplugged => {
                action_button(ui, "Disque débranché", RAISED, MUTED, size, false)
                    .on_disabled_hover_text("Branchez le disque où ce jeu est installé.");
            }
            (true, Some(latest)) if needs_update || local.broken && !self.offline => {
                let label = if local.unfinished { "Reprendre" } else { "Mettre à jour" };
                if action_button(ui, &format!("{REFRESH}   {label}"), ACCENT, ON_ACCENT, size, true).clicked() {
                    self.install(slug, latest.clone());
                }
            }
            (true, _) => {
                if action_button(ui, &format!("{PLAY}   Jouer"), ACCENT, ON_ACCENT, size, true).clicked() {
                    self.play(slug);
                }
            }
            (false, _) if self.offline => {
                action_button(ui, &format!("{CLOUD_OFF}   Hors ligne"), RAISED, MUTED, size, false)
                    .on_disabled_hover_text("L'installation demande une connexion au serveur.");
            }
            (false, Some(latest)) => {
                let label = if local.unfinished { "Reprendre" } else { "Installer" };
                if action_button(ui, &format!("{DOWNLOAD}   {label}"), RAISED, TEXT, size, true).clicked() {
                    if local.unfinished {
                        self.install(slug, latest.clone());
                    } else {
                        self.ask_install(slug, latest.clone());
                    }
                }
            }
            (false, None) => {
                action_button(ui, "Indisponible", RAISED, MUTED, size, false);
            }
        }
    }

    fn details_modal(&mut self, ctx: &egui::Context, games: &[GameInfo]) {
        let Some(game) = self
            .selected
            .as_ref()
            .and_then(|s| games.iter().find(|g| &g.slug == s))
        else {
            self.selected = None;
            return;
        };
        let (color, status) = self.status(game);
        let in_library = self.in_library(game);
        let slug = game.slug.clone();
        let (mut close, mut obtain, mut report) = (false, false, false);
        let folder = self.installed.games.contains_key(&slug).then(|| self.paths_of(&slug).game_dir(&slug).display().to_string());
        let can_report = self.installed.games.contains_key(&slug) && !self.offline;
        let offline = self.offline;
        let modal = egui::Modal::new(egui::Id::unique("game_details"))
            .frame(modal_frame())
            .show(ctx, |ui| {
                ui.set_width(440.0);
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                ui.label(RichText::new(&game.name).size(24.0).strong().color(TEXT));
                ui.label(RichText::new(status).small().color(color));
                if !game.description.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new(&game.description).color(TEXT));
                }
                if let Some(latest) = &game.latest {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(format!(
                            "VERSION {} · {}",
                            latest.version,
                            latest.published_at.format("%d/%m/%Y")
                        ))
                        .small()
                        .color(MUTED),
                    );
                    if !latest.changelog.is_empty() {
                        ui.label(RichText::new(&latest.changelog).color(TEXT));
                    }
                }
                if let Some(folder) = &folder {
                    ui.add_space(4.0);
                    ui.label(RichText::new(format!("Installé dans {folder}")).small().color(MUTED));
                }
                ui.add_space(14.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action_button(ui, "Fermer", RAISED, TEXT, egui::vec2(110.0, 38.0), true).clicked() {
                        close = true;
                    }
                    if !in_library
                        && !offline
                        && action_button(ui, "Obtenir", ACCENT, ON_ACCENT, egui::vec2(130.0, 38.0), true).clicked()
                    {
                        obtain = true;
                    }
                    if can_report {
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            report = ui
                                .link(RichText::new("Signaler un problème").color(MUTED))
                                .clicked();
                        });
                    }
                });
            });
        if obtain {
            self.add_to_library(&slug);
        }
        if report {
            self.selected = None;
            self.report_problem(&slug);
            return;
        }
        if close || modal.should_close() {
            self.selected = None;
        }
    }

    /// Avertissement avant de lancer un jeu en alpha.
    fn alpha_modal(&mut self, ctx: &egui::Context, games: &[GameInfo]) {
        let Some((slug, mut hide)) = self.alpha_notice.clone() else {
            return;
        };
        let name = games
            .iter()
            .find(|g| g.slug == slug)
            .map(|g| g.name.clone())
            .unwrap_or_else(|| slug.clone());
        let mut done = false;
        let modal = egui::Modal::new(egui::Id::unique("alpha_notice"))
            .frame(modal_frame())
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                ui.horizontal(|ui| {
                    stage_badge(ui.painter(), ui.cursor().min + egui::vec2(0.0, 4.0), Stage::Alpha);
                    ui.add_space(62.0);
                    ui.label(RichText::new(&name).size(20.0).strong().color(TEXT));
                });
                ui.label(
                    RichText::new(
                        "Ce jeu n'en est qu'à ses premières bases. Il n'est probablement pas encore jouable.",
                    )
                    .color(MUTED),
                );
                ui.add_space(6.0);
                ui.checkbox(&mut hide, RichText::new("Ne plus afficher ce message").color(TEXT));
                ui.add_space(10.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    done = action_button(ui, "Terminer", ACCENT, ON_ACCENT, egui::vec2(130.0, 38.0), true).clicked();
                });
            });
        if done {
            self.alpha_notice = None;
            if hide && !self.settings.alpha_notice_hidden.contains(&slug) {
                self.settings.alpha_notice_hidden.push(slug.clone());
                self.settings.save(&self.paths);
            }
            self.start_game(&slug);
        } else if modal.should_close() {
            self.alpha_notice = None;
        } else {
            self.alpha_notice = Some((slug, hide));
        }
    }

    /// Installation d'un jeu : le joueur choisit le disque, celui par défaut étant déjà coché.
    fn install_modal(&mut self, ctx: &egui::Context, games: &[GameInfo]) {
        let Some(mut form) = self.install_form.take() else {
            return;
        };
        let name = games.iter().find(|g| g.slug == form.slug).map_or(form.slug.as_str(), |g| g.name.as_str());
        let size = form.version.size_bytes.max(0) as u64;
        let fits = |d: &Disk| d.writable && d.free > size;
        // Disque par défaut débranché, plein ou protégé : on en propose un autre.
        if !self.disks.iter().any(|d| d.library == form.library && fits(d)) {
            if let Some(disk) = self.disks.iter().find(|d| fits(d)) {
                form.library = disk.library.clone();
            }
        }
        let ready = self.disks.iter().any(|d| d.library == form.library && fits(d));
        let (mut cancel, mut confirm) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("install")).frame(modal_frame()).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            ui.label(RichText::new(format!("Installer {name}")).size(20.0).strong().color(TEXT));
            ui.label(RichText::new("Sur quel disque télécharger et installer ce jeu ?").color(MUTED));
            // La liste d'un jeu publié par morceaux ne dit rien de sa vraie taille.
            if form.version.size_bytes >= SMALL_ARCHIVE {
                ui.label(RichText::new(format!("Téléchargement : {}", bytes(size))).small().color(MUTED));
            }
            ui.add_space(6.0);
            if self.disks.is_empty() {
                ui.spinner();
            }
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                // Le disque par défaut en tête : c'est lui qui est coché, il doit se voir sans défiler.
                let is_default = |d: &&Disk| d.library == self.settings.default_library;
                let others = self.disks.iter().filter(|d| !is_default(d));
                for disk in self.disks.iter().filter(is_default).chain(others) {
                    let (selected, default) = (disk.library == form.library, is_default(&disk));
                    if disk_row(ui, disk, selected, default, fits(disk)).clicked() {
                        form.library = disk.library.clone();
                    }
                }
            });
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let size = egui::vec2(130.0, 38.0);
                confirm = action_button(ui, "Installer", ACCENT, ON_ACCENT, size, ready).clicked();
                cancel = action_button(ui, "Annuler", RAISED, TEXT, size, true).clicked();
            });
        });
        if confirm {
            self.install_in(&form.slug, form.version, form.library);
        } else if !cancel && !modal.should_close() {
            self.install_form = Some(form);
        }
    }

    fn uninstall_modal(&mut self, ctx: &egui::Context, games: &[GameInfo]) {
        let Some(slug) = self.confirm_uninstall.clone() else {
            return;
        };
        let name = games
            .iter()
            .find(|g| g.slug == slug)
            .map(|g| g.name.clone())
            .unwrap_or_else(|| slug.clone());
        let unplugged = self.installed.games.get(&slug).is_some_and(InstalledGame::unplugged);
        let has_saves = !unplugged && self.installed.games.get(&slug).is_some_and(|i| !i.preserve.is_empty());
        let (mut cancel, mut confirm) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("confirm_uninstall"))
            .frame(modal_frame())
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                ui.label(RichText::new(format!("Désinstaller {name} ?")).size(20.0).strong().color(TEXT));
                let text = if unplugged {
                    "Son disque est débranché : le jeu sera retiré de la liste, mais ses fichiers resteront sur ce disque."
                } else {
                    "Les fichiers du jeu seront supprimés de cet ordinateur. Vous pourrez le réinstaller à tout moment."
                };
                ui.label(RichText::new(text).color(MUTED));
                if has_saves {
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut self.uninstall_wipe,
                        RichText::new("Supprimer aussi mes sauvegardes et réglages").color(TEXT),
                    );
                    let note = if self.uninstall_wipe {
                        "Vos mondes et réglages seront définitivement effacés."
                    } else {
                        "Vos sauvegardes et réglages sont conservés pour une prochaine installation."
                    };
                    ui.label(RichText::new(note).small().color(MUTED));
                }
                ui.add_space(14.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let size = egui::vec2(130.0, 38.0);
                    confirm = action_button(ui, "Désinstaller", ACCENT, ON_ACCENT, size, true).clicked();
                    cancel = action_button(ui, "Annuler", RAISED, TEXT, size, true).clicked();
                });
            });
        if confirm {
            self.confirm_uninstall = None;
            self.uninstall(&slug, self.uninstall_wipe);
        } else if cancel || modal.should_close() {
            self.confirm_uninstall = None;
        }
    }

    /// Envoi d'un rapport : rien ne part sans que le joueur l'ait demandé, et il voit ce qui part.
    fn report_modal(&mut self, ctx: &egui::Context, games: &[GameInfo]) {
        let Some(form) = &mut self.report else {
            return;
        };
        let name = games
            .iter()
            .find(|g| g.slug == form.slug)
            .map_or_else(|| form.slug.clone(), |g| g.name.clone());
        let crash = form.kind == REPORT_CRASH;
        let (mut cancel, mut send) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("report"))
            .frame(modal_frame())
            .show(ctx, |ui| {
                ui.set_width(480.0);
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                let title = if crash {
                    format!("{name} s'est arrêté")
                } else {
                    format!("Signaler un problème avec {name}")
                };
                ui.label(RichText::new(title).size(20.0).strong().color(TEXT));
                let intro = if crash {
                    "Le jeu s'est fermé de façon inattendue. Vous pouvez envoyer un rapport pour aider à corriger le problème."
                } else {
                    "Décrivez ce qui ne va pas. Le rapport est envoyé avec la version du jeu et de votre système."
                };
                ui.label(RichText::new(intro).color(MUTED));
                ui.add_space(4.0);
                let hint = if crash { "Que faisiez-vous juste avant ? (facultatif)" } else { "Que se passe-t-il ?" };
                ui.add(
                    TextEdit::multiline(&mut form.message)
                        .hint_text(hint)
                        .char_limit(REPORT_MESSAGE_MAX / 4)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY),
                );

                let attached = !form.ended.crash.trim().is_empty() || !form.ended.log.trim().is_empty();
                if attached {
                    let label = if form.details { "Masquer ce qui sera envoyé" } else { "Voir ce qui sera envoyé" };
                    if ui.link(RichText::new(label).small().color(MUTED)).clicked() {
                        form.details = !form.details;
                    }
                    if form.details {
                        // Exactement ce qui part : les pièces jointes telles que le rapport les rogne.
                        let sent = report::build(&form.slug, &form.version, form.kind, &form.ended, &form.message);
                        let mut text = format!(
                            "{} {} · Epicube Hub {} · {} {}",
                            sent.game, sent.game_version, sent.hub_version, sent.platform, sent.arch
                        );
                        if !sent.exit_code.is_empty() {
                            text.push_str(&format!(" · code de fin {}", sent.exit_code));
                        }
                        if !sent.crash.is_empty() {
                            text.push_str(&format!("\n\n— Rapport du jeu —\n{}", sent.crash));
                        }
                        if !sent.log.is_empty() {
                            text.push_str(&format!("\n\n— Journal de la partie —\n{}", sent.log));
                        }
                        Frame::new().fill(BG).inner_margin(Margin::same(10)).show(ui, |ui| {
                            egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(Label::new(RichText::new(text).small().monospace().color(MUTED)).wrap());
                            });
                        });
                    }
                    ui.label(
                        RichText::new("Le rapport contient ce que le jeu a écrit pendant la partie ; des noms de dossiers de cet ordinateur peuvent y figurer.")
                            .small()
                            .color(MUTED),
                    );
                }
                if let Some(error) = &form.error {
                    ui.label(RichText::new(error).color(Color32::from_rgb(235, 110, 110)));
                }
                ui.add_space(10.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let size = egui::vec2(140.0, 38.0);
                    let label = if form.busy { "Envoi…" } else { "Envoyer" };
                    send = action_button(ui, label, ACCENT, ON_ACCENT, size, !form.busy).clicked();
                    cancel = action_button(ui, "Ne pas envoyer", RAISED, TEXT, size, !form.busy).clicked();
                });
            });
        let busy = form.busy;
        if send {
            self.submit_report();
        } else if cancel || (modal.should_close() && !busy) {
            self.report = None;
        }
    }

    /// Message d'erreur discret, en bas de la fenêtre.
    fn toast(&mut self, ctx: &egui::Context) {
        let Some(notice) = self.notice.clone() else {
            return;
        };
        egui::Area::new(egui::Id::unique("toast"))
            .anchor(Align2::CENTER_BOTTOM, [0.0, -24.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(RAISED)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(CornerRadius::same(RADIUS))
                    .inner_margin(Margin::symmetric(16, 10))
                    .show(ui, |ui| {
                        ui.set_max_width(520.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(notice).color(TEXT));
                            ui.add_space(8.0);
                            if ui.link("Fermer").clicked() {
                                self.notice = None;
                            }
                        });
                    });
            });
    }
}

impl Drop for HubApp {
    fn drop(&mut self) {
        // Fermer l'application attend la fin des travaux en cours : on leur demande de s'arrêter.
        for control in self.controls.values() {
            control.set(Order::Stop);
        }
    }
}

impl eframe::App for HubApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_events();
        if let Some((path, start, asked)) = &mut self.capture {
            if !*asked && start.elapsed() >= Duration::from_secs(6) {
                *asked = true;
                let path = path.clone();
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image| {
                    let mut out = format!("P6 {} {} 255\n", image.width(), image.height()).into_bytes();
                    for p in &image.pixels {
                        out.extend_from_slice(&[p.r(), p.g(), p.b()]);
                    }
                    let _ = std::fs::write(&path, out);
                })));
            }
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        // Mise à jour de l'application : au démarrage, puis régulièrement, même sans être connecté.
        if self.last_hub_check.elapsed() >= HUB_CHECK_EVERY {
            self.check_hub_update();
        }
        ctx.request_repaint_after(HUB_CHECK_EVERY);
        if matches!(self.screen, Screen::Library) {
            self.watch_disks(ctx);
        }
        // Hors ligne : rien d'autre que des tentatives de reconnexion.
        if self.offline {
            if self.last_reconnect.elapsed() >= RECONNECT_EVERY {
                self.try_reconnect();
            }
            ctx.request_repaint_after(RECONNECT_EVERY);
            return;
        }
        // Amis : signe de vie, liste (plus souvent quand le panneau est ouvert), conversation ouverte.
        if matches!(self.screen, Screen::Library) {
            if self.last_presence.elapsed() >= PRESENCE_EVERY {
                self.last_presence = Instant::now();
                let api = self.api.clone();
                self.backend.rt.spawn(async move {
                    let _ = api.presence(false).await;
                });
            }
            let every = if self.friends_open { FRIENDS_OPEN_EVERY } else { FRIENDS_EVERY };
            if self.last_friends.elapsed() >= every {
                self.refresh_friends();
            }
            if self.friends_open && self.chat_with.is_some() && self.last_chat.elapsed() >= CHAT_EVERY {
                self.poll_chat();
            }
            ctx.request_repaint_after(if self.friends_open { CHAT_EVERY } else { FRIENDS_EVERY });
        }
        // Actualisation périodique : c'est ce qui fait apparaître les mises à jour.
        if matches!(self.screen, Screen::Library) {
            if self.last_refresh.elapsed() >= REFRESH_EVERY {
                self.refresh_games();
            }
            ctx.request_repaint_after(REFRESH_EVERY);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        match self.screen {
            Screen::Restoring => {
                egui::CentralPanel::default()
                    .frame(Frame::new().fill(BG))
                    .show(ui, |ui| {
                        ui.centered_and_justified(|ui| ui.spinner());
                    });
            }
            Screen::Auth => self.auth_screen(ui),
            Screen::Library => self.library_screen(ui),
        }
    }
}

// ---------- Composants ----------

/// Petite indication du mode hors ligne : l'icône Lucide « cloud-off » et « Hors ligne ».
fn offline_badge(ui: &mut egui::Ui) -> egui::Response {
    ui.add(Label::new(RichText::new(format!("{CLOUD_OFF}   Hors ligne")).color(TEXT)).sense(Sense::click()))
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Cliquer pour réessayer la connexion")
}

/// Bouton plein aux coins arrondis, avec un léger éclaircissement au survol.
fn action_button(
    ui: &mut egui::Ui,
    text: &str,
    fill: Color32,
    text_color: Color32,
    size: egui::Vec2,
    enabled: bool,
) -> egui::Response {
    let button = Button::new(RichText::new(text).size(15.0).strong().color(text_color))
        .fill(fill)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(RADIUS));
    let resp = ui
        .add_enabled_ui(enabled, |ui| ui.add_sized(size, button))
        .inner;
    if enabled && resp.hovered() {
        ui.painter()
            .rect_filled(resp.rect, CornerRadius::same(RADIUS), if fill == ACCENT { Color32::from_black_alpha(28) } else { Color32::from_white_alpha(16) });
    }
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn page_title(ui: &mut egui::Ui, title: &str, count: usize) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(28.0).strong().color(TEXT));
        let count = match count {
            0 => String::new(),
            1 => "1 jeu".to_string(),
            n => format!("{n} jeux"),
        };
        ui.add_space(4.0);
        ui.label(RichText::new(count).color(MUTED));
    });
    ui.add_space(14.0);
}

fn empty_state(ui: &mut egui::Ui, text: &str) {
    ui.add_space(16.0);
    ui.label(RichText::new(text).size(16.0).color(MUTED));
}

/// Onglet : texte souligné quand il est actif.
fn tab(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let color = if selected { TEXT } else { MUTED };
    let resp = ui.add(
        Label::new(RichText::new(label).size(15.0).color(color))
            .selectable(false)
            .sense(Sense::click()),
    );
    if selected {
        let r = resp.rect;
        let line = egui::Rect::from_min_max(
            egui::pos2(r.left(), r.bottom() + 5.0),
            egui::pos2(r.right(), r.bottom() + 7.0),
        );
        ui.painter().rect_filled(line, CornerRadius::ZERO, ACCENT);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Titre de section de la page Paramètres.
fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(18.0);
    ui.label(RichText::new(title).small().color(MUTED));
    ui.add_space(4.0);
}

/// Ligne de réglage : intitulé (et description) à gauche, contrôle à droite.
fn setting_row(ui: &mut egui::Ui, title: &str, desc: Option<&str>, right: impl FnOnce(&mut egui::Ui)) {
    Frame::new()
        .fill(SURFACE)
        .inner_margin(Margin::symmetric(18, 14))
        .show(ui, |ui| {
            ui.set_width(SETTINGS_W - 36.0);
            ui.horizontal(|ui| {
                ui.set_min_height(36.0);
                ui.vertical(|ui| {
                    ui.set_max_width(SETTINGS_W - 230.0);
                    ui.spacing_mut().item_spacing.y = 3.0;
                    if desc.is_none() {
                        ui.add_space(8.0);
                    }
                    ui.label(RichText::new(title).color(TEXT));
                    if let Some(desc) = desc {
                        ui.label(RichText::new(desc).small().color(MUTED));
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), right);
            });
        });
    ui.add_space(2.0);
}

/// Place d'un disque : « 155 Go libres sur 2,7 To ».
fn disk_space(disk: &Disk) -> String {
    if disk.writable {
        format!("{} libres sur {}", bytes(disk.free), bytes(disk.total))
    } else {
        "Ce compte n'a pas le droit d'y écrire".into()
    }
}

/// Un disque à choisir : son nom, sa place et une barre d'occupation.
fn disk_row(ui: &mut egui::Ui, disk: &Disk, selected: bool, default: bool, enabled: bool) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 66.0), sense);
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let hovered = enabled && resp.hovered();
    painter.rect_filled(rect, CornerRadius::ZERO, if selected || hovered { RAISED } else { BG });
    if selected {
        painter.rect_filled(egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height())), CornerRadius::ZERO, ACCENT);
    }
    let (left, right) = (rect.left() + 18.0, rect.right() - 18.0);
    let color = if enabled { TEXT } else { MUTED };
    let font = egui::FontId::proportional;
    painter.text(egui::pos2(left, rect.top() + 20.0), Align2::LEFT_CENTER, format!("{DISK}   {}", disk.name), font(15.0), color);
    if default {
        painter.text(egui::pos2(right, rect.top() + 20.0), Align2::RIGHT_CENTER, "Par défaut", font(12.5), MUTED);
    }
    let space = if enabled || !disk.writable { disk_space(disk) } else { format!("Pas assez de place : {}", disk_space(disk)) };
    painter.text(egui::pos2(left, rect.top() + 40.0), Align2::LEFT_CENTER, space, font(12.5), MUTED);
    let bar = egui::Rect::from_min_max(egui::pos2(left, rect.bottom() - 12.0), egui::pos2(right, rect.bottom() - 9.0));
    painter.rect_filled(bar, CornerRadius::ZERO, BORDER);
    let used = fraction(disk.total.saturating_sub(disk.free), disk.total);
    painter.rect_filled(bar.with_max_x(bar.left() + bar.width() * used), CornerRadius::ZERO, MUTED);
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

/// Interrupteur carré.
fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(46.0, 24.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, if *on { ACCENT } else { RAISED });
    let x = if *on { rect.right() - 21.0 } else { rect.left() + 3.0 };
    let knob = egui::Rect::from_min_size(egui::pos2(x, rect.top() + 3.0), egui::vec2(18.0, 18.0));
    painter.rect_filled(knob, CornerRadius::ZERO, if *on { ON_ACCENT } else { MUTED });
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Ouvre une adresse dans le navigateur par défaut.
fn open_url(url: &str) {
    let mut command = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else if cfg!(target_os = "windows") {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", ""]);
        c
    } else {
        std::process::Command::new("xdg-open")
    };
    let _ = command.arg(url).spawn();
}

fn open_folder(path: &std::path::Path) {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(program).arg(path).spawn();
}

/// Ligne cliquable de la barre latérale, avec repère blanc quand elle est sélectionnée.
fn side_item(ui: &mut egui::Ui, label: &str, badge: Option<&str>, selected: bool, height: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(SIDEBAR_W, height), Sense::click());
    let painter = ui.painter();
    if selected || resp.hovered() {
        painter.rect_filled(rect, CornerRadius::ZERO, RAISED);
    }
    if selected {
        let bar = egui::Rect::from_min_size(rect.min, egui::vec2(3.0, height));
        painter.rect_filled(bar, CornerRadius::ZERO, ACCENT);
    }
    let color = if selected || resp.hovered() { TEXT } else { MUTED };
    let reserved = if badge.is_some() { 80.0 } else { 40.0 };
    let galley = painter.layout_no_wrap(label.to_string(), egui::FontId::proportional(15.0), color);
    let clip = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right() - reserved + 20.0, rect.bottom()));
    painter.with_clip_rect(clip).galley(
        egui::pos2(rect.left() + 20.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    if let Some(badge) = badge {
        painter.text(
            egui::pos2(rect.right() - 20.0, rect.center().y),
            Align2::RIGHT_CENTER,
            badge,
            egui::FontId::proportional(12.5),
            MUTED,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Logo : carré arrondi avec un triangle « lecture ».
fn logo(ui: &mut egui::Ui, size: f32) {
    // L'image est envoyée une fois à la carte graphique, puis retrouvée par son nom.
    let id = egui::Id::unique("epicube_hub_logo");
    let texture = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id)).unwrap_or_else(|| {
        let side = crate::ICON_SIZE as usize;
        let image = egui::ColorImage::from_rgba_unmultiplied([side, side], crate::ICON_RGBA);
        let texture = ui.ctx().load_texture("epicube_hub_logo", image, egui::TextureOptions::LINEAR);
        ui.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
        texture
    });
    ui.add(egui::Image::new(&texture).fit_to_exact_size(egui::vec2(size, size)));
}

/// Couverture d'un jeu, livrée avec l'application. `None` : sa jaquette est générée.
fn cover_file(slug: &str) -> Option<&'static [u8]> {
    match slug {
        "moba-arena" => Some(include_bytes!("../assets/covers/moba-arena.jpg")),
        _ => None,
    }
}

/// Couverture réduite aux pixels exacts de l'écran, envoyée une fois à la carte graphique.
fn cover_texture(ui: &egui::Ui, slug: &str, size: egui::Vec2) -> Option<egui::TextureHandle> {
    let file = cover_file(slug)?;
    let px = size * ui.ctx().pixels_per_point();
    let (w, h) = (px.x.round().max(1.0) as u32, px.y.round().max(1.0) as u32);
    let id = egui::Id::unique(("game_cover", slug, w, h));
    if let Some(texture) = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(texture);
    }
    let pixels = image::load_from_memory(file)
        .ok()?
        .resize_to_fill(w, h, image::imageops::FilterType::Lanczos3)
        .into_rgb8();
    let pixels = egui::ColorImage::from_rgb([w as usize, h as usize], &pixels);
    let texture = ui.ctx().load_texture(format!("cover_{slug}"), pixels, egui::TextureOptions::LINEAR);
    ui.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
    Some(texture)
}

/// Jaquette d'un jeu : sa couverture ou, à défaut, une nuance qui lui est propre et ses initiales.
fn paint_cover(ui: &egui::Ui, rect: egui::Rect, game: &GameInfo, hovered: bool) {
    let hash = game
        .slug
        .bytes()
        .fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
    // Nuance de gris propre à chaque jeu.
    let shade = 30 + (hash % 5) as u8 * 7;
    let base = Color32::from_gray(shade);
    let top = CornerRadius { nw: RADIUS, ne: RADIUS, sw: 0, se: 0 };

    ui.painter().rect_filled(rect, top, base);

    if let Some(cover) = cover_texture(ui, &game.slug, rect.size()) {
        let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.painter().image(cover.id(), rect, whole, Color32::WHITE);
    } else {
        let initials: String = game
            .name
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .take(2)
            .flat_map(|c| c.to_uppercase())
            .collect();
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            initials,
            egui::FontId::proportional(44.0),
            Color32::from_white_alpha(235),
        );
    }
    if hovered {
        ui.painter().rect_filled(rect, top, Color32::from_white_alpha(14));
    }
    stage_badge(ui.painter(), rect.min + egui::vec2(12.0, 12.0), stage(&game.slug));
}

/// Avancement d'un jeu : Epicube Craft et Moba Arena sont en bêta, les autres en alpha.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Alpha,
    Beta,
}

fn stage(slug: &str) -> Stage {
    if matches!(slug, "epicube-craft" | "moba-arena") { Stage::Beta } else { Stage::Alpha }
}

/// Bandeau « ALPHA » (jaune) ou « BETA » (rouge), coin haut gauche en `at`.
fn stage_badge(painter: &egui::Painter, at: egui::Pos2, stage: Stage) {
    let (text, fill, color) = match stage {
        Stage::Alpha => ("ALPHA", Color32::from_rgb(250, 204, 21), Color32::from_rgb(10, 10, 10)),
        Stage::Beta => ("BETA", Color32::from_rgb(220, 38, 38), Color32::WHITE),
    };
    let galley = painter.layout_no_wrap(text.into(), egui::FontId::proportional(11.5), color);
    let rect = egui::Rect::from_min_size(at, galley.size() + egui::vec2(16.0, 8.0));
    painter.rect_filled(rect, CornerRadius::same(RADIUS), fill);
    painter.galley(rect.min + egui::vec2(8.0, 4.0), galley, color);
}

fn modal_frame() -> Frame {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(RADIUS))
        .inner_margin(Margin::same(28))
}

// ---------- Aides ----------

fn is_newer(version: &str) -> bool {
    match (semver::Version::parse(version), semver::Version::parse(VERSION)) {
        (Ok(remote), Ok(current)) => remote > current,
        _ => false,
    }
}

fn fraction(done: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        (done as f32 / total as f32).clamp(0.0, 1.0)
    }
}

/// Temps restant d'un téléchargement, à la minute : « 5 min », « 2 h 05 ».
fn remaining(seconds: f64) -> String {
    let minutes = (seconds / 60.0).ceil().max(1.0) as u64;
    if minutes < 60 {
        format!("{minutes} min")
    } else {
        format!("{} h {:02}", minutes / 60, minutes % 60)
    }
}

pub(crate) fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["o", "Ko", "Mo", "Go", "To"];
    let mut value = n as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{n} o")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn apply_theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    // Icônes Lucide : police de secours, après les polices de texte.
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "lucide".into(),
        std::sync::Arc::new(egui::FontData::from_static(crate::icons::FONT)),
    );
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts.families.entry(family).or_default().push("lucide".into());
    }
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|style| {
        for (text_style, font) in style.text_styles.iter_mut() {
            font.size = match text_style {
                egui::TextStyle::Small => 12.5,
                egui::TextStyle::Body | egui::TextStyle::Button => 15.0,
                egui::TextStyle::Heading => 24.0,
                _ => font.size,
            };
        }
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style.spacing.menu_margin = Margin::same(8);

        let v = &mut style.visuals;
        v.panel_fill = BG;
        v.window_fill = SURFACE;
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.window_corner_radius = CornerRadius::same(RADIUS);
        v.menu_corner_radius = CornerRadius::same(RADIUS);
        v.extreme_bg_color = Color32::from_gray(24);
        v.override_text_color = Some(TEXT);
        v.hyperlink_color = ACCENT;
        v.selection.bg_fill = ACCENT.gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(1.5, ACCENT);
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = CornerRadius::same(RADIUS);
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.inactive.weak_bg_fill = SURFACE;
        v.widgets.inactive.bg_fill = RAISED;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.hovered.weak_bg_fill = RAISED;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, MUTED.gamma_multiply(0.6));
        v.widgets.active.weak_bg_fill = RAISED;
        v.widgets.open.weak_bg_fill = RAISED;
    });
}
