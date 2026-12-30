//! Disques de l'ordinateur sur lesquels installer des jeux.
//!
//! Chaque disque a un seul dossier de jeux (« bibliothèque ») : celui de l'application sur le
//! disque où elle garde ses données, un dossier `JeuxEpicube` sur les autres.

use std::path::{Path, PathBuf};

use crate::config::Paths;

/// Dossier créé sur un disque pour y ranger les jeux.
pub const LIBRARY_DIR: &str = "JeuxEpicube";

#[derive(Clone, Debug, PartialEq)]
pub struct Disk {
    pub name: String,
    /// Dossier des jeux sur ce disque. `None` : celui de l'application.
    pub library: Option<PathBuf>,
    /// Dossier où arrivent les jeux, à montrer au joueur.
    pub folder: PathBuf,
    pub free: u64,
    pub total: u64,
    /// Faux si ce compte n'a pas le droit d'y écrire.
    pub writable: bool,
}

/// Un disque monté : son nom et l'endroit où il apparaît.
struct Mount {
    name: String,
    root: PathBuf,
}

/// Les disques utilisables, celui de l'application d'abord. Peut attendre le réveil d'un disque :
/// à appeler hors du fil de l'interface.
pub fn list(paths: &Paths) -> Vec<Disk> {
    let app = paths.app_games_dir();
    let home = directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf());
    arrange(mounts(), &app, home.as_deref())
}

fn arrange(mounts: Vec<Mount>, app: &Path, home: Option<&Path>) -> Vec<Disk> {
    // Le dossier de l'application peut être un lien vers un autre disque.
    let holder = |path: &Path| {
        let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let on = mounts.iter().enumerate().filter(|(_, m)| holds(&m.root, &real));
        on.max_by_key(|(_, m)| m.root.components().count()).map(|(i, _)| i)
    };
    let (app_disk, home_disk) = (holder(app), home.and_then(holder));

    let describe = |name: String, library: Option<PathBuf>| {
        let folder = library.clone().unwrap_or_else(|| app.to_path_buf());
        // Le dossier n'existe pas forcément encore : on interroge alors celui qui le contiendra.
        let probe = if folder.is_dir() { folder.as_path() } else { folder.parent()? };
        let (free, total) = space(probe)?;
        Some(Disk { name, library, writable: can_write(probe), folder, free, total })
    };
    let app_name = app_disk.map_or_else(|| "Disque de l'application".into(), |i| mounts[i].name.clone());
    let mut disks: Vec<Disk> = describe(app_name, None).into_iter().collect();
    for (i, mount) in mounts.iter().enumerate() {
        if Some(i) == app_disk {
            continue;
        }
        // On n'écrit pas à la racine du disque système : le dossier va chez le joueur.
        let parent = match home {
            Some(home) if Some(i) == home_disk => home,
            _ if mount.root == Path::new("/") => continue,
            _ => &mount.root,
        };
        disks.extend(describe(mount.name.clone(), Some(parent.join(LIBRARY_DIR))));
    }
    disks
}

#[cfg(not(windows))]
fn holds(root: &Path, path: &Path) -> bool {
    path.starts_with(root)
}

/// Windows écrit un même disque de plusieurs façons (« C:\ », « \\?\C:\ ») : on compare sa lettre.
#[cfg(windows)]
fn holds(root: &Path, path: &Path) -> bool {
    letter(root).is_some() && letter(root) == letter(path)
}

#[cfg(windows)]
fn letter(path: &Path) -> Option<u8> {
    use std::path::{Component, Prefix};
    match path.components().next()? {
        Component::Prefix(p) => match p.kind() {
            Prefix::Disk(l) | Prefix::VerbatimDisk(l) => Some(l.to_ascii_uppercase()),
            _ => None,
        },
        _ => None,
    }
}

/// Nom à donner à un disque débranché, d'après le dossier de jeux qu'il portait.
pub fn label(library: &Path) -> String {
    let root = library.parent().unwrap_or(library);
    root.file_name().map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Octets que ce compte peut encore écrire sur le disque de `dir`. `None` : on ne sait pas.
pub fn free_space(dir: &Path) -> Option<u64> {
    space(dir).map(|(free, _)| free)
}

/// Place libre et taille du disque de `dir`, en octets.
#[cfg(unix)]
#[allow(clippy::unnecessary_cast)] // ces champs n'ont pas la même taille sous macOS et sous Linux
fn space(dir: &Path) -> Option<(u64, u64)> {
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
    let block = stat.f_frsize as u64;
    Some((stat.f_bavail as u64 * block, stat.f_blocks as u64 * block))
}

#[cfg(unix)]
fn can_write(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return false };
    // SAFETY : `path` finit par un zéro.
    unsafe { libc::access(path.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
}

#[cfg(target_os = "macos")]
fn mounts() -> Vec<Mount> {
    use std::ffi::CStr;
    // SAFETY : un premier appel sans tampon donne le nombre de disques ; le second remplit au plus
    // la place réservée et dit combien d'entrées sont valides.
    let stats = unsafe {
        let count = libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT);
        let mut stats: Vec<libc::statfs> = Vec::with_capacity(count.max(0) as usize + 4);
        let size = stats.capacity() * size_of::<libc::statfs>();
        let count = libc::getfsstat(stats.as_mut_ptr(), size as libc::c_int, libc::MNT_NOWAIT);
        stats.set_len((count.max(0) as usize).min(stats.capacity()));
        stats
    };
    let mut found = Vec::new();
    for stat in stats {
        // SAFETY : le système termine ce nom par un zéro.
        let root = PathBuf::from(unsafe { CStr::from_ptr(stat.f_mntonname.as_ptr()) }.to_string_lossy().into_owned());
        // Le disque système se présente en lecture seule ; le dossier du joueur, lui, s'écrit.
        if root == Path::new("/") {
            found.push(Mount { name: system_name(), root });
            continue;
        }
        let hidden = (libc::MNT_RDONLY | libc::MNT_DONTBROWSE) as u32;
        let local = stat.f_flags & libc::MNT_LOCAL as u32 != 0;
        if local && stat.f_flags & hidden == 0 && root.starts_with("/Volumes") {
            let name = root.file_name().unwrap_or_default().to_string_lossy().into_owned();
            found.push(Mount { name, root });
        }
    }
    found
}

/// Nom du disque système : /Volumes contient un lien de ce nom vers « / ».
#[cfg(target_os = "macos")]
fn system_name() -> String {
    let entries = std::fs::read_dir("/Volumes").into_iter().flatten().flatten();
    entries
        .filter(|e| std::fs::read_link(e.path()).is_ok_and(|to| to == Path::new("/")))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .next()
        .unwrap_or_else(|| "Disque système".into())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn mounts() -> Vec<Mount> {
    parse_mounts(&std::fs::read_to_string("/proc/mounts").unwrap_or_default())
}

/// Lit la liste des disques montés de Linux : « appareil dossier système options … ».
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn parse_mounts(text: &str) -> Vec<Mount> {
    let mut found: Vec<(&str, Mount)> = Vec::new();
    for line in text.lines() {
        let mut fields = line.split(' ');
        let (Some(device), Some(root), Some(_), Some(options)) = (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let root = root.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\");
        let system = ["/boot", "/efi", "/snap", "/var", "/usr", "/etc", "/nix", "/run/host"];
        if !device.starts_with("/dev/")
            || device.starts_with("/dev/loop")
            || options.split(',').any(|o| o == "ro")
            || system.iter().any(|s| Path::new(&root).starts_with(s))
        {
            continue;
        }
        let root = PathBuf::from(root);
        let name = root.file_name().map_or_else(|| "Disque système".into(), |n| n.to_string_lossy().into_owned());
        // Un même disque peut être monté à plusieurs endroits (« / » et « /home » en btrfs).
        if !found.iter().any(|(d, _)| *d == device) {
            found.push((device, Mount { name, root }));
        }
    }
    found.into_iter().map(|(_, m)| m).collect()
}

#[cfg(windows)]
fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

#[cfg(windows)]
fn space(dir: &Path) -> Option<(u64, u64)> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY : le chemin finit par un zéro, `free` et `total` vivent pendant l'appel, la dernière
    // sortie est facultative.
    let ok = unsafe { GetDiskFreeSpaceExW(wide(dir).as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    (ok != 0).then_some((free, total))
}

/// Windows ne dit pas simplement si un dossier s'écrit : un refus éventuel est signalé à
/// l'installation. Les disques en lecture seule sont déjà écartés.
#[cfg(windows)]
fn can_write(_dir: &Path) -> bool {
    true
}

#[cfg(windows)]
fn mounts() -> Vec<Mount> {
    use windows_sys::Win32::{
        Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW},
        System::Diagnostics::Debug::{SetThreadErrorMode, SEM_FAILCRITICALERRORS},
    };
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    const READ_ONLY_VOLUME: u32 = 0x0008_0000;
    let mut found = Vec::new();
    let mut previous = 0;
    // SAFETY : appels sans pointeur, sauf `previous` qui vit pendant l'appel. Sans ce réglage,
    // Windows ouvrirait une fenêtre d'erreur pour un lecteur de cartes vide.
    let drives = unsafe {
        SetThreadErrorMode(SEM_FAILCRITICALERRORS, &mut previous);
        GetLogicalDrives()
    };
    for letter in (0..26u8).filter(|i| drives & (1 << i) != 0).map(|i| (b'A' + i) as char) {
        let root = PathBuf::from(format!("{letter}:\\"));
        let path = wide(&root);
        let mut label = [0u16; 261];
        let mut flags = 0u32;
        // SAFETY : `path` finit par un zéro, `label` et `flags` vivent pendant l'appel, la taille
        // donnée est celle de `label`, les autres sorties sont facultatives.
        let usable = unsafe {
            matches!(GetDriveTypeW(path.as_ptr()), REMOVABLE | FIXED)
                && GetVolumeInformationW(
                    path.as_ptr(),
                    label.as_mut_ptr(),
                    label.len() as u32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    &mut flags,
                    std::ptr::null_mut(),
                    0,
                ) != 0
        };
        if !usable || flags & READ_ONLY_VOLUME != 0 {
            continue;
        }
        let end = label.iter().position(|c| *c == 0).unwrap_or(label.len());
        let label = String::from_utf16_lossy(&label[..end]);
        let label = if label.trim().is_empty() { "Disque local".into() } else { label };
        found.push(Mount { name: format!("{label} ({letter}:)"), root });
    }
    // SAFETY : rend le réglage d'origine ; l'ancienne valeur n'est pas demandée.
    unsafe { SetThreadErrorMode(previous, std::ptr::null_mut()) };
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_disk_is_always_listed_first() {
        let root = std::env::temp_dir().join(format!("epicube-hub-test-{}", uuid::Uuid::new_v4()));
        let paths = Paths::at(root.clone());
        let disks = list(&paths);
        assert_eq!(disks[0].library, None);
        assert_eq!(disks[0].folder, paths.app_games_dir());
        assert!(disks[0].writable && disks[0].total >= disks[0].free && disks[0].total > 0);
        // Un disque n'apparaît qu'une fois.
        for (i, disk) in disks.iter().enumerate() {
            assert!(disks[i + 1..].iter().all(|d| d.folder != disk.folder), "{disks:?}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// Le dossier de l'application peut être un lien vers un autre disque : c'est lui qui compte.
    #[cfg(unix)]
    #[test]
    fn a_linked_app_folder_belongs_to_the_disk_it_points_to() {
        let base = std::env::temp_dir().canonicalize().unwrap().join(format!("epicube-hub-test-{}", uuid::Uuid::new_v4()));
        let (main, other, home) = (base.join("principal"), base.join("autre"), base.join("principal/moi"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(other.join("donnees")).unwrap();
        std::os::unix::fs::symlink(other.join("donnees"), home.join("app")).unwrap();
        let mounts = vec![
            Mount { name: "Principal".into(), root: main.clone() },
            Mount { name: "Autre".into(), root: other },
        ];
        let disks = arrange(mounts, &home.join("app"), Some(&home));
        assert_eq!(disks.len(), 2);
        assert_eq!((disks[0].name.as_str(), &disks[0].library), ("Autre", &None));
        assert_eq!((disks[1].name.as_str(), &disks[1].library), ("Principal", &Some(home.join(LIBRARY_DIR))));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn linux_mounts_keep_only_real_disks() {
        let text = "proc /proc proc rw 0 0\n\
                    /dev/nvme0n1p2 / btrfs rw,noatime 0 0\n\
                    /dev/nvme0n1p2 /home btrfs rw 0 0\n\
                    /dev/nvme0n1p1 /boot/efi vfat rw 0 0\n\
                    /dev/loop3 /snap/core ext4 ro 0 0\n\
                    /dev/sr0 /media/moi/CD iso9660 ro 0 0\n\
                    /dev/sdb1 /media/moi/Mon\\040disque ext4 rw 0 0\n";
        let found: Vec<_> = parse_mounts(text).into_iter().map(|m| (m.name, m.root)).collect();
        assert_eq!(
            found,
            [("Disque système".into(), PathBuf::from("/")), ("Mon disque".into(), PathBuf::from("/media/moi/Mon disque"))]
        );
    }

    #[test]
    fn an_unplugged_disk_keeps_a_name() {
        assert_eq!(label(Path::new("/Volumes/Dev/JeuxEpicube")), "Dev");
    }
}
