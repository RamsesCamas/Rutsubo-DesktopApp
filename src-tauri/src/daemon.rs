//! Ciclo de vida del daemon sidecar (criterio de aceptación: cero procesos
//! huérfanos).
//!
//! Al arrancar se sondea `GET /v1/health`: si un daemon ya corre (una sesión
//! `just dev`), se ADOPTA y no se lanza ni se mata nada al salir. Si no, se
//! lanza el sidecar y se espera health con timeout de 10 s. Al salir: SIGTERM,
//! espera de 5 s al flush de SQLite, kill forzado.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::async_runtime;
use tauri_plugin_shell::process::{CommandChild, CommandEvent};
use tauri_plugin_shell::ShellExt;

const HEALTH_URL: &str = "http://127.0.0.1:7431/v1/health";
const PROBE_TIMEOUT: Duration = Duration::from_millis(500);
const SPAWN_HEALTH_TIMEOUT: Duration = Duration::from_secs(10);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// Cómo llegó el daemon a estar disponible, y qué hacer al salir.
pub enum DaemonHandle {
    /// Ya corría (sesión de desarrollo): no lo tocamos al salir.
    Adopted,
    /// Lo lanzamos nosotros: hay que terminarlo limpiamente.
    Spawned(Mutex<Option<CommandChild>>),
}

impl DaemonHandle {
    /// Sondea health y, si hace falta, lanza el sidecar y espera a que
    /// responda. Bloquea hasta tener un daemon sano o error.
    pub fn ensure(app: &tauri::AppHandle) -> Result<Self, String> {
        if async_runtime::block_on(health_ok()) {
            return Ok(DaemonHandle::Adopted);
        }

        let mut command = app
            .shell()
            .sidecar("daemon")
            .map_err(|e| format!("no se pudo preparar el sidecar: {e}"))?;
        // Si hay relay configurado (feature C-2), pasárselo al daemon para que
        // pueda parearse y conectar; sin él, corre puramente local.
        if let Ok(relay) = std::env::var("RUTSUBO_RELAY_URL") {
            if !relay.is_empty() {
                command = command.env("RUTSUBO_RELAY_URL", relay);
            }
        }
        let (mut rx, child) = command
            .spawn()
            .map_err(|e| format!("no se pudo lanzar el daemon: {e}"))?;

        // Drena stdout/stderr del sidecar hacia el log (evita que su tubería
        // se llene y lo bloquee).
        async_runtime::spawn(async move {
            while let Some(event) = rx.recv().await {
                match event {
                    CommandEvent::Stdout(bytes) | CommandEvent::Stderr(bytes) => {
                        let line = String::from_utf8_lossy(&bytes);
                        eprintln!("[daemon] {}", line.trim_end());
                    }
                    CommandEvent::Terminated(payload) => {
                        eprintln!("[daemon] terminó (code={:?})", payload.code);
                        break;
                    }
                    _ => {}
                }
            }
        });

        let deadline = Instant::now() + SPAWN_HEALTH_TIMEOUT;
        while Instant::now() < deadline {
            if async_runtime::block_on(health_ok()) {
                return Ok(DaemonHandle::Spawned(Mutex::new(Some(child))));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        // Timeout: matar lo que sea que lanzamos y reportar.
        let _ = child.kill();
        Err("el daemon no respondió al health en 10 s".into())
    }

    /// Terminación limpia: SIGTERM → espera 5 s al flush de SQLite → kill.
    /// Adoptado: no se toca (su dueño es la sesión de desarrollo).
    pub fn shutdown(&self) {
        let DaemonHandle::Spawned(child) = self else {
            return;
        };
        let Some(child) = child.lock().unwrap().take() else {
            return;
        };
        let pid = child.pid();

        #[cfg(unix)]
        {
            // SIGTERM para que el daemon cierre SQLite ordenadamente.
            unsafe {
                libc::kill(pid as libc::pid_t, libc::SIGTERM);
            }
            let deadline = Instant::now() + SHUTDOWN_GRACE;
            while Instant::now() < deadline {
                // Señal 0: comprueba existencia sin afectar el proceso.
                let alive = unsafe { libc::kill(pid as libc::pid_t, 0) == 0 };
                if !alive {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            // No cerró a tiempo: kill forzado.
            let _ = child.kill();
        }
        #[cfg(not(unix))]
        {
            // Windows no tiene SIGTERM; el daemon con SQLite WAL sobrevive un
            // kill directo sin corromper la base.
            let _ = child.kill();
        }
    }
}

async fn health_ok() -> bool {
    let client = match reqwest::Client::builder().timeout(PROBE_TIMEOUT).build() {
        Ok(c) => c,
        Err(_) => return false,
    };
    client
        .get(HEALTH_URL)
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

/// Directorio de datos del daemon, con la MISMA resolución que
/// `rutsubo-daemon/src/config.rs` (RUTSUBO_DATA_DIR o ProjectDirs
/// "dev"/"rutsubo"/"rutsubo"). Mantener en sincronía con el core.
pub fn daemon_data_dir() -> Option<PathBuf> {
    match std::env::var("RUTSUBO_DATA_DIR") {
        Ok(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        _ => directories::ProjectDirs::from("dev", "rutsubo", "rutsubo")
            .map(|d| d.data_dir().to_path_buf()),
    }
}

/// Comando Tauri: abre el diálogo NATIVO de selección de carpeta del sistema
/// y devuelve la ruta absoluta elegida (o cadena vacía si se cancela). Evita
/// que el usuario escriba rutas absolutas a mano.
#[tauri::command]
pub async fn pick_folder(app: tauri::AppHandle) -> String {
    use tauri_plugin_dialog::DialogExt;
    app.dialog()
        .file()
        .blocking_pick_folder()
        .and_then(|p| p.into_path().ok())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Comando Tauri: entrega a la SPA el token local del daemon
/// (`<data_dir>/token`). Solo por el canal IPC, en memoria; nunca query
/// string ni archivo del frontend.
#[tauri::command]
pub fn get_local_token() -> Result<String, String> {
    let dir = daemon_data_dir().ok_or("no se pudo resolver el directorio de datos")?;
    let path = dir.join("token");
    let token = std::fs::read_to_string(&path)
        .map_err(|e| format!("no se pudo leer el token en {}: {e}", path.display()))?;
    let token = token.trim().to_owned();
    if token.is_empty() {
        return Err("el token del daemon está vacío".into());
    }
    Ok(token)
}
