// Vendoriza el contrato del backend (../Rutsubo/contract-export) hacia
// contract/ y alinea el pin `contractVersion` del package.json. Territorio
// generado: prohibido editar contract/ a mano.

import { cpSync, existsSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const source = join(root, "..", "Rutsubo", "contract-export");
const target = join(root, "contract");

if (!existsSync(source)) {
  console.error(`sync-contract: no existe ${source} (corre 'just contract-export' en el core)`);
  process.exit(1);
}

function listFiles(dir, prefix = "") {
  const out = [];
  for (const name of readdirSync(dir)) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) out.push(...listFiles(path, `${prefix}${name}/`));
    else out.push(`${prefix}${name}`);
  }
  return out.sort();
}

rmSync(target, { recursive: true, force: true });
cpSync(source, target, { recursive: true });
const version = Number(readFileSync(join(target, "VERSION"), "utf8").trim());
const pkgPath = join(root, "package.json");
const pkg = JSON.parse(readFileSync(pkgPath, "utf8"));
pkg.contractVersion = version;
writeFileSync(pkgPath, `${JSON.stringify(pkg, null, 2)}\n`);
console.log(`sync-contract: ${listFiles(target).length} archivos a contract/ (VERSION ${version})`);
