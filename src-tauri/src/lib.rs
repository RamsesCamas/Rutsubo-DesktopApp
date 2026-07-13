//! Shell de escritorio de Rutsubo (Tauri 2, ADR-002): empaqueta el daemon
//! como sidecar y sirve la SPA del repo hermano. La ventana no aparece hasta
//! que el daemon responde health (splash implícito), y al salir el sidecar se
//! termina sin dejar huérfanos.

mod daemon;
mod oauth;
mod tray;

use daemon::DaemonHandle;
use std::sync::Mutex;
use tauri::{Manager, RunEvent, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

/// El handle del daemon vive en el estado de la app para poder apagarlo en el
/// evento de salida.
struct DaemonState(Mutex<Option<DaemonHandle>>);

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        // Opener: abrir el navegador del SISTEMA para el OAuth de Google
        // (nunca un WebView embebido).
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            daemon::get_local_token,
            daemon::pick_folder,
            oauth::google_login,
            oauth::dev_login,
            oauth::get_relay_token
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            match DaemonHandle::ensure(&handle) {
                Ok(daemon) => {
                    app.manage(DaemonState(Mutex::new(Some(daemon))));
                    tray::build(&handle)?;
                    // Health OK: recién ahora se muestra la ventana.
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.show();
                        let _ = window.set_focus();
                    }
                    Ok(())
                }
                Err(err) => {
                    // Sin daemon no hay app: diálogo nativo y salida.
                    handle
                        .dialog()
                        .message(format!("No se pudo iniciar el daemon:\n{err}"))
                        .kind(MessageDialogKind::Error)
                        .title("Rutsubo")
                        .blocking_show();
                    std::process::exit(1);
                }
            }
        })
        .on_window_event(|window, event| {
            // Cerrar la ventana la oculta al tray; Salir (menú) sí termina.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("error al construir la app Tauri")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                // Última red: apagar el sidecar pase lo que pase (cero
                // huérfanos, criterio de aceptación).
                if let Some(state) = app.try_state::<DaemonState>() {
                    let taken = state.0.lock().unwrap().take();
                    if let Some(daemon) = taken {
                        daemon.shutdown();
                    }
                }
            }
        });
}
