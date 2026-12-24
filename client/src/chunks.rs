//! Installation et mise à jour d'un gros jeu par morceaux.
//!
//! L'archive publiée ne contient alors qu'une liste, `morceaux.json` : les fichiers du jeu, coupés
//! en morceaux d'environ 1 Mio, et l'endroit où télécharger chacun (docs/publier-un-jeu.md).
//!
//! - Ce qui est déjà sur le disque n'est jamais retéléchargé : ancienne version, téléchargement
//!   interrompu. Chaque morceau est reconnu à son empreinte SHA-256, jamais cru sur parole.
//! - La nouvelle version se construit à côté, dans des fichiers « .neuf ». Le jeu installé n'est
//!   touché qu'à la fin, quand tout est là.
//! - Un fichier qui n'est dans aucune liste (sauvegarde, mod ajouté) n'est jamais touché.
//!
//! L'état est gardé dans le dossier du jeu, sous `.epicube/` :
//!
//! | Fichier | Contenu |
//! |---|---|
//! | `installe.json` | liste de la version installée |
//! | `en-cours.json` | liste de la version à laquelle appartiennent les « .neuf » |
//! | `restes.json` | liste d'une installation abandonnée pour une autre version (fichiers « .reste ») |
//! | `mise-en-place` | présent seulement pendant le remplacement des fichiers |

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    fmt, fs, io,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use anyhow::{anyhow, bail, ensure, Context, Result};
use reqwest::{header, StatusCode};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::{sync::watch, task::JoinSet};

use crate::{
    app::bytes,
    installer::{Kept, Report, Step},
};

/// Nom de la liste, à la racine de l'archive.
const LIST_NAME: &str = "morceaux.json";
const FORMAT: &str = "epicube-morceaux/1";
/// Taille maximale acceptée pour la liste (celle d'un jeu de 9 Go fait 1 Mo).
const LIST_MAX: u64 = 64 << 20;
/// Un morceau est gardé entier en mémoire le temps de le vérifier.
const CHUNK_MAX: u64 = 16 << 20;
/// Taille maximale d'une demande, et nombre de demandes en même temps.
const REQUEST_MAX: u64 = 32 << 20;
const REQUESTS: usize = 6;
/// Échecs tolérés d'affilée quand le contenu en ligne n'est pas celui attendu.
const WRONG_MAX: u32 = 5;
/// Tentatives faites au moins avant d'abandonner : au réveil d'un PC mis en veille, le dernier
/// octet reçu date de plusieurs heures alors que le réseau revient dans quelques secondes.
const TRIES_MIN: u32 = 6;
/// Place laissée libre sur le disque.
const SPACE_MARGIN: u64 = 256 << 20;
/// Les fichiers au moins aussi gros restent ouverts pendant tout le travail.
const KEEP_OPEN: u64 = 32 << 20;

const STATE_DIR: &str = ".epicube";
const INSTALLED: &str = "installe.json";
const PENDING: &str = "en-cours.json";
const LEFTOVER: &str = "restes.json";
const PLACING: &str = "mise-en-place";
const NEW: &str = ".neuf";
const REST: &str = ".reste";

type Hash = [u8; 32];

fn digest(data: &[u8]) -> Hash {
    Sha256::digest(data).into()
}

/// Ce qui change entre la vraie vie et les essais.
#[derive(Clone)]
pub struct Options {
    /// Début obligatoire de toutes les adresses de téléchargement.
    pub origin: String,
    pub free_space: fn(&Path) -> Option<u64>,
    /// Première attente après un échec ; elle double ensuite, jusqu'à trente fois plus.
    pub first_wait: Duration,
    /// Sans un seul octet reçu pendant ce temps, on abandonne.
    pub give_up: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            origin: "https://github.com/".into(),
            free_space,
            first_wait: Duration::from_secs(1),
            give_up: Duration::from_secs(180),
        }
    }
}

// ---------- Pause et arrêt ----------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Order {
    Run,
    Pause,
    Stop,
}

/// Ce que le joueur demande à une installation en cours.
pub struct Control(watch::Sender<Order>);

/// Erreur rendue quand le joueur a arrêté l'installation : ce n'est pas un échec.
#[derive(Debug)]
pub struct Stopped;

impl fmt::Display for Stopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("installation arrêtée")
    }
}

impl std::error::Error for Stopped {}

impl Control {
    pub fn new() -> Self {
        Self(watch::Sender::new(Order::Run))
    }

    pub fn set(&self, order: Order) {
        // Un arrêt est définitif : une pause demandée juste après ne le retient pas.
        self.0.send_if_modified(|current| {
            let change = *current != Order::Stop && *current != order;
            if change {
                *current = order;
            }
            change
        });
    }

    pub fn get(&self) -> Order {
        *self.0.borrow()
    }

    fn check(&self) -> Result<()> {
        ensure!(self.get() != Order::Stop, Stopped);
        Ok(())
    }

    /// Attend la fin d'une pause. Rend vrai s'il y en avait une.
    async fn ready(&self) -> Result<bool> {
        let paused = self.get() == Order::Pause;
        let _ = self.0.subscribe().wait_for(|o| *o != Order::Pause).await;
        self.check()?;
        Ok(paused)
    }

    /// Attend `time`, moins longtemps si le joueur change d'avis.
    async fn sleep(&self, time: Duration) {
        let mut orders = self.0.subscribe();
        tokio::select! {
            _ = interrupted(&mut orders) => {}
            _ = tokio::time::sleep(time) => {}
        }
    }
}

/// Se termine dès que le joueur demande une pause ou un arrêt.
async fn interrupted(orders: &mut watch::Receiver<Order>) {
    let _ = orders.wait_for(|o| *o != Order::Run).await;
}

// ---------- Liste ----------

#[derive(Deserialize)]
struct RawList {
    version: String,
    executable: String,
    #[serde(rename = "taille")]
    size: u64,
    #[serde(rename = "paquets")]
    packs: Vec<Pack>,
    /// Empreinte, numéro du paquet, position dans le paquet, taille.
    #[serde(rename = "morceaux")]
    chunks: Vec<(String, usize, u64, u64)>,
    #[serde(rename = "fichiers")]
    files: Vec<RawFile>,
}

#[derive(Deserialize)]
struct RawFile {
    #[serde(rename = "chemin")]
    path: String,
    #[serde(rename = "taille")]
    size: u64,
    sha256: String,
    #[serde(rename = "morceaux")]
    chunks: Vec<usize>,
}

#[derive(Deserialize)]
struct Pack {
    url: String,
    #[serde(rename = "taille")]
    size: u64,
}

struct Chunk {
    hash: Hash,
    pack: usize,
    pos: u64,
    size: u64,
}

struct GameFile {
    path: String,
    /// Le chemin en minuscules : Windows ne distingue pas « Jeu » de « jeu ».
    key: String,
    size: u64,
    hash: Hash,
    /// Morceaux dans l'ordre, avec leur position dans le fichier.
    pieces: Vec<(usize, u64)>,
}

impl GameFile {
    fn on_disk(&self, dir: &Path) -> PathBuf {
        self.path.split('/').fold(dir.to_path_buf(), |path, part| path.join(part))
    }

    /// Le fichier en construction (« .neuf ») ou mis de côté (« .reste »).
    fn beside(&self, dir: &Path, suffix: &str) -> PathBuf {
        let mut path = self.on_disk(dir).into_os_string();
        path.push(suffix);
        path.into()
    }
}

/// Une liste entièrement vérifiée : on peut s'en servir sans autre précaution.
struct List {
    raw: Vec<u8>,
    version: String,
    executable: String,
    packs: Vec<Pack>,
    chunks: Vec<Chunk>,
    files: Vec<GameFile>,
}

impl List {
    fn parse(raw: Vec<u8>, origin: &str) -> Result<Self> {
        // Le format d'abord : une liste plus récente peut ne pas ressembler à celle-ci.
        #[derive(Deserialize)]
        struct Head {
            format: String,
        }
        let head: Head = serde_json::from_slice(&raw).context("liste des morceaux illisible")?;
        ensure!(head.format == FORMAT, "ce jeu demande une version plus récente d'Epicube Hub");
        let list: RawList = serde_json::from_slice(&raw).context("liste des morceaux illisible")?;

        for pack in &list.packs {
            let plain = pack.url.bytes().all(|b| b.is_ascii_graphic() && b != b'\\');
            ensure!(pack.url.starts_with(origin) && plain, "adresse de téléchargement refusée : « {} »", pack.url);
        }
        let chunks = list
            .chunks
            .iter()
            .map(|(hash, pack, pos, size)| {
                let inside = list
                    .packs
                    .get(*pack)
                    .is_some_and(|p| pos.checked_add(*size).is_some_and(|end| end <= p.size));
                ensure!(inside && (1..=CHUNK_MAX).contains(size), "liste des morceaux incohérente (morceau hors de son paquet)");
                Ok(Chunk { hash: parse_hash(hash)?, pack: *pack, pos: *pos, size: *size })
            })
            .collect::<Result<Vec<_>>>()?;

        let mut keys = HashSet::new();
        let mut files = Vec::with_capacity(list.files.len());
        let mut total = 0u64;
        for file in list.files {
            check_path(&file.path)?;
            let key = file.path.to_lowercase();
            ensure!(keys.insert(key.clone()), "liste des morceaux incohérente (« {} » présent deux fois)", file.path);
            let mut end = 0u64;
            let mut pieces = Vec::with_capacity(file.chunks.len());
            for i in file.chunks {
                let chunk = chunks.get(i).ok_or_else(|| anyhow!("liste des morceaux incohérente (morceau inconnu)"))?;
                pieces.push((i, end));
                end = end.checked_add(chunk.size).context("liste des morceaux incohérente (tailles)")?;
            }
            ensure!(end == file.size, "liste des morceaux incohérente (taille de « {} »)", file.path);
            total = total.checked_add(end).context("liste des morceaux incohérente (tailles)")?;
            files.push(GameFile { hash: parse_hash(&file.sha256)?, path: file.path, key, size: file.size, pieces });
        }
        ensure!(total == list.size, "liste des morceaux incohérente (taille totale)");
        // Un même nom ne peut pas être à la fois un fichier et un dossier.
        for file in &files {
            for (i, _) in file.key.match_indices('/') {
                ensure!(!keys.contains(&file.key[..i]), "liste des morceaux incohérente (« {} »)", file.path);
            }
        }
        ensure!(
            files.iter().any(|f| f.path == list.executable),
            "l'exécutable « {} » est absent de la liste des morceaux",
            list.executable
        );
        Ok(Self { raw, version: list.version, executable: list.executable, packs: list.packs, chunks, files })
    }
}

fn parse_hash(text: &str) -> Result<Hash> {
    let mut hash = [0; 32];
    hex::decode_to_slice(text, &mut hash).map_err(|_| anyhow!("liste des morceaux incohérente (empreinte)"))?;
    Ok(hash)
}

/// N'accepte que des chemins relatifs, écrits avec « / », sans rien de spécial pour Windows.
fn check_path(path: &str) -> Result<()> {
    let safe = |part: &str| {
        let lower = part.to_lowercase();
        // Windows réserve ces noms, avec ou sans extension : « con », « nul.txt », « com1.dll ».
        let stem = lower.split('.').next().unwrap_or_default().trim_end();
        let numbered = stem.strip_prefix("com").or_else(|| stem.strip_prefix("lpt"));
        let reserved = matches!(stem, "con" | "prn" | "aux" | "nul" | "conin$" | "conout$")
            || numbered.is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c)));
        !part.is_empty()
            && !part.ends_with(['.', ' '])
            && !part.contains(|c: char| c.is_control() || "\\:*?\"<>|".contains(c))
            && !reserved
            && !lower.ends_with(NEW)
            && !lower.ends_with(REST)
    };
    let ours = path.split('/').next().is_some_and(|first| first.eq_ignore_ascii_case(STATE_DIR));
    ensure!(path.len() <= 400 && !ours && path.split('/').all(safe), "chemin refusé dans la liste des morceaux : « {path} »");
    Ok(())
}

/// Rend le contenu de `morceaux.json` si l'archive en porte un à sa racine. `None` : c'est une
/// archive ordinaire (ou illisible, et l'installation ordinaire dira pourquoi).
pub fn read_list(archive: &Path) -> Result<Option<Vec<u8>>> {
    let Ok(mut zip) = zip::ZipArchive::new(fs::File::open(archive)?) else {
        return Ok(None);
    };
    let Ok(entry) = zip.by_name(LIST_NAME) else {
        return Ok(None);
    };
    let mut raw = Vec::new();
    entry.take(LIST_MAX + 1).read_to_end(&mut raw).context("liste des morceaux illisible")?;
    ensure!(raw.len() as u64 <= LIST_MAX, "liste des morceaux trop grande");
    Ok(Some(raw))
}

// ---------- État sur le disque ----------

fn state_file(dir: &Path, name: &str) -> PathBuf {
    dir.join(STATE_DIR).join(name)
}

fn load_list(dir: &Path, name: &str, origin: &str) -> Option<List> {
    List::parse(fs::read(state_file(dir, name)).ok()?, origin).ok()
}

/// Écrit un fichier d'état en entier ou pas du tout, même si le courant est coupé.
fn write_state(dir: &Path, name: &str, content: &[u8]) -> Result<()> {
    let path = state_file(dir, name);
    let tmp = path.with_extension("tmp");
    let write = || {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);
        patient(|| fs::rename(&tmp, &path))
    };
    write().with_context(|| format!("écriture de {} impossible", path.display()))
}

/// Efface un fichier ; s'il n'existe déjà plus, tant mieux.
fn remove(path: &Path) -> io::Result<()> {
    match patient(|| fs::remove_file(path)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Ce que le dossier d'un jeu dit de son installation.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Local {
    /// Installé par morceaux : on peut le réparer.
    pub chunked: bool,
    /// Une installation ou une mise à jour a été interrompue : on peut la reprendre.
    pub unfinished: bool,
    /// Elle l'a été pendant le remplacement des fichiers : le jeu n'est pas jouable en l'état.
    pub broken: bool,
}

pub fn local(dir: &Path) -> Local {
    let has = |name| state_file(dir, name).exists();
    let broken = has(PLACING);
    Local { chunked: has(INSTALLED), unfinished: broken || has(PENDING) || has(LEFTOVER), broken }
}

/// Oublie une installation interrompue et rend la place prise. Le jeu déjà installé reste intact.
pub fn discard(dir: &Path) -> Result<()> {
    discard_from(dir, &Options::default().origin)
}

fn discard_from(dir: &Path, origin: &str) -> Result<()> {
    ensure!(!local(dir).broken, "la mise à jour est à moitié en place : reprenez-la, ou désinstallez le jeu");
    drop_beside(dir, LEFTOVER, REST, origin)?;
    drop_beside(dir, PENDING, NEW, origin)?;
    if !local(dir).chunked {
        let _ = fs::remove_dir(dir.join(STATE_DIR));
        let _ = fs::remove_dir(dir);
    }
    Ok(())
}

/// Efface les fichiers en construction (ou mis de côté) décrits par la liste `name`, puis la liste.
fn drop_beside(dir: &Path, name: &str, suffix: &str, origin: &str) -> Result<()> {
    if let Some(list) = load_list(dir, name, origin) {
        for file in &list.files {
            let path = file.beside(dir, suffix);
            remove(&path).with_context(|| format!("suppression de {} impossible", path.display()))?;
            remove_empty_parents(dir, &path);
        }
    }
    remove(&state_file(dir, name)).context("suppression impossible")
}

/// Efface les dossiers devenus vides au-dessus de `path`, sans jamais effacer `dir`.
fn remove_empty_parents(dir: &Path, path: &Path) {
    let mut parent = path.parent();
    while let Some(p) = parent.filter(|p| *p != dir && p.starts_with(dir)) {
        // Un dossier qui contient encore quelque chose refuse de s'effacer : on s'arrête là.
        if fs::remove_dir(p).is_err() {
            return;
        }
        parent = p.parent();
    }
}

// ---------- Fichiers ----------

/// Windows : fichier tenu par un autre programme.
fn is_locked(e: &io::Error) -> bool {
    cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33))
}

/// Un antivirus tient parfois un fichier tout juste écrit : on insiste trois secondes.
fn patient<T>(mut action: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut wait = Duration::from_millis(50);
    loop {
        match action() {
            // Code 5 : accès refusé, ce que Windows répond aussi quand un fichier est analysé.
            Err(e) if (is_locked(&e) || cfg!(windows) && e.raw_os_error() == Some(5)) && wait < Duration::from_secs(2) => {
                std::thread::sleep(wait);
                wait *= 2;
            }
            result => return result,
        }
    }
}

/// Refuse de continuer si un programme du jeu, ou un fichier à remplacer, est encore ouvert.
fn ensure_closed(path: &Path) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Aucun partage : l'ouverture échoue si quelqu'un d'autre tient le fichier.
        options.share_mode(0);
    }
    for attempt in 0.. {
        let in_use = match options.open(path) {
            // macOS et Linux : 26 = programme en cours d'exécution (ETXTBSY).
            Err(e) => is_locked(&e) || cfg!(unix) && e.raw_os_error() == Some(26),
            Ok(_) => false,
        };
        if !in_use {
            break;
        }
        ensure!(
            attempt < 4,
            "le jeu est encore ouvert ({}) : fermez-le, puis reprenez",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

#[cfg(windows)]
fn read_at(file: &fs::File, mut data: &mut [u8], mut pos: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !data.is_empty() {
        let n = file.seek_read(data, pos)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        data = &mut data[n..];
        pos += n as u64;
    }
    Ok(())
}

#[cfg(windows)]
fn write_at(file: &fs::File, mut data: &[u8], mut pos: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !data.is_empty() {
        let n = file.seek_write(data, pos)?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        data = &data[n..];
        pos += n as u64;
    }
    Ok(())
}

#[cfg(unix)]
fn read_at(file: &fs::File, data: &mut [u8], pos: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, data, pos)
}

#[cfg(unix)]
fn write_at(file: &fs::File, data: &[u8], pos: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, data, pos)
}

/// Octets que ce compte peut encore écrire sur le disque de `dir`. `None` : on ne sait pas.
#[cfg(windows)]
fn free_space(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    // SAFETY : `wide` finit par un zéro, `free` vit pendant l'appel, les autres sorties sont facultatives.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}

#[cfg(unix)]
#[allow(clippy::unnecessary_cast)] // ces champs n'ont pas la même taille sous macOS et sous Linux
fn free_space(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY : `path` finit par un zéro ; `stat` n'est lu que si l'appel dit l'avoir rempli.
    let stat = unsafe {
        if libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) != 0 {
            return None;
        }
        stat.assume_init()
    };
    Some(stat.f_bavail as u64 * stat.f_frsize as u64)
}

/// Place déjà prise sur le disque par un fichier en construction.
fn allocated(path: &Path) -> u64 {
    let Ok(meta) = fs::metadata(path) else { return 0 };
    #[cfg(unix)]
    {
        // La taille réservée n'y occupe rien tant qu'elle n'est pas écrite.
        use std::os::unix::fs::MetadataExt;
        meta.len().min(meta.blocks() * 512)
    }
    #[cfg(not(unix))]
    meta.len()
}

/// Fichiers ouverts, partagés entre les fils. Les gros restent ouverts : ils portent des milliers
/// de morceaux, et un antivirus réanalyse un fichier à chaque fois qu'on le ferme.
#[derive(Default)]
struct Handles(Mutex<HashMap<PathBuf, Arc<fs::File>>>);

impl Handles {
    fn open(&self, path: &Path, write: bool, size: u64) -> io::Result<Arc<fs::File>> {
        let mut kept = self.0.lock().expect("fichiers ouverts");
        if let Some(file) = kept.get(path) {
            return Ok(file.clone());
        }
        let file = Arc::new(fs::OpenOptions::new().read(true).write(write).open(path)?);
        if size >= KEEP_OPEN {
            kept.insert(path.to_path_buf(), file.clone());
        }
        Ok(file)
    }
}

// ---------- Installation ----------

struct Job {
    dir: PathBuf,
    list: List,
    kept: Kept,
    control: Arc<Control>,
    report: Report,
    options: Options,
}

/// Un morceau à trouver, et ses places dans les fichiers à construire : (fichier, position).
struct Want {
    chunk: usize,
    places: Vec<(usize, u64)>,
}

/// Ce qu'il reste à faire une fois le disque examiné.
struct Plan {
    /// Fichiers construits à côté (« .neuf »).
    rebuild: Vec<usize>,
    /// Morceaux introuvables sur le disque.
    missing: Vec<Want>,
}

pub struct Outcome {
    pub executable: String,
    /// Nombre de fichiers remplacés ou ajoutés.
    pub rebuilt: usize,
}

/// Amène le dossier `dir` à la version décrite par la liste `raw`. `version` : celle qu'annonce le
/// serveur, si on la connaît. Une installation interrompue reprend où elle en était.
pub async fn install(
    dir: PathBuf,
    raw: Vec<u8>,
    version: Option<&str>,
    preserve: &[String],
    control: Arc<Control>,
    report: Report,
    options: Options,
) -> Result<Outcome> {
    let list = List::parse(raw, &options.origin)?;
    if let Some(version) = version {
        // Une mauvaise archive jointe à la release afficherait un numéro et installerait autre chose.
        ensure!(list.version.eq_ignore_ascii_case(version), "la liste publiée est celle de la version {}, pas {version}", list.version);
    }
    let job = Arc::new(Job { dir, list, kept: Kept::new(preserve), control, report, options });

    let j = job.clone();
    let Plan { rebuild, missing } = tokio::task::spawn_blocking(move || prepare(&j)).await??;
    if !missing.is_empty() {
        download(&job, missing).await?;
    }
    job.control.check()?;
    (job.report)(Step::Placing);
    let rebuilt = rebuild.len();
    let j = job.clone();
    tokio::task::spawn_blocking(move || place(&j, &rebuild)).await??;
    Ok(Outcome { executable: job.list.executable.clone(), rebuilt })
}

/// Relit la liste gardée avec le jeu installé, pour le réparer.
pub fn installed_list(dir: &Path) -> Result<Vec<u8>> {
    fs::read(state_file(dir, INSTALLED)).context("ce jeu ne peut pas être réparé : réinstallez-le")
}

/// Fait `count` petits travaux sur plusieurs cœurs, jusqu'au premier échec ou à l'arrêt demandé
/// par le joueur. Chaque fil a son tampon : la mémoire ne dépend pas de la taille du jeu.
fn parallel(control: &Control, count: usize, work: impl Fn(usize, &mut Vec<u8>) -> Result<()> + Sync) -> Result<()> {
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).min(4).min(count);
    let next = AtomicUsize::new(0);
    let failure = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut buffer = Vec::new();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= count {
                        return;
                    }
                    if let Err(e) = control.check().and_then(|()| work(i, &mut buffer)) {
                        next.store(count, Ordering::Relaxed);
                        failure.lock().expect("échec").get_or_insert(e);
                        return;
                    }
                }
            });
        }
    });
    failure.into_inner().expect("échec").map_or(Ok(()), Err)
}

/// Avancement de la vérification du disque, signalé dix fois par seconde au plus.
struct Meter<'a> {
    report: &'a Report,
    done: AtomicU64,
    total: AtomicU64,
    last: Mutex<Instant>,
}

impl Meter<'_> {
    fn expect(&self, size: u64) {
        self.total.fetch_add(size, Ordering::Relaxed);
    }

    fn add(&self, size: u64) {
        let done = self.done.fetch_add(size, Ordering::Relaxed) + size;
        if let Ok(mut last) = self.last.try_lock() {
            if last.elapsed() >= Duration::from_millis(100) {
                *last = Instant::now();
                (self.report)(Step::Checking { done, total: self.total.load(Ordering::Relaxed) });
            }
        }
    }
}

/// Lit un morceau dans un fichier. Faux si ce n'est pas lui : fichier modifié, abîmé, trop court.
fn read_chunk(file: &fs::File, pos: u64, chunk: &Chunk, buffer: &mut Vec<u8>) -> bool {
    buffer.resize(chunk.size as usize, 0);
    read_at(file, buffer, pos).is_ok() && digest(buffer) == chunk.hash
}

/// Endroits du disque où un morceau devrait se trouver. Ce ne sont que des pistes : l'empreinte est
/// revérifiée à chaque lecture.
#[derive(Default)]
struct Sources {
    files: Vec<(PathBuf, u64)>,
    chunks: HashMap<Hash, Vec<(usize, u64)>>,
}

impl Sources {
    fn add(&mut self, path: PathBuf, size: u64, pieces: impl Iterator<Item = (Hash, u64)>) {
        let index = self.files.len();
        self.files.push((path, size));
        for (hash, pos) in pieces {
            self.chunks.entry(hash).or_default().push((index, pos));
        }
    }

    fn add_file(&mut self, path: PathBuf, list: &List, file: &GameFile) {
        if path.is_file() {
            self.add(path, file.size, file.pieces.iter().map(|&(c, pos)| (list.chunks[c].hash, pos)));
        }
    }
}

/// Examine le disque, construit tout ce qui peut l'être sans rien télécharger, et dit ce qui manque.
fn prepare(job: &Job) -> Result<Plan> {
    let (dir, list) = (&job.dir, &job.list);
    fs::create_dir_all(dir.join(STATE_DIR)).with_context(|| format!("création de {} impossible", dir.display()))?;
    let installed = load_list(dir, INSTALLED, &job.options.origin);
    let half_placed = state_file(dir, PLACING).exists();
    let mut leftover = set_aside(job)?;
    let meter = Meter {
        report: &job.report,
        done: AtomicU64::new(0),
        total: AtomicU64::new(0),
        last: Mutex::new(Instant::now()),
    };
    let handles = Handles::default();

    // 1. Relire les fichiers déjà en place, morceau par morceau.
    let new: HashMap<&str, &GameFile> = list.files.iter().map(|f| (f.key.as_str(), f)).collect();
    let old: HashMap<&str, &GameFile> =
        installed.iter().flat_map(|l| &l.files).map(|f| (f.key.as_str(), f)).collect();
    let (mut present, mut rebuild) = (Vec::new(), Vec::new());
    for (i, file) in list.files.iter().enumerate() {
        let path = file.on_disk(dir);
        let meta = fs::metadata(&path).ok();
        ensure!(!meta.as_ref().is_some_and(|m| m.is_dir()), "« {} » devrait être un fichier : déplacez ce dossier", path.display());
        if meta.is_some() && job.kept.contains(&file.path) {
            continue; // au joueur : on n'y touche pas
        }
        // Inutile de relire un fichier que la nouvelle version change ; après une mise en place
        // interrompue, en revanche, on ne sait plus lequel des deux est là.
        let changed = !half_placed && old.get(file.key.as_str()).is_some_and(|o| o.hash != file.hash);
        if !changed && meta.is_some_and(|m| m.len() == file.size) {
            present.push(i);
        } else {
            rebuild.push(i);
        }
    }
    let good = check_pieces(job, &meter, &handles, &present, |f| f.on_disk(dir))?;
    let intact = |i: &usize| list.files[*i].pieces.iter().all(|&(_, pos)| good.contains(&(*i, pos)));
    rebuild.extend(present.iter().copied().filter(|i| !intact(i)));
    rebuild.sort_unstable();

    // 2. La place, avant d'écrire quoi que ce soit.
    let need: u64 = rebuild.iter().map(|&i| &list.files[i]).map(|f| f.size.saturating_sub(allocated(&f.beside(dir, NEW)))).sum();
    if let Some(free) = (job.options.free_space)(dir).filter(|&free| need > 0 && free < need + SPACE_MARGIN) {
        // Les restes d'une autre version ne servent qu'à moins télécharger : ils cèdent leur place.
        let rest: u64 = leftover.iter().flat_map(|l| &l.files).map(|f| allocated(&f.beside(dir, REST))).sum();
        ensure!(
            free + rest >= need + SPACE_MARGIN,
            "pas assez de place sur le disque : il faut {} libres, il en reste {}",
            bytes(need + SPACE_MARGIN),
            bytes(free)
        );
        drop_beside(dir, LEFTOVER, REST, &job.options.origin)?;
        leftover = None;
    }

    // 3. Réserver les fichiers à construire, ou reprendre ceux d'une installation interrompue.
    if !rebuild.is_empty() {
        write_state(dir, PENDING, &list.raw)?;
    }
    let mut resumed = Vec::new();
    for &i in &rebuild {
        let file = &list.files[i];
        let path = file.beside(dir, NEW);
        if fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == file.size) {
            resumed.push(i);
            continue;
        }
        let reserve = || {
            fs::create_dir_all(path.parent().unwrap_or(dir))?;
            fs::File::create(&path)?.set_len(file.size)
        };
        reserve().with_context(|| format!("écriture de {} impossible", path.display()))?;
    }
    let done = check_pieces(job, &meter, &handles, &resumed, |f| f.beside(dir, NEW))?;

    // 4. Chercher les morceaux absents dans ce qui est sur le disque.
    let mut sources = Sources::default();
    let hash_at = move |i: usize| list.files[i].pieces.iter().map(move |&(c, pos)| (list.chunks[c].hash, pos));
    for &i in &present {
        sources.add(list.files[i].on_disk(dir), list.files[i].size, hash_at(i).filter(|&(_, pos)| good.contains(&(i, pos))));
    }
    for &i in &resumed {
        sources.add(list.files[i].beside(dir, NEW), list.files[i].size, hash_at(i).filter(|&(_, pos)| done.contains(&(i, pos))));
    }
    if let Some(l) = &installed {
        for file in &l.files {
            // Un fichier inchangé vient d'être relu : ses bons morceaux sont déjà connus.
            if new.get(file.key.as_str()).is_none_or(|n| n.hash != file.hash) {
                sources.add_file(file.on_disk(dir), l, file);
            }
        }
    }
    if let Some(l) = &leftover {
        for file in &l.files {
            sources.add_file(file.beside(dir, REST), l, file);
            if half_placed {
                sources.add_file(file.on_disk(dir), l, file);
            }
        }
    }

    let mut wants: BTreeMap<usize, Vec<(usize, u64)>> = BTreeMap::new();
    for &i in &rebuild {
        for &(chunk, pos) in &list.files[i].pieces {
            if !done.contains(&(i, pos)) {
                wants.entry(chunk).or_default().push((i, pos));
            }
        }
    }
    let wants: Vec<Want> = wants.into_iter().map(|(chunk, places)| Want { chunk, places }).collect();
    let (reusable, mut missing): (Vec<Want>, Vec<Want>) =
        wants.into_iter().partition(|w| sources.chunks.contains_key(&list.chunks[w.chunk].hash));
    meter.expect(reusable.iter().map(|w| list.chunks[w.chunk].size).sum());
    let lost: Vec<AtomicBool> = reusable.iter().map(|_| AtomicBool::new(false)).collect();
    parallel(&job.control, reusable.len(), |n, buffer| {
        let want = &reusable[n];
        let chunk = &list.chunks[want.chunk];
        let found = sources.chunks[&chunk.hash].iter().any(|&(source, pos)| {
            let (path, size) = &sources.files[source];
            handles.open(path, path.extension().is_some_and(|e| e == "neuf"), *size).is_ok_and(|f| read_chunk(&f, pos, chunk, buffer))
        });
        if found {
            store(job, &handles, &want.places, buffer)?;
        }
        lost[n].store(!found, Ordering::Relaxed);
        meter.add(chunk.size);
        Ok(())
    })?;
    missing.extend(reusable.into_iter().zip(lost).filter(|(_, lost)| lost.load(Ordering::Relaxed)).map(|(want, _)| want));
    Ok(Plan { rebuild, missing })
}

/// Vérifie les morceaux de ces fichiers et rend les bons : (fichier, position).
fn check_pieces(
    job: &Job,
    meter: &Meter,
    handles: &Handles,
    files: &[usize],
    path: impl Fn(&GameFile) -> PathBuf + Sync,
) -> Result<HashSet<(usize, u64)>> {
    let list = &job.list;
    let work: Vec<(usize, usize, u64)> =
        files.iter().flat_map(|&i| list.files[i].pieces.iter().map(move |&(chunk, pos)| (i, chunk, pos))).collect();
    meter.expect(files.iter().map(|&i| list.files[i].size).sum());
    let good = Mutex::new(HashSet::new());
    parallel(&job.control, work.len(), |n, buffer| {
        let (i, chunk, pos) = work[n];
        let (file, chunk) = (&list.files[i], &list.chunks[chunk]);
        let path = path(file);
        // Les « .neuf » seront aussi écrits : autant les ouvrir une fois pour toutes.
        let write = path.extension().is_some_and(|e| e == "neuf");
        if handles.open(&path, write, file.size).is_ok_and(|f| read_chunk(&f, pos, chunk, buffer)) {
            good.lock().expect("morceaux").insert((i, pos));
        }
        meter.add(chunk.size);
        Ok(())
    })?;
    Ok(good.into_inner().expect("morceaux"))
}

/// Écrit un morceau vérifié partout où il sert.
fn store(job: &Job, handles: &Handles, places: &[(usize, u64)], data: &[u8]) -> Result<()> {
    for &(i, pos) in places {
        let file = &job.list.files[i];
        let path = file.beside(&job.dir, NEW);
        patient(|| handles.open(&path, true, file.size))
            .and_then(|f| write_at(&f, data, pos))
            .with_context(|| format!("écriture de {} impossible", path.display()))?;
    }
    Ok(())
}

/// Met de côté ce qu'a laissé l'installation interrompue d'une AUTRE version : ses « .neuf »
/// deviennent des « .reste », où l'on reprendra les morceaux encore utiles.
fn set_aside(job: &Job) -> Result<Option<List>> {
    let (dir, origin) = (&job.dir, job.options.origin.as_str());
    let pending = state_file(dir, PENDING);
    if let Ok(raw) = fs::read(&pending) {
        if raw == job.list.raw {
            return Ok(load_list(dir, LEFTOVER, origin));
        }
        drop_beside(dir, LEFTOVER, REST, origin)?;
        patient(|| fs::rename(&pending, state_file(dir, LEFTOVER))).context("reprise de l'installation impossible")?;
    }
    // Refait en entier si cette étape a elle-même été interrompue.
    let leftover = load_list(dir, LEFTOVER, origin);
    for file in leftover.iter().flat_map(|l| &l.files) {
        let from = file.beside(dir, NEW);
        if from.exists() {
            patient(|| fs::rename(&from, file.beside(dir, REST))).context("reprise de l'installation impossible")?;
        }
    }
    Ok(leftover)
}

/// Remplace les fichiers du jeu. C'est le seul moment où l'ancienne version est touchée.
fn place(job: &Job, rebuild: &[usize]) -> Result<()> {
    let (dir, list) = (&job.dir, &job.list);
    let origin = job.options.origin.as_str();

    // Tout doit être vraiment écrit avant de lâcher l'ancienne version.
    for &i in rebuild {
        let path = list.files[i].beside(dir, NEW);
        #[cfg(unix)]
        if list.files[i].path == list.executable {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        }
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|f| f.sync_all())
            .with_context(|| format!("écriture de {} impossible", path.display()))?;
    }

    // Fichiers de l'ancienne version que la nouvelle n'a plus. Après une mise en place interrompue
    // pour une autre version, ceux qu'elle avait déjà posés aussi.
    let keys: HashSet<&str> = list.files.iter().map(|f| f.key.as_str()).collect();
    let installed = load_list(dir, INSTALLED, origin);
    let half = load_list(dir, LEFTOVER, origin).filter(|_| state_file(dir, PLACING).exists());
    let gone: Vec<PathBuf> = installed
        .iter()
        .chain(&half)
        .flat_map(|l| &l.files)
        .filter(|f| !keys.contains(f.key.as_str()) && !job.kept.contains(&f.path))
        .map(|f| f.on_disk(dir))
        .filter(|path| path.is_file())
        .collect();

    if !rebuild.is_empty() || !gone.is_empty() {
        // Le jeu ne doit pas tourner : ni ses programmes, ni les fichiers à remplacer.
        let programs = installed.iter().chain([list]).flat_map(|l| &l.files).filter(|f| f.key.ends_with(".exe") || f.path == list.executable);
        let touched = rebuild.iter().map(|&i| &list.files[i]).chain(programs).map(|f| f.on_disk(dir));
        for path in touched.chain(gone.iter().cloned()).filter(|p| p.exists()) {
            ensure_closed(&path)?;
        }
        // À partir d'ici et jusqu'à la fin, le jeu n'est plus ni l'ancien ni le nouveau.
        write_state(dir, PLACING, b"")?;
    }
    for &i in rebuild {
        let path = list.files[i].on_disk(dir);
        if job.kept.contains(&list.files[i].path) && path.exists() {
            continue; // apparu pendant le téléchargement : c'est celui du joueur
        }
        patient(|| fs::rename(list.files[i].beside(dir, NEW), &path)).with_context(|| format!("remplacement de {} impossible", path.display()))?;
    }
    for path in &gone {
        remove(path).with_context(|| format!("suppression de {} impossible", path.display()))?;
        remove_empty_parents(dir, path);
    }
    // Ceux qui n'ont pas servi : fichier du joueur gardé, réparation arrêtée puis devenue inutile.
    for file in &list.files {
        remove(&file.beside(dir, NEW)).context("suppression impossible")?;
    }
    drop_beside(dir, LEFTOVER, REST, origin)?;

    // La liste en dernier : elle dit que tout ce qu'elle contient est en place.
    write_state(dir, INSTALLED, &list.raw)?;
    remove(&state_file(dir, PENDING)).context("suppression impossible")?;
    remove(&state_file(dir, PLACING)).context("suppression impossible")
}

// ---------- Téléchargement ----------

/// Réunit les morceaux qui se suivent dans un même paquet en demandes de `REQUEST_MAX` au plus.
fn group(list: &List, mut wants: Vec<Want>) -> VecDeque<VecDeque<Want>> {
    wants.sort_by_key(|w| (list.chunks[w.chunk].pack, list.chunks[w.chunk].pos));
    let mut groups: VecDeque<VecDeque<Want>> = VecDeque::new();
    for want in wants {
        let chunk = &list.chunks[want.chunk];
        let fits = |group: &&mut VecDeque<Want>| {
            let (first, last) = (&list.chunks[group[0].chunk], &list.chunks[group[group.len() - 1].chunk]);
            last.pack == chunk.pack && last.pos + last.size == chunk.pos && chunk.pos + chunk.size - first.pos <= REQUEST_MAX
        };
        match groups.back_mut().filter(fits) {
            Some(group) => group.push_back(want),
            None => groups.push_back(VecDeque::from([want])),
        }
    }
    groups
}

/// Pourquoi une demande n'est pas allée au bout.
enum Failure {
    /// Le joueur a demandé une pause ou un arrêt.
    Interrupted,
    /// Réseau coupé, serveur occupé : réessayer finit par marcher. Attente demandée par le serveur.
    Network(String, Option<Duration>),
    /// La réponse n'est pas ce qu'on a demandé : réessayer un peu, puis le dire.
    Wrong(String),
    /// Disque plein, fichier refusé : inutile de réessayer.
    Disk(anyhow::Error),
}

struct Fetcher {
    job: Arc<Job>,
    http: reqwest::Client,
    handles: Handles,
    queue: Mutex<VecDeque<VecDeque<Want>>>,
    /// Octets reçus, tant que leur morceau n'est pas reconnu mauvais.
    done: AtomicU64,
    /// Dernier octet reçu, toutes demandes confondues.
    last: Mutex<Instant>,
}

async fn download(job: &Arc<Job>, missing: Vec<Want>) -> Result<()> {
    let total: u64 = missing.iter().map(|w| job.list.chunks[w.chunk].size).sum();
    let http = reqwest::Client::builder()
        .user_agent(concat!("epicube-hub/", env!("CARGO_PKG_VERSION")))
        // Une connexion par demande : une perte sur l'une ne ralentit pas les autres.
        .http1_only()
        .connect_timeout(Duration::from_secs(15))
        // Une connexion muette est abandonnée puis rouverte.
        .read_timeout(Duration::from_secs(30))
        .build()?;
    let fetcher = Arc::new(Fetcher {
        job: job.clone(),
        http,
        handles: Handles::default(),
        queue: Mutex::new(group(&job.list, missing)),
        done: AtomicU64::new(0),
        last: Mutex::new(Instant::now()),
    });
    // Au premier échec la fonction s'arrête, et l'ensemble abandonné arrête les autres demandes.
    let mut workers = JoinSet::new();
    for _ in 0..REQUESTS {
        workers.spawn(fetcher.clone().work());
    }
    // Un signe régulier même quand rien n'arrive : la vitesse affichée doit retomber.
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    loop {
        tokio::select! {
            finished = workers.join_next() => match finished {
                Some(result) => result??,
                None => return Ok(()),
            },
            _ = tick.tick() => (job.report)(Step::Fetching { done: fetcher.done.load(Ordering::Relaxed), total }),
        }
    }
}

impl Fetcher {
    async fn work(self: Arc<Self>) -> Result<()> {
        loop {
            let next = self.queue.lock().expect("demandes").pop_front();
            let Some(group) = next else { return Ok(()) };
            self.fetch(group).await?;
        }
    }

    /// Télécharge un groupe de morceaux voisins, en autant de fois qu'il faut.
    async fn fetch(self: &Arc<Self>, mut group: VecDeque<Want>) -> Result<()> {
        // Début du morceau en cours, gardé d'un essai à l'autre : on reprend à l'octet près.
        let mut buffer = Vec::new();
        let (mut tries, mut wrong) = (0u32, 0u32);
        while !group.is_empty() {
            if self.job.control.ready().await? {
                self.touch();
            }
            let (before, mut received) = (group.len(), false);
            let Err(failure) = self.attempt(&mut group, &mut buffer, &mut received).await else {
                continue;
            };
            if received {
                tries = 0;
            }
            if group.len() < before {
                wrong = 0;
            }
            let (why, asked) = match failure {
                Failure::Interrupted => continue,
                Failure::Disk(e) => return Err(e),
                Failure::Wrong(why) => {
                    wrong += 1;
                    ensure!(wrong < WRONG_MAX, "{why}");
                    (why, None)
                }
                Failure::Network(why, asked) => (why, asked),
            };
            tries += 1;
            let silence = self.last.lock().expect("horloge").elapsed();
            if tries >= TRIES_MIN && silence >= self.job.options.give_up {
                bail!("plus rien n'arrive ({why}). Vérifiez votre connexion, puis reprenez : ce qui est téléchargé est gardé");
            }
            let wait = self.job.options.first_wait * (1u32 << (tries - 1).min(5)).min(30);
            self.job.control.sleep(asked.unwrap_or_default().max(wait)).await;
        }
        Ok(())
    }

    fn touch(&self) {
        *self.last.lock().expect("horloge") = Instant::now();
    }

    /// Une demande. Les morceaux reçus et vérifiés sortent de `group`, le début du suivant reste
    /// dans `buffer`, et `received` dit si des octets sont arrivés.
    async fn attempt(self: &Arc<Self>, group: &mut VecDeque<Want>, buffer: &mut Vec<u8>, received: &mut bool) -> Result<(), Failure> {
        let list = &self.job.list;
        let (Some(first), Some(last)) = (group.front(), group.back()) else { return Ok(()) };
        let (first, last) = (&list.chunks[first.chunk], &list.chunks[last.chunk]);
        let pack = &list.packs[first.pack];
        let (start, end) = (first.pos + buffer.len() as u64, last.pos + last.size);

        let mut orders = self.job.control.0.subscribe();
        let request = self.http.get(&pack.url).header(header::RANGE, format!("bytes={start}-{}", end - 1)).send();
        let mut response = tokio::select! {
            _ = interrupted(&mut orders) => return Err(Failure::Interrupted),
            response = request => response.map_err(network)?,
        };
        let status = response.status();
        match status {
            StatusCode::PARTIAL_CONTENT => {
                let range = response.headers().get(header::CONTENT_RANGE).and_then(|v| v.to_str().ok());
                if range != Some(format!("bytes {start}-{}/{}", end - 1, pack.size).as_str()) {
                    return Err(Failure::Wrong("le serveur n'envoie pas la partie demandée : les fichiers en ligne ont changé".into()));
                }
            }
            // Réponse complète : acceptable seulement si c'est ce qu'on voulait.
            StatusCode::OK if start == 0 && end == pack.size => {}
            StatusCode::OK => {
                return Err(Failure::Wrong("le serveur envoie tout le fichier au lieu de la partie demandée".into()));
            }
            StatusCode::FORBIDDEN | StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS => {
                let asked = response.headers().get(header::RETRY_AFTER).and_then(|v| v.to_str().ok()?.parse().ok());
                return Err(Failure::Network(format!("réponse {status}"), asked.map(|s: u64| Duration::from_secs(s.min(120)))));
            }
            _ if status.is_server_error() => return Err(Failure::Network(format!("réponse {status}"), None)),
            _ => return Err(Failure::Wrong(format!("un fichier du jeu est introuvable en ligne (réponse {status})"))),
        }

        loop {
            let part = tokio::select! {
                _ = interrupted(&mut orders) => return Err(Failure::Interrupted),
                part = response.chunk() => part.map_err(network)?,
            };
            let Some(part) = part else {
                return Err(Failure::Network("connexion coupée".into(), None));
            };
            *received = true;
            self.touch();
            let mut part = &part[..];
            while !part.is_empty() {
                // Des octets en trop : sans intérêt.
                let Some(want) = group.front() else { return Ok(()) };
                let chunk = &list.chunks[want.chunk];
                let size = chunk.size as usize;
                buffer.reserve_exact(size - buffer.len());
                let (taken, rest) = part.split_at(part.len().min(size - buffer.len()));
                buffer.extend_from_slice(taken);
                self.done.fetch_add(taken.len() as u64, Ordering::Relaxed);
                part = rest;
                if buffer.len() < size {
                    continue;
                }
                // Morceau complet : vérifié puis écrit, hors du fil qui sert le réseau.
                let (this, data, hash, places) = (self.clone(), std::mem::take(buffer), chunk.hash, want.places.clone());
                let stored = tokio::task::spawn_blocking(move || {
                    let good = digest(&data) == hash;
                    if good {
                        store(&this.job, &this.handles, &places, &data)?;
                    }
                    anyhow::Ok(good)
                });
                match stored.await.map_err(anyhow::Error::from).flatten() {
                    Ok(true) => {
                        group.pop_front();
                    }
                    Ok(false) => {
                        self.done.fetch_sub(chunk.size, Ordering::Relaxed);
                        return Err(Failure::Wrong("des données arrivent abîmées à chaque essai".into()));
                    }
                    Err(e) => return Err(Failure::Disk(e)),
                }
            }
            if group.is_empty() {
                return Ok(());
            }
        }
    }
}

fn network(e: reqwest::Error) -> Failure {
    let why = if e.is_timeout() {
        "délai dépassé"
    } else if e.is_connect() {
        "connexion impossible"
    } else {
        "connexion coupée"
    };
    Failure::Network(why.into(), None)
}

/// La CI ne lance que les essais dont le nom contient « game_auth::tests »
/// (`.github/workflows/build.yml`) : ce module porte ce nom pour que ceux-ci tournent aussi.
#[cfg(test)]
mod game_auth {
    mod tests;
}
