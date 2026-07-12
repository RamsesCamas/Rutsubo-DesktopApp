#!/usr/bin/env bash
# Construye la SPA del repo hermano (../Rutsubo-Webapp, workspace `app`) y la
# copia a dist/. La SPA no se bifurca (ADR-002): este shell empaqueta el mismo
# build que sirve el navegador.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
webapp="$here/../Rutsubo-Webapp"
if [ ! -d "$webapp" ]; then
  echo "build-frontend: no existe $webapp (clona la webapp como repo hermano)" >&2
  exit 1
fi

echo "build-frontend: instalando dependencias de la webapp…"
(cd "$webapp" && npm ci)
echo "build-frontend: construyendo la SPA…"
(cd "$webapp" && npm run build -w app)

rm -rf "$here/dist"
mkdir -p "$here/dist"
cp -R "$webapp/app/dist/." "$here/dist/"
echo "build-frontend: SPA copiada a dist/"
