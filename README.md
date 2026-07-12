# Rutsubo-DesktopApp

Shell de escritorio de Rutsubo (Tauri 2): empaqueta el daemon como **sidecar**
y sirve la SPA del repo hermano `Rutsubo-Webapp` (ADR-002, sin bifurcar la UI).

## Convención de directorios

Se asume que los tres repos son hermanos (los scripts usan rutas `../`):

```
dev/
├── Rutsubo/               # core (daemon + relay + contract-export)
├── Rutsubo-Webapp/        # SPA (app/) que se empaqueta en dist/
└── Rutsubo-DesktopApp/    # este repo
```

## Desarrollo

```bash
just dev      # sync-contract + build-sidecar + build-frontend + tauri dev
just build    # + tauri build → instalador (.msi en Windows, .app/.dmg en macOS)
```

`build-sidecar.sh` compila `rutsubo-daemon` en release y lo copia a
`src-tauri/binaries/daemon-<target-triple>`, registrando el commit del core en
`src-tauri/binaries/CORE_REV`. El binario y `dist/` son artefactos generados
(no commiteados); `CORE_REV` sí se commitea para reproducibilidad.

## Ciclo de vida del daemon

Al arrancar se sondea `GET /v1/health`. Si un daemon ya corre (una sesión
`just dev` del core), se **adopta** y no se toca al salir. Si no, se lanza el
sidecar y la ventana aparece recién cuando responde health (splash implícito).
Al salir: SIGTERM → 5 s de gracia (flush de SQLite) → kill. Cerrar la ventana
la oculta al tray; **Salir** termina el sidecar. Cero procesos huérfanos.

## Token

La SPA detecta el shell (`window.__TAURI__`), omite el login y pide el token
local con el comando `get_local_token` (lo lee de `<data_dir>/token`, entrega
en memoria por IPC). `GROQ_API_KEY` la coloca el autor en el `.env` junto al
daemon o en el entorno del usuario.

## Dependencias de compilación (Linux/WSL)

```bash
sudo apt install -y libwebkit2gtk-4.1-dev libgtk-3-dev \
  libayatana-appindicator3-dev librsvg2-dev
```

En Windows: Rust MSVC + VS Build Tools (workload C++) + WebView2. En macOS:
Command Line Tools.
