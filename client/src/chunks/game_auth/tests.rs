//! Essais de l'installation par morceaux, contre un petit serveur HTTP local qui sait répondre par
//! morceaux, couper la connexion, ralentir ou envoyer n'importe quoi.

use std::{
    io::{BufRead, BufReader},
    net::{TcpListener, TcpStream},
    sync::atomic::AtomicI64,
};

use serde_json::{json, Value};

use super::super::*;
use crate::{config::Paths, installer::uninstall_game};

/// Taille des morceaux et des paquets des jeux d'essai.
const PIECE: usize = 20_000;
const PACK: usize = 25 * PIECE;

// ---------- Serveur ----------

struct Server {
    origin: String,
    files: Mutex<HashMap<String, Vec<u8>>>,
    /// Octets de paquets envoyés.
    served: AtomicU64,
    /// Octets que le serveur enverra encore avant de ne plus répondre du tout.
    budget: AtomicI64,
    /// Octets envoyés au plus par connexion, coupée ensuite.
    per_request: AtomicUsize,
    ignore_range: AtomicBool,
    slow: AtomicBool,
}

impl Server {
    fn start() -> Arc<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Arc::new(Self {
            origin: format!("http://{}/", listener.local_addr().unwrap()),
            files: Mutex::default(),
            served: AtomicU64::new(0),
            budget: AtomicI64::new(i64::MAX),
            per_request: AtomicUsize::new(usize::MAX),
            ignore_range: AtomicBool::new(false),
            slow: AtomicBool::new(false),
        });
        let this = server.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let this = this.clone();
                std::thread::spawn(move || this.answer(stream));
            }
        });
        server
    }

    fn answer(&self, mut stream: TcpStream) -> io::Result<()> {
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let path = line.split(' ').nth(1).unwrap_or_default().to_string();
        let mut range = None;
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header)? == 0 || header == "\r\n" {
                break;
            }
            if let Some(value) = header.to_ascii_lowercase().strip_prefix("range: bytes=") {
                range = value.trim().split_once('-').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap()));
            }
        }
        if self.budget.load(Ordering::Relaxed) <= 0 {
            return Ok(());
        }
        // Comme GitHub : l'adresse publique renvoie vers un autre endroit.
        if let Some(name) = path.strip_prefix("/public/") {
            return write!(stream, "HTTP/1.1 302 Found\r\nLocation: /stock/{name}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
        let data = self.files.lock().unwrap().get(path.trim_start_matches("/stock/")).cloned();
        let Some(data) = data else {
            return write!(stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        };
        let body = match range.filter(|_| !self.ignore_range.load(Ordering::Relaxed)) {
            Some((start, end)) => {
                let total = data.len();
                write!(stream, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{total}\r\n")?;
                &data[start..=end]
            }
            None => {
                write!(stream, "HTTP/1.1 200 OK\r\n")?;
                &data[..]
            }
        };
        write!(stream, "Content-Length: {}\r\nConnection: close\r\n\r\n", body.len())?;
        let mut sent = 0;
        for part in body.chunks(4096) {
            let size = part.len();
            if sent + size > self.per_request.load(Ordering::Relaxed) || self.budget.fetch_sub(size as i64, Ordering::Relaxed) < size as i64 {
                return Ok(());
            }
            stream.write_all(part)?;
            self.served.fetch_add(size as u64, Ordering::Relaxed);
            sent += size;
            if self.slow.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        Ok(())
    }
}

// ---------- Jeux d'essai ----------

/// Des octets quelconques, toujours les mêmes pour la même graine.
fn data(seed: u64, len: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 32) as u8
        })
        .collect()
}

type Files = Vec<(&'static str, Vec<u8>)>;

/// Une version publiée, comme le fait l'outil `decoupe` (en plus simple : des morceaux tous pareils).
#[derive(Clone, Default)]
struct Published {
    raw: Vec<u8>,
    packs: Vec<(String, usize)>,
    chunks: Vec<(String, usize, usize, usize)>,
    /// Poids des morceaux nouveaux depuis la version d'avant.
    fresh: u64,
}

fn publish(server: &Server, version: &str, files: &Files, old: &Published) -> Published {
    let mut new = Published { fresh: 0, raw: Vec::new(), ..old.clone() };
    let mut contents: Vec<Vec<u8>> = Vec::new();
    let mut entries = Vec::new();
    for (path, content) in files {
        let mut indexes = Vec::new();
        for piece in content.chunks(PIECE) {
            let hash = hex::encode(digest(piece));
            let index = new.chunks.iter().position(|c| c.0 == hash).unwrap_or_else(|| {
                if contents.last().is_none_or(|p| p.len() + piece.len() > PACK) {
                    contents.push(Vec::new());
                    new.packs.push((format!("jeu-{version}-{:02}.morceaux", contents.len()), 0));
                }
                let pack = contents.last_mut().unwrap();
                new.chunks.push((hash, new.packs.len() - 1, pack.len(), piece.len()));
                pack.extend_from_slice(piece);
                new.packs.last_mut().unwrap().1 = pack.len();
                new.fresh += piece.len() as u64;
                new.chunks.len() - 1
            });
            indexes.push(index);
        }
        entries.push(json!({ "chemin": path, "taille": content.len(), "sha256": hex::encode(digest(content)), "morceaux": indexes }));
    }
    let first = new.packs.len() - contents.len();
    for (pack, content) in new.packs[first..].iter().zip(contents) {
        server.files.lock().unwrap().insert(pack.0.clone(), content);
    }
    let list = json!({
        "format": FORMAT, "version": version, "executable": "Jeu.exe",
        "taille": files.iter().map(|f| f.1.len()).sum::<usize>(),
        "paquets": new.packs.iter().map(|(name, size)| json!({ "url": format!("{}public/{name}", server.origin), "taille": size })).collect::<Vec<_>>(),
        "morceaux": new.chunks, "fichiers": entries,
    });
    new.raw = serde_json::to_vec(&list).unwrap();
    new
}

/// Un gros fichier (100 morceaux), un moyen, des petits, un vide.
fn game() -> Files {
    vec![
        ("Jeu.exe", data(1, 30_000)),
        ("Jeu/Content/Paks/jeu.ucas", data(2, 100 * PIECE)),
        ("Jeu/Content/Paks/jeu.pak", data(3, 90_001)),
        ("Jeu/Content/été.txt", b"bonjour".to_vec()),
        ("Jeu/Content/vide.bin", Vec::new()),
        ("Vieux/ancien.dll", data(4, 500)),
    ]
}

fn total(files: &Files) -> u64 {
    files.iter().map(|f| f.1.len() as u64).sum()
}

struct Bench {
    server: Arc<Server>,
    root: PathBuf,
    dir: PathBuf,
}

impl Bench {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("epicube-hub-test-{}", uuid::Uuid::new_v4()));
        let dir = Paths::at(root.clone()).game_dir("jeu");
        Self { server: Server::start(), root, dir }
    }

    fn options(&self) -> Options {
        Options {
            origin: self.server.origin.clone(),
            first_wait: Duration::from_millis(5),
            give_up: Duration::from_millis(200),
            ..Options::default()
        }
    }

    async fn install_with(&self, version: &Published, preserve: &[&str], control: Arc<Control>, options: Options) -> Result<Outcome> {
        self.server.served.store(0, Ordering::Relaxed);
        let preserve: Vec<String> = preserve.iter().map(|p| p.to_string()).collect();
        install(self.dir.clone(), version.raw.clone(), None, &preserve, control, Arc::new(|_| {}), options).await
    }

    async fn install(&self, version: &Published) -> Result<Outcome> {
        self.install_with(version, &[], Arc::new(Control::new()), self.options()).await
    }

    fn served(&self) -> u64 {
        self.server.served.load(Ordering::Relaxed)
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        fs::read(self.dir.join(path)).ok()
    }

    fn write(&self, path: &str, content: &[u8]) {
        let path = self.dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    /// Le jeu est là, entier, et rien ne traîne.
    fn assert_installed(&self, files: &Files) {
        for (path, content) in files {
            assert!(self.read(path).as_ref() == Some(content), "{path} n'est pas le bon");
        }
        assert_eq!(self.unfinished(), Vec::<String>::new());
        assert_eq!(local(&self.dir), Local { chunked: true, unfinished: false, broken: false });
    }

    /// Fichiers en construction ou mis de côté.
    fn unfinished(&self) -> Vec<String> {
        fn walk(dir: &Path, found: &mut Vec<String>) {
            for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if entry.path().is_dir() {
                    walk(&entry.path(), found);
                } else if name.ends_with(NEW) || name.ends_with(REST) {
                    found.push(name);
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.dir, &mut found);
        found
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn error(result: Result<Outcome>) -> String {
    format!("{:#}", result.err().expect("un échec était attendu"))
}

// ---------- Essais ----------

#[tokio::test(flavor = "multi_thread")]
async fn a_new_game_is_installed_from_its_chunks() {
    let bench = Bench::new();
    let files = game();
    let v1 = publish(&bench.server, "1.0.0", &files, &Published::default());
    let steps = Arc::new(Mutex::new((false, 0, 0, false)));
    let seen = steps.clone();
    let report: Report = Arc::new(move |step| {
        let mut seen = seen.lock().unwrap();
        match step {
            Step::Fetching { done, total } => (seen.0, seen.1, seen.2) = (true, done, total),
            Step::Placing => seen.3 = true,
            _ => {}
        }
    });
    let outcome = install(bench.dir.clone(), v1.raw.clone(), Some("1.0.0"), &[], Arc::new(Control::new()), report, bench.options()).await.unwrap();
    assert_eq!((outcome.executable.as_str(), outcome.rebuilt), ("Jeu.exe", files.len()));
    bench.assert_installed(&files);
    assert_eq!(bench.served(), total(&files));
    let seen = steps.lock().unwrap();
    assert!(seen.0 && seen.1 <= seen.2 && seen.2 == total(&files) && seen.3);

    // Déjà là et identique : rien n'est touché ni téléchargé.
    assert_eq!(bench.install(&v1).await.unwrap().rebuilt, 0);
    assert_eq!(bench.served(), 0);

    // L'archive d'une autre version jointe par erreur se voit.
    let wrong = install(bench.dir.clone(), v1.raw.clone(), Some("2.0.0"), &[], Arc::new(Control::new()), Arc::new(|_| {}), bench.options()).await;
    assert!(error(wrong).contains("version 1.0.0"));
}

/// Un petit jeu découpé par l'outil `decoupe` (dépôt de Moba Arena), archive et paquet tels quels.
#[tokio::test(flavor = "multi_thread")]
async fn a_game_made_by_the_real_tool_is_installed() {
    let bench = Bench::new();
    let archive = bench.root.join("essai.zip");
    fs::write(&archive, include_bytes!("decoupe/essai-windows-x86_64.zip")).unwrap();
    let raw = read_list(&archive).unwrap().unwrap();
    assert!(List::parse(raw.clone(), &Options::default().origin).is_ok());

    let pack = include_bytes!("decoupe/essai-1.0.0-01.morceaux").to_vec();
    bench.server.files.lock().unwrap().insert("essai-1.0.0-01.morceaux".into(), pack.clone());
    let raw = String::from_utf8(raw)
        .unwrap()
        .replace("https://github.com/Louisdelez/essai/releases/download/v1.0.0/", &format!("{}public/", bench.server.origin));
    bench.install(&Published { raw: raw.into_bytes(), ..Published::default() }).await.unwrap();
    let text = b"bonjour\n".to_vec();
    bench.assert_installed(&vec![
        ("Essai.exe", pack[..3000].to_vec()),
        ("Essai/Contenu/été & hiver.txt", text.clone()),
        ("Essai/double.txt", text),
        ("Essai/vide.bin", Vec::new()),
    ]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_interrupted_download_resumes_where_it_stopped() {
    let bench = Bench::new();
    let files = game();
    let v1 = publish(&bench.server, "1.0.0", &files, &Published::default());
    let cut = total(&files) * 6 / 10;
    bench.server.budget.store(cut as i64, Ordering::Relaxed);
    assert!(error(bench.install(&v1).await).contains("plus rien n'arrive"));
    // Rien n'est installé, tout ce qui est arrivé est gardé.
    assert!(bench.read("Jeu.exe").is_none());
    assert!(!bench.unfinished().is_empty());
    assert_eq!(local(&bench.dir), Local { chunked: false, unfinished: true, broken: false });

    bench.server.budget.store(i64::MAX, Ordering::Relaxed);
    bench.install(&v1).await.unwrap();
    bench.assert_installed(&files);
    // Au pire, le morceau en cours de chaque demande est à refaire.
    assert!(bench.served() <= total(&files) - cut + ((REQUESTS + 1) * PIECE) as u64, "{} octets retéléchargés", bench.served());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_flaky_connection_never_starts_over() {
    let bench = Bench::new();
    let files = game();
    let v1 = publish(&bench.server, "1.0.0", &files, &Published::default());
    // Coupée au milieu de chaque morceau : on n'avance que si l'on reprend à l'octet près.
    bench.server.per_request.store(PIECE * 2 / 3, Ordering::Relaxed);
    bench.install(&v1).await.unwrap();
    bench.assert_installed(&files);
    assert!(bench.served() <= total(&files) * 11 / 10, "{} octets", bench.served());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_downloads_only_what_changed() {
    let bench = Bench::new();
    let mut files = game();
    let v1 = publish(&bench.server, "1.0.0", &files, &Published::default());
    bench.install(&v1).await.unwrap();
    bench.write("Mods/le mien/mod.json", b"ajoute par le joueur");
    bench.write("Vieux/notes du joueur.txt", b"a moi");

    // Un morceau ajouté au début (tout se décale), un autre changé, un fichier en plus, un en moins.
    let big = &mut files[1].1;
    big[50 * PIECE] ^= 1;
    big.splice(0..0, data(20, PIECE));
    files.pop();
    files.push(("Jeu/Nouveau/niveau.umap", data(21, 1234)));
    let v2 = publish(&bench.server, "2.0.0", &files, &v1);
    assert_eq!(v2.fresh, 2 * PIECE as u64 + 1234);
    let outcome = bench.install(&v2).await.unwrap();
    assert_eq!(outcome.rebuilt, 2);
    assert_eq!(bench.served(), v2.fresh);
    bench.assert_installed(&files);
    assert!(bench.read("Vieux/ancien.dll").is_none(), "l'ancien fichier devait partir");
    assert!(bench.read("Vieux/notes du joueur.txt").is_some() && bench.read("Mods/le mien/mod.json").is_some());

    // Une fois le fichier du joueur parti, retirer le dernier fichier d'un dossier retire le dossier.
    files.pop();
    let v3 = publish(&bench.server, "3.0.0", &files, &v2);
    bench.install(&v3).await.unwrap();
    assert_eq!(bench.served(), 0);
    assert!(!bench.dir.join("Jeu/Nouveau").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_repair_downloads_only_what_is_damaged() {
    let bench = Bench::new();
    let files = game();
    let v1 = publish(&bench.server, "1.0.0", &files, &Published::default());
    bench.install(&v1).await.unwrap();
    let mut big = files[1].1.clone();
    big[42 * PIECE + 7] ^= 0xff;
    bench.write("Jeu/Content/Paks/jeu.ucas", &big);
    fs::remove_file(bench.dir.join("Vieux/ancien.dll")).unwrap();
    bench.write("Jeu/Saved/partie.sav", b"partie");

    let list = Published { raw: installed_list(&bench.dir).unwrap(), ..v1 };
    assert_eq!(bench.install(&list).await.unwrap().rebuilt, 2);
    assert_eq!(bench.served(), PIECE as u64 + 500);
    bench.assert_installed(&files);
    assert_eq!(bench.read("Jeu/Saved/partie.sav").unwrap(), b"partie");
}

#[tokio::test(flavor = "multi_thread")]
async fn saves_and_mods_are_never_replaced() {
    let bench = Bench::new();
    let preserve = ["jeu/saved", "mods"];
    let b = &bench;
    let install = |v: Published| async move { b.install_with(&v, &preserve, Arc::new(Control::new()), b.options()).await.unwrap() };
    let mut files = game();
    files.push(("Jeu/Saved/reglages.ini", b"par defaut".to_vec()));
    files.push(("Mods/exemple/mod.json", b"exemple".to_vec()));
    files.push(("Jeu/Saved/ancien.ini", b"ancien".to_vec()));
    let v1 = publish(&bench.server, "1.0.0", &files, &Published::default());
    install(v1.clone()).await;
    bench.assert_installed(&files);

    bench.write("Jeu/Saved/reglages.ini", b"ceux du joueur");
    bench.write("Mods/exemple/mod.json", b"modifie par le joueur");
    files.pop();
    files[7].1 = b"exemple, version 2".to_vec();
    files[6].1 = b"par defaut, version 2".to_vec();
    files.push(("Mods/exemple/nouveau.json", b"nouveau".to_vec()));
    let v2 = publish(&bench.server, "2.0.0", &files, &v1);
    install(v2).await;
    assert_eq!(bench.read("Jeu/Saved/reglages.ini").unwrap(), b"ceux du joueur");
    assert_eq!(bench.read("Mods/exemple/mod.json").unwrap(), b"modifie par le joueur");
    assert_eq!(bench.read("Jeu/Saved/ancien.ini").unwrap(), b"ancien");
    assert_eq!(bench.read("Mods/exemple/nouveau.json").unwrap(), b"nouveau");
    assert!(bench.unfinished().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_cut_while_replacing_files_is_finished() {
    let bench = Bench::new();
    let mut files = game();
    let v1 = publish(&bench.server, "1.0.0", &files, &Published::default());
    bench.install(&v1).await.unwrap();
    files[0].1 = data(30, 30_000);
    files[1].1[0] ^= 1;
    files.pop();
    let v2 = publish(&bench.server, "2.0.0", &files, &v1);

    // Le courant saute juste après le remplacement du premier fichier.
    write_state(&bench.dir, PENDING, &v2.raw).unwrap();
    write_state(&bench.dir, PLACING, b"").unwrap();
    bench.write("Jeu.exe", &files[0].1);
    assert_eq!(local(&bench.dir), Local { chunked: true, unfinished: true, broken: true });
    assert!(discard_from(&bench.dir, &bench.server.origin).is_err());

    bench.install(&v2).await.unwrap();
    bench.assert_installed(&files);
    assert!(bench.read("Vieux/ancien.dll").is_none());
    assert_eq!(bench.served(), PIECE as u64, "le premier fichier était déjà en place");

    // Même coupure, mais une version de plus est sortie entre-temps : ce que la 3 avait posé et
    // que la 4 n'a pas doit partir aussi.
    files.push(("Trois/seulement.dll", data(31, 700)));
    let v3 = publish(&bench.server, "3.0.0", &files, &v2);
    write_state(&bench.dir, PENDING, &v3.raw).unwrap();
    write_state(&bench.dir, PLACING, b"").unwrap();
    bench.write("Trois/seulement.dll", &files.last().unwrap().1);
    files.pop();
    let v4 = publish(&bench.server, "4.0.0", &files, &v3);
    bench.install(&v4).await.unwrap();
    bench.assert_installed(&files);
    assert!(!bench.dir.join("Trois").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_version_reuses_an_interrupted_download() {
    let bench = Bench::new();
    let mut files = game();
    let v1 = publish(&bench.server, "1.0.0", &files, &Published::default());
    let cut = total(&files) * 6 / 10;
    bench.server.budget.store(cut as i64, Ordering::Relaxed);
    bench.install(&v1).await.err().unwrap();
    bench.server.budget.store(i64::MAX, Ordering::Relaxed);

    files[1].1.splice(0..0, data(40, PIECE));
    let v2 = publish(&bench.server, "2.0.0", &files, &v1);
    bench.install(&v2).await.unwrap();
    bench.assert_installed(&files);
    assert!(bench.served() <= total(&files) - cut + ((REQUESTS + 1) * PIECE) as u64, "{} octets", bench.served());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_abandoned_download_gives_its_space_back() {
    let bench = Bench::new();
    let files = game();
    let v1 = publish(&bench.server, "1.0.0", &files, &Published::default());
    bench.server.budget.store(500_000, Ordering::Relaxed);
    bench.install(&v1).await.err().unwrap();
    discard_from(&bench.dir, &bench.server.origin).unwrap();
    assert!(!bench.dir.exists());

    // Pendant une mise à jour, seul le téléchargement part : le jeu installé reste.
    bench.server.budget.store(i64::MAX, Ordering::Relaxed);
    bench.install(&v1).await.unwrap();
    let mut newer = files.clone();
    newer[1].1 = data(50, 60 * PIECE);
    let v2 = publish(&bench.server, "2.0.0", &newer, &v1);
    bench.server.budget.store(300_000, Ordering::Relaxed);
    bench.install(&v2).await.err().unwrap();
    assert!(local(&bench.dir).unfinished);
    discard_from(&bench.dir, &bench.server.origin).unwrap();
    bench.assert_installed(&files);
}

#[tokio::test(flavor = "multi_thread")]
async fn damaged_data_is_never_written() {
    let bench = Bench::new();
    let files = game();
    let v1 = publish(&bench.server, "1.0.0", &files, &Published::default());
    let name = v1.packs[1].0.clone();
    bench.server.files.lock().unwrap().get_mut(&name).unwrap()[3 * PIECE] ^= 1;
    assert!(error(bench.install(&v1).await).contains("abîmées"));
    assert!(bench.read("Jeu.exe").is_none() && !bench.unfinished().is_empty());
    bench.server.files.lock().unwrap().get_mut(&name).unwrap()[3 * PIECE] ^= 1;
    bench.install(&v1).await.unwrap();
    bench.assert_installed(&files);

    // Un paquet disparu est annoncé comme tel.
    bench.server.files.lock().unwrap().remove(&name);
    fs::remove_file(bench.dir.join("Jeu/Content/Paks/jeu.ucas")).unwrap();
    assert!(error(bench.install(&v1).await).contains("introuvable en ligne"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_complete_answer_to_a_partial_request_is_refused() {
    let bench = Bench::new();
    let files = game();
    let v1 = publish(&bench.server, "1.0.0", &files, &Published::default());
    // Chaque demande couvre ici un paquet entier : la réponse complète est bien ce qu'on veut.
    bench.server.ignore_range.store(true, Ordering::Relaxed);
    bench.install(&v1).await.unwrap();
    bench.assert_installed(&files);
    // Plus maintenant : il ne manque qu'un petit fichier.
    fs::remove_file(bench.dir.join("Vieux/ancien.dll")).unwrap();
    assert!(error(bench.install(&v1).await).contains("tout le fichier"));
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_disk_space_is_said_before_writing_anything() {
    assert!(crate::disks::free_space(&std::env::temp_dir()).is_some_and(|free| free > 0));
    let bench = Bench::new();
    let files = game();
    let v1 = publish(&bench.server, "1.0.0", &files, &Published::default());
    let full = Options { free_space: |_| Some(SPACE_MARGIN + 1_000_000), ..bench.options() };
    let result = bench.install_with(&v1, &[], Arc::new(Control::new()), full).await;
    assert!(error(result).contains("pas assez de place"));
    assert!(bench.unfinished().is_empty() && bench.served() == 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_can_be_paused_then_stopped() {
    let bench = Arc::new(Bench::new());
    let files = game();
    let v1 = publish(&bench.server, "1.0.0", &files, &Published::default());
    bench.server.slow.store(true, Ordering::Relaxed);
    let control = Arc::new(Control::new());
    let (b, v, c) = (bench.clone(), v1.clone(), control.clone());
    let running = tokio::spawn(async move { b.install_with(&v, &[], c, b.options()).await });
    let wait = |ms| tokio::time::sleep(Duration::from_millis(ms));

    wait(250).await;
    control.set(Order::Pause);
    wait(250).await;
    let paused = bench.served();
    assert!(paused > 0 && paused < total(&files));
    // Plus long que le délai d'abandon : une pause n'est pas une panne.
    wait(400).await;
    assert_eq!(bench.served(), paused);
    control.set(Order::Run);
    wait(250).await;
    assert!(bench.served() > paused);

    control.set(Order::Stop);
    control.set(Order::Pause);
    let stopped = running.await.unwrap().err().unwrap();
    assert!(stopped.is::<Stopped>(), "{stopped:#}");
    assert!(bench.read("Jeu.exe").is_none() && !bench.unfinished().is_empty());

    bench.server.slow.store(false, Ordering::Relaxed);
    bench.install(&v1).await.unwrap();
    assert!(bench.served() < total(&files));
    bench.assert_installed(&files);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_save_made_during_the_download_is_kept() {
    let bench = Arc::new(Bench::new());
    let mut files = game();
    files.push(("Jeu/Saved/reglages.ini", b"par defaut".to_vec()));
    let v1 = publish(&bench.server, "1.0.0", &files, &Published::default());
    bench.server.slow.store(true, Ordering::Relaxed);
    let b = bench.clone();
    let running = tokio::spawn(async move { b.install_with(&v1, &["Jeu/Saved"], Arc::new(Control::new()), b.options()).await });
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(bench.read("Jeu.exe").is_none(), "le téléchargement devait encore durer");
    bench.write("Jeu/Saved/reglages.ini", b"ceux du joueur");
    running.await.unwrap().unwrap();
    assert_eq!(bench.read("Jeu/Saved/reglages.ini").unwrap(), b"ceux du joueur");
    files.pop();
    bench.assert_installed(&files);
}

/// Un vrai programme en cours : le remplacer est refusé tant qu'il tourne.
#[cfg(any(windows, target_os = "linux"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_running_game_is_never_replaced() {
    let (program, wait) = if cfg!(windows) { (r"C:\Windows\System32\cmd.exe", ["/c", "set /p x="]) } else { ("/bin/sh", ["-c", "read ligne"]) };
    let bench = Bench::new();
    let mut files = game();
    files[0].1 = fs::read(program).unwrap();
    let v1 = publish(&bench.server, "1.0.0", &files, &Published::default());
    bench.install(&v1).await.unwrap();
    let before = files.clone();
    let mut child = std::process::Command::new(bench.dir.join("Jeu.exe"))
        .args(wait)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();

    files[1].1[0] ^= 1;
    let v2 = publish(&bench.server, "2.0.0", &files, &v1);
    let refused = error(bench.install(&v2).await);
    assert!(refused.contains("encore ouvert (Jeu.exe)"), "{refused}");
    // L'ancienne version est intacte et toujours jouable.
    assert!(!local(&bench.dir).broken);
    assert!(before.iter().all(|(path, content)| bench.read(path).as_ref() == Some(content)));

    child.kill().unwrap();
    child.wait().unwrap();
    bench.install(&v2).await.unwrap();
    assert_eq!(bench.served(), 0, "tout était déjà téléchargé");
    bench.assert_installed(&files);
}

#[test]
fn uninstalling_keeps_nested_saves() {
    let bench = Bench::new();
    let paths = Paths::at(bench.root.clone());
    let fill = || {
        for path in ["Jeu.exe", "Jeu/Content/a.pak", "Jeu/Saved/Config/x.ini", "Jeu/Saved2/y", "Mods/m/mod.json", ".epicube/installe.json"] {
            bench.write(path, b"x");
        }
    };
    let preserve = ["jeu\\saved".to_string(), "mods".into(), "absent/rien".into(), "..".into(), "".into()];
    fill();
    uninstall_game(&paths, "jeu", &preserve, false).unwrap();
    assert!(bench.read("Jeu/Saved/Config/x.ini").is_some() && bench.read("Mods/m/mod.json").is_some());
    for gone in ["Jeu.exe", "Jeu/Content", "Jeu/Saved2", ".epicube"] {
        assert!(!bench.dir.join(gone).exists(), "{gone} devait partir");
    }
    fill();
    uninstall_game(&paths, "jeu", &preserve, true).unwrap();
    assert!(!bench.dir.exists());
    // Rien à garder sur le disque : le dossier part aussi.
    bench.write("Jeu/Content/a.pak", b"x");
    uninstall_game(&paths, "jeu", &preserve, false).unwrap();
    assert!(!bench.dir.exists());
}

fn small_list() -> Value {
    let hash = hex::encode(digest(b"abc"));
    json!({
        "format": FORMAT, "version": "1.0.0", "executable": "Jeu.exe", "taille": 6,
        "paquets": [{ "url": "https://github.com/a/b/releases/download/v1/p.morceaux", "taille": 3 }],
        "morceaux": [[hash, 0, 0, 3]],
        "fichiers": [
            { "chemin": "Jeu.exe", "taille": 3, "sha256": hash, "morceaux": [0] },
            { "chemin": "Jeu/a.pak", "taille": 3, "sha256": hash, "morceaux": [0] },
        ],
    })
}

fn accepted(list: &Value) -> bool {
    List::parse(serde_json::to_vec(list).unwrap(), &Options::default().origin).is_ok()
}

#[test]
fn dangerous_paths_are_refused() {
    let with = |path: &str| {
        let mut list = small_list();
        list["fichiers"][1]["chemin"] = path.into();
        accepted(&list)
    };
    for path in ["a", "Jeu/b c.pak", ".a/..b", "Jeu/été.txt", "console/com10", "Jeu/x.neuf.pak"] {
        assert!(with(path), "{path} devait être accepté");
    }
    for path in [
        "", "/a", "a/", "a//b", "..", "../a", "a/../b", "./a", "a/.", "C:/a", "C:a", "a\\b", "\\\\serveur\\a", "a:flux", "CON", "a/nul.txt",
        "Com1.dll", "LPT¹", "a /b", "a./b", "a?", "a*", "a\u{0}b", "a\nb", ".epicube/installe.json", ".Epicube/x", "a.neuf", "a.RESTE",
        // Même fichier que l'exécutable pour Windows, puis fichier et dossier à la fois.
        "jeu.EXE", "JEU.exe/b",
    ] {
        assert!(!with(path), "{path:?} devait être refusé");
    }
    assert!(!with(&"a".repeat(401)));
}

#[test]
fn inconsistent_lists_are_refused() {
    assert!(accepted(&small_list()));
    let changes: [(&str, Value); 13] = [
        ("/format", "epicube-morceaux/2".into()),
        ("/taille", 7.into()),
        ("/executable", "Autre.exe".into()),
        ("/paquets/0/url", "http://github.com/a/p".into()),
        ("/paquets/0/url", "https://github.com.exemple.org/p".into()),
        ("/paquets/0/url", "https://github.com@exemple.org/p".into()),
        ("/paquets/0/taille", 2.into()),
        ("/morceaux/0/0", "abc".into()),
        ("/morceaux/0/1", 1.into()),
        ("/morceaux/0/2", u64::MAX.into()),
        ("/morceaux/0/3", 0.into()),
        ("/fichiers/0/taille", 4.into()),
        ("/fichiers/0/morceaux", json!([1])),
    ];
    for (place, value) in changes {
        let mut list = small_list();
        *list.pointer_mut(place).unwrap() = value.clone();
        assert!(!accepted(&list), "{place} = {value} devait être refusé");
    }
}

#[test]
fn neighbouring_chunks_share_a_request() {
    let hash = hex::encode(digest(b""));
    let size = CHUNK_MAX;
    // Cinq morceaux qui se suivent, un trou, puis un autre paquet.
    let chunks = [(0, 0), (0, 1), (0, 2), (0, 3), (0, 4), (0, 6), (1, 0)];
    let list = json!({
        "format": FORMAT, "version": "1", "executable": "a", "taille": 7 * size,
        "paquets": [{ "url": "https://github.com/p", "taille": 7 * size }, { "url": "https://github.com/q", "taille": size }],
        "morceaux": chunks.map(|(pack, n)| json!([hash, pack, n * size, size])),
        "fichiers": [{ "chemin": "a", "taille": 7 * size, "sha256": hash, "morceaux": [0, 1, 2, 3, 4, 5, 6] }],
    });
    let list = List::parse(serde_json::to_vec(&list).unwrap(), "https://github.com/").unwrap();
    // Dans le désordre : c'est la place dans les paquets qui compte.
    let wants = [6, 3, 0, 5, 1, 4, 2].map(|chunk| Want { chunk, places: vec![] });
    let groups: Vec<Vec<usize>> = group(&list, wants.into()).iter().map(|g| g.iter().map(|w| w.chunk).collect()).collect();
    assert_eq!(groups, [vec![0, 1], vec![2, 3], vec![4], vec![5], vec![6]]);
}

#[test]
fn only_an_archive_with_a_list_is_treated_as_chunks() {
    let bench = Bench::new();
    let archive = bench.root.join("a.zip");
    let zip = |names: &[&str]| {
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        for name in names {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(b"contenu").unwrap();
        }
        zip.finish().unwrap();
        read_list(&archive).unwrap()
    };
    assert_eq!(zip(&["morceaux.json"]).unwrap(), b"contenu");
    assert!(zip(&["Jeu.exe", "Jeu/morceaux.json"]).is_none());
    fs::write(&archive, [0x1f, 0x8b, 0, 0]).unwrap();
    assert!(read_list(&archive).unwrap().is_none());
}

/// Installe un vrai jeu publié, avec ses vrais téléchargements, puis le répare. À lancer à la main :
/// `ESSAI_ZIP=<archive de la release> ESSAI_DOSSIER=<dossier> cargo test --release -p epicube-hub vrai_jeu -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "télécharge un jeu entier"]
async fn vrai_jeu_publie() {
    let archive = std::env::var("ESSAI_ZIP").expect("ESSAI_ZIP");
    let dir = PathBuf::from(std::env::var("ESSAI_DOSSIER").expect("ESSAI_DOSSIER"));
    let raw = read_list(Path::new(&archive)).unwrap().expect("archive sans liste");
    // ESSAI_ORIGINE : un serveur local à la place de GitHub, pour essayer avant de publier.
    let origin = std::env::var("ESSAI_ORIGINE").unwrap_or(Options::default().origin);
    let raw = String::from_utf8(raw).unwrap().replace(&Options::default().origin, &origin).into_bytes();
    let options = Options { origin, ..Options::default() };
    let start = std::time::Instant::now();
    let last = Mutex::new(std::time::Instant::now());
    let report: Report = Arc::new(move |step| {
        let mut last = last.lock().unwrap();
        if last.elapsed() < Duration::from_secs(15) {
            return;
        }
        *last = std::time::Instant::now();
        match step {
            Step::Checking { done, total } => println!("{:.0?} vérification {} / {}", start.elapsed(), bytes(done), bytes(total)),
            Step::Fetching { done, total } => println!("{:.0?} téléchargement {} / {}", start.elapsed(), bytes(done), bytes(total)),
            _ => println!("{:.0?} mise en place", start.elapsed()),
        }
    });
    for what in ["installation", "réparation"] {
        let done = install(dir.clone(), raw.clone(), None, &["Mods".into()], Arc::new(Control::new()), report.clone(), options.clone()).await.unwrap();
        println!("{:.0?} {what} : {} fichiers posés, {}", start.elapsed(), done.rebuilt, done.executable);
    }
    assert_eq!(local(&dir), Local { chunked: true, unfinished: false, broken: false });
}