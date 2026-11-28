//! Migration bornée de l’ancienne adresse de développement des versions publiques.
pub const PRODUCTION_SERVER: &str = "https://epicube.ch";

pub fn legacy_server_upgrade(current: &str, development_override: bool) -> Option<&'static str> {
    if development_override {
        return None;
    }
    match current.trim().trim_end_matches('/') {
        "" | "http://127.0.0.1:8080" | "http://localhost:8080" => Some(PRODUCTION_SERVER),
        _ => None,
    }
}

/// Évite qu’une redirection HTTP vers HTTPS transforme la requête de connexion POST en GET.
pub fn normalize_server_url(current: &str) -> String {
    let value=current.trim().trim_end_matches('/');
    match value.to_ascii_lowercase().as_str() {
        "http://epicube.ch" | "http://epicube.ch:80" | "http://www.epicube.ch" | "https://www.epicube.ch" => PRODUCTION_SERVER.into(),
        _ => value.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn old_installer_loopback_uses_production() {
        assert_eq!(legacy_server_upgrade("http://127.0.0.1:8080", false), Some(PRODUCTION_SERVER));
        assert_eq!(legacy_server_upgrade(" http://localhost:8080/ ", false), Some(PRODUCTION_SERVER));
    }
    #[test] fn empty_old_setting_uses_production() {
        assert_eq!(legacy_server_upgrade("", false), Some(PRODUCTION_SERVER));
    }
    #[test] fn chosen_remote_servers_are_preserved() {
        for value in ["https://epicube.ch", "https://hub.example.org", "http://192.168.1.5:8080", "http://localhost:9000"] {
            assert_eq!(legacy_server_upgrade(value, false), None);
        }
    }
    #[test] fn public_http_uses_https_before_sending_credentials() {
        assert_eq!(normalize_server_url("http://epicube.ch/"), PRODUCTION_SERVER);
        assert_eq!(normalize_server_url(" https://www.epicube.ch/ "), PRODUCTION_SERVER);
        assert_eq!(normalize_server_url("http://localhost:9000/"), "http://localhost:9000");
        assert_eq!(normalize_server_url("https://hub.example.org/"), "https://hub.example.org");
    }
    #[test] fn explicit_development_setting_is_preserved() {
        assert_eq!(legacy_server_upgrade("http://127.0.0.1:8080", true), None);
    }
}
