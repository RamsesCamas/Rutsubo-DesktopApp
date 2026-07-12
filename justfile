# Tareas del shell de escritorio de Rutsubo (Tauri 2)

# Sincroniza el contrato vendorizado desde el core hermano
sync-contract:
    node scripts/sync-contract.mjs

# Pull + push de este repo (hábito de apertura/cierre multi-máquina)
sync:
    git pull --rebase && git push

# Prepara sidecar + frontend y arranca el shell en modo desarrollo
dev:
    node scripts/sync-contract.mjs
    bash scripts/build-sidecar.sh
    bash scripts/build-frontend.sh
    npx tauri dev

# Instalador de la plataforma actual (.msi en Windows, .app/.dmg en macOS)
build:
    node scripts/sync-contract.mjs
    bash scripts/build-sidecar.sh
    bash scripts/build-frontend.sh
    npx tauri build
