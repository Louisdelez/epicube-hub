//! Icônes Lucide (https://lucide.dev, licence ISC : assets/LUCIDE-LICENSE).
//!
//! La police d'icônes est ajoutée en secours des polices de texte : un caractère d'icône
//! s'écrit donc directement dans un libellé, par exemple `format!("{PLAY}  Jouer")`.

pub const FONT: &[u8] = include_bytes!("../assets/lucide.ttf");

pub const CLOUD_OFF: char = '\u{e08d}';
pub const DISK: char = '\u{e0ed}';
pub const DOWNLOAD: char = '\u{e0b2}';
pub const FOLDER: char = '\u{e247}';
pub const LIBRARY: char = '\u{e100}';
pub const LOG_OUT: char = '\u{e10e}';
pub const PAUSE: char = '\u{e12e}';
pub const PLAY: char = '\u{e13c}';
pub const REFRESH: char = '\u{e145}';
pub const SEARCH: char = '\u{e151}';
pub const SETTINGS: char = '\u{e154}';
pub const STOP: char = '\u{e1b2}';
pub const STORE: char = '\u{e3e4}';
pub const USERS: char = '\u{e1a4}';
