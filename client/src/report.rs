//! Rapports de plantage et de problème : ce que l'application rassemble après une partie,
//! et ce qu'elle envoie au serveur si le joueur le demande.

use std::{fs, path::Path, process::ExitStatus, time::SystemTime};

use epicube_hub_shared::{
    current_arch, current_platform, ReportRequest, CRASH_FILE, REPORT_BODY_MAX, REPORT_MESSAGE_MAX,
};

use crate::config::{InstalledGame, Paths};

/// Part du rapport laissée au fichier de plantage et au journal avant l'ajustement final.
const CRASH_KEEP: usize = 12_000;
const LOG_KEEP: usize = 16_000;

/// Ce qu'on sait d'une partie qui vient de se terminer.
#[derive(Debug, Clone, Default)]
pub struct Ended {
    /// Le jeu ne s'est pas fermé normalement.
    pub failed: bool,
    pub exit_code: String,
    /// Contenu de `plantage.txt`, si le jeu l'a écrit pendant cette partie.
    pub crash: String,
    /// Fin de la sortie du jeu.
    pub log: String,
}

/// Les `max` premiers octets de `text`, sans couper un caractère.
fn head(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Les `max` derniers octets de `text`, sans couper un caractère.
fn tail(text: &str, max: usize) -> &str {
    let mut start = text.len().saturating_sub(max);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

fn read(path: &Path) -> String {
    fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

/// Code de fin lisible : « 101 », « 0xC0000005 » (Windows) ou « signal 11 » (macOS, Linux).
fn exit_text(status: &ExitStatus) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return format!("signal {signal}");
        }
    }
    match status.code() {
        // Windows range les arrêts brutaux dans de grands codes, lus en hexadécimal.
        Some(code) if !(0..=255).contains(&code) => format!("0x{:08X}", code as u32),
        Some(code) => code.to_string(),
        None => String::new(),
    }
}

/// Dossier où le jeu tourne : celui de son exécutable.
fn run_dir(paths: &Paths, slug: &str, game: &InstalledGame) -> std::path::PathBuf {
    let dir = paths.game_dir(slug);
    dir.join(&game.executable).parent().map_or(dir.clone(), Path::to_path_buf)
}

/// Rassemble l'état de fin d'une partie commencée à `started`.
pub fn collect(paths: &Paths, slug: &str, game: &InstalledGame, started: SystemTime, status: Option<ExitStatus>) -> Ended {
    let crash_file = run_dir(paths, slug, game).join(CRASH_FILE);
    // Un fichier plus ancien date d'une autre partie : il n'explique pas celle-ci.
    let fresh = fs::metadata(&crash_file).and_then(|m| m.modified()).is_ok_and(|at| at >= started);
    let crash = if fresh { read(&crash_file) } else { String::new() };
    Ended {
        failed: status.is_some_and(|s| !s.success()) || !crash.trim().is_empty(),
        exit_code: status.as_ref().map(exit_text).unwrap_or_default(),
        crash,
        log: read(&paths.game_log_file(slug)),
    }
}

/// Ce qu'on peut joindre à un signalement fait à la main : la dernière partie connue.
pub fn last_run(paths: &Paths, slug: &str, game: &InstalledGame) -> Ended {
    Ended {
        failed: false,
        exit_code: String::new(),
        crash: read(&run_dir(paths, slug, game).join(CRASH_FILE)),
        log: read(&paths.game_log_file(slug)),
    }
}

/// Met le rapport en forme : pièces jointes rognées pour tenir dans la taille acceptée.
/// Du journal on garde la fin (ce qui précède l'arrêt), du plantage le début (le message).
pub fn build(slug: &str, game_version: &str, kind: &str, ended: &Ended, message: &str) -> ReportRequest {
    let mut req = ReportRequest {
        game: slug.to_string(),
        game_version: game_version.to_string(),
        kind: kind.to_string(),
        hub_version: crate::VERSION.to_string(),
        platform: current_platform().to_string(),
        arch: current_arch().to_string(),
        exit_code: ended.exit_code.clone(),
        message: head(message.trim(), REPORT_MESSAGE_MAX).to_string(),
        crash: head(ended.crash.trim(), CRASH_KEEP).to_string(),
        log: tail(ended.log.trim(), LOG_KEEP).to_string(),
    };
    // Le JSON double certains caractères (retours à la ligne, guillemets) : on mesure le résultat.
    loop {
        let size = serde_json::to_vec(&req).map_or(0, |b| b.len());
        if size <= REPORT_BODY_MAX {
            return req;
        }
        // On rogne la plus grosse pièce jointe, pour qu'aucune ne disparaisse au profit de l'autre.
        // Jamais plus de la moitié à la fois : on remesure avant de continuer.
        let over = size - REPORT_BODY_MAX + 64;
        let keep = |len: usize| len - over.min(len / 2 + 1);
        if req.log.len() >= req.crash.len() && !req.log.is_empty() {
            req.log = tail(&req.log, keep(req.log.len())).to_string();
        } else if !req.crash.is_empty() {
            req.crash = head(&req.crash, keep(req.crash.len())).to_string();
        } else {
            req.message = head(&req.message, keep(req.message.len())).to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use epicube_hub_shared::REPORT_CRASH;

    #[test]
    fn cuts_never_split_a_character() {
        assert_eq!(head("été", 2), "é");
        assert_eq!(head("été", 1), "");
        assert_eq!(tail("été", 2), "é");
        assert_eq!(tail("abc", 10), "abc");
    }

    #[test]
    fn a_report_always_fits_and_keeps_the_end_of_the_log() {
        // Des retours à la ligne et des guillemets partout : le pire cas pour la taille en JSON.
        let ended = Ended {
            failed: true,
            exit_code: "101".into(),
            crash: format!("panicked at main.rs\n{}", "\"\n".repeat(20_000)),
            log: format!("{}dernière ligne", "\n\"é".repeat(20_000)),
        };
        let req = build("jeu", "1.0.0", REPORT_CRASH, &ended, &"m".repeat(10_000));
        assert!(serde_json::to_vec(&req).unwrap().len() <= REPORT_BODY_MAX);
        assert!(req.log.ends_with("dernière ligne"));
        assert!(req.crash.starts_with("panicked at main.rs"));
        assert_eq!(req.message.len(), REPORT_MESSAGE_MAX);
    }

    /// Un faux jeu qui écrit dans sa sortie, note son plantage et finit en erreur.
    #[cfg(unix)]
    #[test]
    fn a_game_that_crashes_is_detected_with_its_output() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("epicube-hub-test-{}", uuid::Uuid::new_v4()));
        let paths = Paths::at(root.clone());
        let game = InstalledGame { version: "1.0.0".into(), executable: "jeu.sh".into(), preserve: vec![], library: None };
        let dir = paths.game_dir("jeu");
        fs::create_dir_all(&dir).unwrap();
        let script = "#!/bin/sh\necho \"Rendu : essai\"\necho \"erreur fatale\" >&2\necho \"compte=$EPICUBE_JETON\"\necho \"panicked at main.rs\" > plantage.txt\nexit 101\n";
        fs::write(dir.join("jeu.sh"), script).unwrap();
        fs::set_permissions(dir.join("jeu.sh"), fs::Permissions::from_mode(0o755)).unwrap();

        let started = SystemTime::now() - std::time::Duration::from_secs(1);
        let mut child = crate::installer::launch_game(&paths, "jeu", &game, &[("EPICUBE_JETON", "abc")]).unwrap();
        let status = child.wait().ok();
        let ended = collect(&paths, "jeu", &game, started, status);
        assert!(ended.failed);
        assert_eq!(ended.exit_code, "101");
        assert_eq!(ended.crash.trim(), "panicked at main.rs");
        assert!(ended.log.contains("Rendu : essai") && ended.log.contains("erreur fatale"));
        assert!(ended.log.contains("compte=abc"), "le jeu doit toujours recevoir son environnement");
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn a_game_that_closes_normally_is_not_reported() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("epicube-hub-test-{}", uuid::Uuid::new_v4()));
        let paths = Paths::at(root.clone());
        let game = InstalledGame { version: "1.0.0".into(), executable: "jeu.sh".into(), preserve: vec![], library: None };
        let dir = paths.game_dir("jeu");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("jeu.sh"), "#!/bin/sh\necho bonjour\n").unwrap();
        fs::set_permissions(dir.join("jeu.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        let started = SystemTime::now();
        let mut child = crate::installer::launch_game(&paths, "jeu", &game, &[]).unwrap();
        let ended = collect(&paths, "jeu", &game, started, child.wait().ok());
        assert!(!ended.failed);
        assert_eq!(ended.exit_code, "0");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn only_a_crash_file_written_during_the_run_counts() {
        let root = std::env::temp_dir().join(format!("epicube-hub-test-{}", uuid::Uuid::new_v4()));
        let paths = Paths::at(root.clone());
        let game = InstalledGame { version: "1.0.0".into(), executable: "jeu".into(), preserve: vec![], library: None };
        let dir = paths.game_dir("jeu");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(CRASH_FILE), "ancien plantage").unwrap();

        let later = SystemTime::now() + std::time::Duration::from_secs(60);
        let ended = collect(&paths, "jeu", &game, later, None);
        assert!(!ended.failed && ended.crash.is_empty());

        let earlier = SystemTime::now() - std::time::Duration::from_secs(60);
        let ended = collect(&paths, "jeu", &game, earlier, None);
        assert!(ended.failed);
        assert_eq!(ended.crash, "ancien plantage");
        let _ = fs::remove_dir_all(root);
    }
}
