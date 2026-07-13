//! Login con Google del escritorio (C-2, M1). Flujo de "app instalada": OAuth
//! loopback con PKCE (S256) en el navegador del SISTEMA — nunca un WebView
//! embebido (prohibido: el usuario no puede verificar el candado/URL). El
//! id_token se canjea en el relay por un device_token de CLIENTE, y con él se
//! PAREA el daemon local a la cuenta, de modo que las sesiones locales del
//! escritorio pasan a verse en el móvil y la web. El transporte propio del
//! escritorio sigue siendo local (rápido); Google solo unifica la cuenta.
//!
//! Ningún secreto en el repo: el client ID (Web u "app de escritorio") llega
//! del frontend/entorno; el device_token se guarda en `<data_dir>/…` con 0600.

use std::io::Write as _;
use std::path::Path;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use rand::RngCore as _;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::daemon::{daemon_data_dir, get_local_token};

/// device_token de cliente del escritorio (canje de Google). Distinto del
/// `relay_token` del daemon (que escribe el propio daemon al parear).
const RELAY_CLIENT_TOKEN_FILE: &str = "relay_client_token";
const DAEMON_LOCAL: &str = "http://127.0.0.1:7431";
const GOOGLE_AUTH: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GOOGLE_TOKEN: &str = "https://oauth2.googleapis.com/token";
/// Espera máxima a que el usuario complete el consentimiento en el navegador.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
/// Puerto FIJO del loopback: un client de Google tipo "Web application" exige
/// que la redirect URI registrada coincida EXACTA (incluido el puerto), así
/// que no puede ser aleatorio. Registrar `http://127.0.0.1:53682` en Google
/// Cloud (con un client "Desktop app" el puerto podría ser cualquiera).
const LOOPBACK_PORT: u16 = 53682;

/// Base del relay: parámetro del frontend o `RUTSUBO_RELAY_URL` (dev por
/// defecto). Debe coincidir con la del sidecar (ver `daemon::relay_base`).
fn relay_base(param: Option<String>) -> String {
    param
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("RUTSUBO_RELAY_URL").ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "http://127.0.0.1:8443".to_owned())
        .trim_end_matches('/')
        .to_owned()
}

fn rand_b64url(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::rng().fill_bytes(&mut buf);
    B64URL.encode(buf)
}

/// PKCE (RFC 7636): verifier aleatorio + challenge S256.
fn pkce() -> (String, String) {
    let verifier = rand_b64url(32);
    let challenge = B64URL.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

fn write_0600(path: &Path, contents: &str) -> std::io::Result<()> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    opts.open(path)?.write_all(contents.as_bytes())
}

// ---- Canje en el relay + pairing del daemon (compartido por Google y dev) ----

#[derive(Deserialize)]
struct GoogleResponse {
    device_token: String,
    #[allow(dead_code)]
    account_id: String,
}

/// Canjea un id_token (real o `dev:sub:correo`) por un device_token de cliente,
/// lo guarda 0600 y parea el daemon local. Devuelve el correo mostrado.
async fn exchange_and_pair(relay: &str, id_token: &str, email: &str) -> Result<String, String> {
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{relay}/v1/auth/google"))
        .json(&serde_json::json!({
            "id_token": id_token,
            "device": { "kind": "desktop", "name": "Escritorio" }
        }))
        .send()
        .await
        .map_err(|e| format!("no se pudo alcanzar el relay: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("canje rechazado ({})", resp.status()));
    }
    let google: GoogleResponse = resp.json().await.map_err(|e| e.to_string())?;

    let dir = daemon_data_dir().ok_or("no se pudo resolver el directorio de datos")?;
    write_0600(&dir.join(RELAY_CLIENT_TOKEN_FILE), &google.device_token)
        .map_err(|e| format!("no se pudo guardar el token del relay: {e}"))?;

    auto_pair(relay, &google.device_token).await?;
    Ok(email.to_owned())
}

/// Parea el daemon local a la cuenta: pubkey del daemon → código en el relay →
/// el daemon lo reclama (firma con su clave) y abre la conexión saliente.
async fn auto_pair(relay: &str, device_token: &str) -> Result<(), String> {
    let local = get_local_token()?;
    let http = reqwest::Client::new();

    // 1) pubkey de pairing del daemon.
    let status: serde_json::Value = http
        .get(format!("{DAEMON_LOCAL}/v1/relay/status"))
        .bearer_auth(&local)
        .send()
        .await
        .map_err(|e| format!("no se pudo leer el estado del daemon: {e}"))?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let pubkey = status["pubkey_b64"]
        .as_str()
        .ok_or("el daemon no expuso su pubkey de pairing")?;

    // 2) código de pairing en el relay (autenticado como el cliente).
    let code_resp = http
        .post(format!("{relay}/v1/pairing/codes"))
        .bearer_auth(device_token)
        .json(&serde_json::json!({ "daemon_pubkey": pubkey }))
        .send()
        .await
        .map_err(|e| format!("no se pudo crear el código de pairing: {e}"))?;
    if !code_resp.status().is_success() {
        return Err(format!("el relay rechazó el código ({})", code_resp.status()));
    }
    let code_body: serde_json::Value = code_resp.json().await.map_err(|e| e.to_string())?;
    let code = code_body["code"].as_str().ok_or("respuesta sin código")?;

    // 3) el daemon reclama el código y conecta.
    let pair_resp = http
        .post(format!("{DAEMON_LOCAL}/v1/relay/pair"))
        .bearer_auth(&local)
        .json(&serde_json::json!({ "code": code }))
        .send()
        .await
        .map_err(|e| format!("el daemon no pudo parear: {e}"))?;
    if !pair_resp.status().is_success() {
        return Err(format!("pairing rechazado por el daemon ({})", pair_resp.status()));
    }
    Ok(())
}

// ---- Comandos Tauri ----

/// Login real con Google (navegador del sistema + loopback PKCE). Requiere el
/// client ID (Web o "app de escritorio"). Verificación E2E: usa `dev_login`.
#[tauri::command]
pub async fn google_login(
    app: tauri::AppHandle,
    google_client_id: String,
    relay_http: Option<String>,
) -> Result<String, String> {
    use tauri_plugin_opener::OpenerExt as _;
    // Client ID: del frontend (VITE_GOOGLE_CLIENT_ID) o del entorno.
    let google_client_id = if google_client_id.is_empty() {
        std::env::var("GOOGLE_CLIENT_ID").unwrap_or_default()
    } else {
        google_client_id
    };
    if google_client_id.is_empty() {
        return Err("falta el client ID de Google (VITE_GOOGLE_CLIENT_ID o GOOGLE_CLIENT_ID)".into());
    }
    let relay = relay_base(relay_http);
    let (verifier, challenge) = pkce();
    let state = rand_b64url(16);

    // Loopback en puerto fijo (ver LOOPBACK_PORT) para capturar el redirect.
    let server = tiny_http::Server::http(format!("127.0.0.1:{LOOPBACK_PORT}")).map_err(|e| {
        format!("no se pudo abrir el loopback en el puerto {LOOPBACK_PORT} (¿ocupado?): {e}")
    })?;
    let redirect_uri = format!("http://127.0.0.1:{LOOPBACK_PORT}");

    let auth_url = format!(
        "{GOOGLE_AUTH}?response_type=code&client_id={cid}&redirect_uri={redir}\
         &scope={scope}&code_challenge={ch}&code_challenge_method=S256&state={state}",
        cid = urlencoding(&google_client_id),
        redir = urlencoding(&redirect_uri),
        scope = urlencoding("openid email"),
        ch = urlencoding(&challenge),
        state = urlencoding(&state),
    );
    app.opener()
        .open_url(auth_url, None::<&str>)
        .map_err(|e| format!("no se pudo abrir el navegador: {e}"))?;

    // Esperar el redirect (en un hilo bloqueante; tiny_http es síncrono).
    let expected_state = state.clone();
    let code = tauri::async_runtime::spawn_blocking(move || wait_for_code(&server, &expected_state))
        .await
        .map_err(|e| e.to_string())??;

    // code → id_token. Con un client "Desktop app" basta PKCE; con uno "Web
    // application" Google exige además el client_secret (por entorno; para
    // apps instaladas Google mismo lo trata como no-confidencial).
    let client_secret = std::env::var("GOOGLE_CLIENT_SECRET").unwrap_or_default();
    let mut form: Vec<(&str, &str)> = vec![
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("client_id", google_client_id.as_str()),
        ("redirect_uri", redirect_uri.as_str()),
        ("code_verifier", verifier.as_str()),
    ];
    if !client_secret.is_empty() {
        form.push(("client_secret", client_secret.as_str()));
    }
    let http = reqwest::Client::new();
    let token_resp = http
        .post(GOOGLE_TOKEN)
        .form(&form)
        .send()
        .await
        .map_err(|e| format!("intercambio de código falló: {e}"))?;
    if !token_resp.status().is_success() {
        // Google detalla el motivo en el cuerpo (error/error_description);
        // p. ej. "client_secret is missing" ⇒ la app se abrió sin el .bat que
        // configura el entorno.
        let status = token_resp.status();
        let body = token_resp.text().await.unwrap_or_default();
        let hint = if body.contains("client_secret is missing") {
            " — abre la app con Rutsubo-con-relay.bat (configura GOOGLE_CLIENT_SECRET)"
        } else {
            ""
        };
        return Err(format!("Google rechazó el código ({status}): {body}{hint}"));
    }
    let tokens: serde_json::Value = token_resp.json().await.map_err(|e| e.to_string())?;
    let id_token = tokens["id_token"]
        .as_str()
        .ok_or("Google no devolvió id_token")?;
    let email = email_from_jwt(id_token);

    exchange_and_pair(&relay, id_token, &email).await
}

/// Login "dev": canjea `dev:sub:correo` (requiere el relay con
/// RELAY_GOOGLE_DEV=1). Para verificación E2E sin el client ID real.
#[tauri::command]
pub async fn dev_login(email: String, relay_http: Option<String>) -> Result<String, String> {
    let email = email.trim();
    if !email.contains('@') {
        return Err("correo inválido".into());
    }
    let relay = relay_base(relay_http);
    let id_token = format!("dev:sub-{email}:{email}");
    exchange_and_pair(&relay, &id_token, email).await
}

/// Entrega a la SPA el device_token de cliente del relay (si se inició sesión).
#[tauri::command]
pub fn get_relay_token() -> Result<String, String> {
    let dir = daemon_data_dir().ok_or("no se pudo resolver el directorio de datos")?;
    let token = std::fs::read_to_string(dir.join(RELAY_CLIENT_TOKEN_FILE))
        .map_err(|e| format!("sin sesión de relay: {e}"))?;
    let token = token.trim().to_owned();
    if token.is_empty() {
        return Err("el token del relay está vacío".into());
    }
    Ok(token)
}

// ---- Utilidades ----

/// Espera un request en el loopback, valida `state` y devuelve el `code`.
fn wait_for_code(server: &tiny_http::Server, expected_state: &str) -> Result<String, String> {
    let deadline = std::time::Instant::now() + LOGIN_TIMEOUT;
    while std::time::Instant::now() < deadline {
        let request = match server.recv_timeout(Duration::from_secs(1)) {
            Ok(Some(req)) => req,
            Ok(None) => continue,
            Err(e) => return Err(format!("loopback: {e}")),
        };
        let url = request.url().to_owned();
        let (code, state) = parse_code_state(&url);
        let ok = code.is_some() && state.as_deref() == Some(expected_state);
        let body = if ok {
            "Sesión iniciada. Puedes cerrar esta pestaña y volver a Rutsubo."
        } else {
            "No se pudo completar el inicio de sesión."
        };
        let header = tiny_http::Header::from_bytes(
            &b"Content-Type"[..],
            &b"text/plain; charset=utf-8"[..],
        )
        .expect("cabecera válida");
        let response = tiny_http::Response::from_string(body).with_header(header);
        let _ = request.respond(response);
        if let Some(code) = code {
            if state.as_deref() == Some(expected_state) {
                return Ok(code);
            }
            return Err("state no coincide (posible CSRF)".into());
        }
    }
    Err("tiempo de espera agotado para el login".into())
}

/// Extrae `code` y `state` del query del redirect (`/?code=…&state=…`).
fn parse_code_state(url: &str) -> (Option<String>, Option<String>) {
    let query = url.split_once('?').map(|(_, q)| q).unwrap_or("");
    let mut code = None;
    let mut state = None;
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else { continue };
        let value = urldecode(v);
        match k {
            "code" => code = Some(value),
            "state" => state = Some(value),
            _ => {}
        }
    }
    (code, state)
}

/// Email del payload del JWT (solo para mostrar; el relay verifica de verdad).
fn email_from_jwt(jwt: &str) -> String {
    let Some(payload) = jwt.split('.').nth(1) else {
        return String::new();
    };
    let Ok(bytes) = B64URL.decode(payload) else {
        return String::new();
    };
    serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|v| v["email"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// url-encode mínimo (los valores que metemos son alfanuméricos + `-_.~` salvo
/// el scope con espacio y el redirect con `:/`).
fn urlencoding(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn urldecode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                if let Ok(byte) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(byte);
                    i += 3;
                    continue;
                }
                out.push(b'%');
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
