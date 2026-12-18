//! Mesures pour le panneau d'administration : charge de la machine, requêtes servies, joueurs en
//! ligne, état des services. Une mesure est prise chaque minute et gardée quatre-vingt-dix jours
//! (table `metric_samples`) : les courbes survivent aux redémarrages.

use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};

use axum::{extract::Request, middleware::Next, response::Response};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sysinfo::{Disks, ProcessesToUpdate, System};

use crate::AppState;

/// Intervalle entre deux mesures, et durée de conservation.
const EVERY: Duration = Duration::from_secs(60);
const KEEP_DAYS: i32 = 90;
/// Résultats gardés par service : un jour de vérifications.
const CHECKS_KEPT: usize = 1440;

/// Requêtes servies depuis la dernière mesure.
#[derive(Default)]
pub struct Requests {
    count: AtomicU64,
    errors: AtomicU64,
    latency_us: AtomicU64,
    /// Depuis le démarrage.
    pub total: AtomicU64,
}

impl Requests {
    /// (requêtes, erreurs serveur, latence moyenne en ms) depuis l'appel précédent.
    fn take(&self) -> (u64, u64, f64) {
        let count = self.count.swap(0, Ordering::Relaxed);
        let errors = self.errors.swap(0, Ordering::Relaxed);
        let latency = self.latency_us.swap(0, Ordering::Relaxed);
        let avg = if count == 0 { 0.0 } else { latency as f64 / count as f64 / 1000.0 };
        (count, errors, avg)
    }
}

/// Compte chaque requête HTTP (hors flux longs : passerelle WebSocket).
pub async fn count_requests(
    axum::extract::State(state): axum::extract::State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let start = Instant::now();
    let response = next.run(req).await;
    let m = &state.metrics.requests;
    m.count.fetch_add(1, Ordering::Relaxed);
    m.total.fetch_add(1, Ordering::Relaxed);
    m.latency_us.fetch_add(start.elapsed().as_micros() as u64, Ordering::Relaxed);
    if response.status().is_server_error() {
        m.errors.fetch_add(1, Ordering::Relaxed);
    }
    response
}

/// Un service surveillé : site, jeu, base de données, comptes…
#[derive(Clone, Serialize)]
pub struct Service {
    pub name: String,
    pub target: String,
    pub ok: Option<bool>,
    pub detail: String,
    pub latency_ms: Option<f64>,
    pub checked_at: Option<DateTime<Utc>>,
    /// Depuis quand il est dans cet état.
    pub since: Option<DateTime<Utc>>,
    /// Part des vérifications réussies sur les dernières 24 heures (0 à 100).
    pub uptime: Option<f64>,
    #[serde(skip)]
    history: VecDeque<bool>,
}

/// Instantané de la machine.
#[derive(Clone, Serialize, Default)]
pub struct Machine {
    pub host: String,
    pub os: String,
    pub kernel: String,
    pub cores: usize,
    pub cpu: f32,
    pub load: [f64; 3],
    pub mem_used: u64,
    pub mem_total: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    pub uptime_s: u64,
    /// Le serveur Hub lui-même.
    pub process_mem: u64,
    pub process_cpu: f32,
    pub process_uptime_s: u64,
    /// Limite mémoire du conteneur, s'il y en a une.
    pub container_mem_limit: Option<u64>,
    pub disk_total: u64,
    pub disk_free: u64,
    pub disk_mount: String,
}

pub struct Metrics {
    pub requests: Requests,
    pub started: Instant,
    pub started_at: DateTime<Utc>,
    machine: Mutex<Machine>,
    services: Mutex<Vec<Service>>,
}

impl Metrics {
    pub fn new(services: Vec<(String, String)>) -> Metrics {
        Metrics {
            requests: Requests::default(),
            started: Instant::now(),
            started_at: Utc::now(),
            machine: Mutex::default(),
            services: Mutex::new(
                services
                    .into_iter()
                    .map(|(name, target)| Service {
                        name,
                        target,
                        ok: None,
                        detail: String::new(),
                        latency_ms: None,
                        checked_at: None,
                        since: None,
                        uptime: None,
                        history: VecDeque::new(),
                    })
                    .collect(),
            ),
        }
    }

    pub fn machine(&self) -> Machine {
        self.machine.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn services(&self) -> Vec<Service> {
        self.services.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn record(&self, name: &str, ok: bool, detail: String, latency_ms: Option<f64>) {
        let mut all = self.services.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = all.iter_mut().find(|s| s.name == name) else { return };
        let now = Utc::now();
        if s.ok != Some(ok) {
            s.since = Some(now);
        }
        s.ok = Some(ok);
        s.detail = detail;
        s.latency_ms = latency_ms;
        s.checked_at = Some(now);
        s.history.push_back(ok);
        while s.history.len() > CHECKS_KEPT {
            s.history.pop_front();
        }
        let good = s.history.iter().filter(|b| **b).count();
        s.uptime = Some(good as f64 * 100.0 / s.history.len() as f64);
    }
}

/// Services surveillés : `MONITOR_URLS` (« Nom=https://…, Autre=https://… »), en plus de la base,
/// du service de comptes et du relais (s'il est activé).
pub fn configured_services(auth_health: &str, relay: bool) -> Vec<(String, String)> {
    let raw = std::env::var("MONITOR_URLS")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "Site epicube.ch=https://epicube.ch/api/health,Epicube Craft=https://craft.epicube.ch/".into());
    let mut out = vec![
        ("Base de données".to_string(), "PostgreSQL".to_string()),
        ("Comptes".to_string(), auth_health.to_string()),
    ];
    if relay {
        out.push(("Relais des parties".to_string(), "TCP".to_string()));
    }
    for item in raw.split(',') {
        if let Some((name, url)) = item.split_once('=') {
            let (name, url) = (name.trim(), url.trim());
            if !name.is_empty() && (url.starts_with("http://") || url.starts_with("https://")) {
                out.push((name.to_string(), url.to_string()));
            }
        }
    }
    out
}

fn read_machine(sys: &mut System, storage: &std::path::Path) -> Machine {
    sys.refresh_cpu_usage();
    sys.refresh_memory();
    let pid = sysinfo::get_current_pid().ok();
    if let Some(pid) = pid {
        sys.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
    }
    let process = pid.and_then(|pid| sys.process(pid));
    let load = System::load_average().map(|l| [l.one, l.five, l.fifteen]).unwrap_or_default();
    // Le disque qui porte le stockage des jeux : le point de montage le plus long qui le contient.
    let storage = storage.canonicalize().unwrap_or_else(|_| storage.to_path_buf());
    let disks = Disks::new_with_refreshed_list().ok();
    let disk = disks.as_ref().and_then(|d| {
        d.iter()
            .filter(|d| storage.starts_with(d.mount_point()))
            .max_by_key(|d| d.mount_point().as_os_str().len())
    });
    Machine {
        host: System::host_name().unwrap_or_default(),
        os: System::long_os_version().unwrap_or_default(),
        kernel: System::kernel_version().unwrap_or_default(),
        cores: sys.cpus().len(),
        cpu: sys.global_cpu_usage(),
        load,
        mem_used: sys.used_memory(),
        mem_total: sys.total_memory(),
        swap_used: sys.used_swap(),
        swap_total: sys.total_swap(),
        uptime_s: System::uptime().unwrap_or_default(),
        process_mem: process.map(|p| p.memory()).unwrap_or_default(),
        process_cpu: process.map(|p| p.cpu_usage()).unwrap_or_default(),
        process_uptime_s: process.map(|p| p.run_time()).unwrap_or_default(),
        container_mem_limit: sys.cgroup_limits().map(|c| c.total_memory).filter(|t| *t > 0 && *t < sys.total_memory()),
        disk_total: disk.map(|d| d.total_space()).unwrap_or_default(),
        disk_free: disk.map(|d| d.available_space()).unwrap_or_default(),
        disk_mount: disk.map(|d| d.mount_point().display().to_string()).unwrap_or_default(),
    }
}

async fn check_services(state: &AppState) {
    let services = state.metrics.services();
    let checks = services.into_iter().map(|s| {
        let state = state.clone();
        async move {
            let start = Instant::now();
            let ms = || Some(start.elapsed().as_secs_f64() * 1000.0);
            match s.name.as_str() {
                "Base de données" => {
                    let r = sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(&state.db).await;
                    let detail = r.as_ref().err().map(|e| e.to_string()).unwrap_or_default();
                    state.metrics.record(&s.name, r.is_ok(), detail, ms());
                }
                "Relais des parties" => match &state.relay.public {
                    Some(public) => {
                        let addr = format!("127.0.0.1:{}", state.relay_port);
                        let r = tokio::time::timeout(Duration::from_secs(4), tokio::net::TcpStream::connect(addr)).await;
                        let ok = matches!(r, Ok(Ok(_)));
                        state.metrics.record(&s.name, ok, public.clone(), ms());
                    }
                    None => {}
                },
                _ => {
                    let r = state.http.get(&s.target).timeout(Duration::from_secs(8)).send().await;
                    match r {
                        Ok(res) => {
                            let code = res.status();
                            let ok = code.is_success() || code.is_redirection();
                            state.metrics.record(&s.name, ok, format!("HTTP {}", code.as_u16()), ms());
                        }
                        Err(e) => {
                            let detail = if e.is_timeout() { "Délai dépassé".into() } else { "Injoignable".into() };
                            state.metrics.record(&s.name, false, detail, None);
                        }
                    }
                }
            }
        }
    });
    futures_util::future::join_all(checks).await;
}

/// Mesure la machine et les services chaque minute, et l'écrit en base.
pub fn spawn_sampler(state: AppState) {
    tokio::spawn(async move {
        let mut sys = match System::new() {
            Ok(sys) => sys,
            Err(e) => {
                tracing::warn!("mesures de la machine indisponibles : {e}");
                return;
            }
        };
        // La première lecture du processeur sert de référence.
        sys.refresh_cpu_usage();
        tokio::time::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL).await;
        let mut tick = tokio::time::interval(EVERY);
        let mut round: u64 = 0;
        loop {
            tick.tick().await;
            let storage = state.storage_dir.as_ref().clone();
            let machine = read_machine(&mut sys, &storage);
            *state.metrics.machine.lock().unwrap_or_else(|e| e.into_inner()) = machine.clone();
            check_services(&state).await;

            let (online, in_game) = state.presence.counts();
            let (servers, server_players) = state.servers.counts();
            let (requests, errors, latency) = state.metrics.requests.take();
            let at = Utc::now();
            let r = sqlx::query(
                "INSERT INTO metric_samples (at, cpu, mem_used, mem_total, load1, online, in_game, servers, \
                 server_players, requests, errors, latency_ms) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) \
                 ON CONFLICT (at) DO NOTHING",
            )
            .bind(at)
            .bind(machine.cpu)
            .bind(machine.mem_used as i64)
            .bind(machine.mem_total as i64)
            .bind(machine.load[0] as f32)
            .bind(online as i32)
            .bind(in_game as i32)
            .bind(servers as i32)
            .bind(server_players as i32)
            .bind(requests as i32)
            .bind(errors as i32)
            .bind(latency as f32)
            .execute(&state.db)
            .await;
            if let Err(e) = r {
                tracing::warn!("mesure non enregistrée : {e}");
            }
            // Une fois par heure : les vieilles mesures s'en vont.
            if round % 60 == 0 {
                let _ = sqlx::query("DELETE FROM metric_samples WHERE at < now() - make_interval(days => $1)")
                    .bind(KEEP_DAYS)
                    .execute(&state.db)
                    .await;
            }
            round += 1;
        }
    });
}
