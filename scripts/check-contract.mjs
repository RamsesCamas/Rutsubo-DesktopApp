// Guard de CI: el pin `contractVersion` del package.json debe coincidir con
// contract/VERSION, y cada fixture vendorizado debe ser JSON válido con la
// forma del sobre C-3 (claves v/type/ts). No compila la SPA ni el sidecar:
// verifica la integridad del contrato vendorizado, rápido y sin GUI.

import { readFileSync, readdirSync, existsSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const contract = join(root, "contract");

function fail(msg) {
  console.error(`check-contract: ${msg}`);
  process.exit(1);
}

if (!existsSync(contract)) fail("no existe contract/ (corre `just sync-contract`)");

const version = Number(readFileSync(join(contract, "VERSION"), "utf8").trim());
const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
if (pkg.contractVersion !== version) {
  fail(`el pin contractVersion=${pkg.contractVersion} no coincide con contract/VERSION=${version}`);
}

let count = 0;
for (const kind of ["event", "command"]) {
  const dir = join(contract, "fixtures", kind);
  for (const file of readdirSync(dir).filter((f) => f.endsWith(".json"))) {
    const data = JSON.parse(readFileSync(join(dir, file), "utf8"));
    for (const key of ["v", "type", "ts"]) {
      if (!(key in data)) fail(`el fixture ${kind}/${file} no tiene la clave '${key}'`);
    }
    count += 1;
  }
}
console.log(`check-contract: VERSION ${version}, ${count} fixtures válidos`);
