import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../src", import.meta.url));
const failures = [];

function walk(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) {
      walk(path);
    } else if (/\.(ts|tsx|css)$/.test(entry.name)) {
      const rel = relative(root, path).replaceAll("\\", "/");
      if (rel === "theme.css") continue;
      const text = readFileSync(path, "utf8");
      const match = text.match(/#[0-9a-fA-F]{3,8}\b/);
      if (match) failures.push(`${rel}: ${match[0]}`);
    }
  }
}

walk(root);
if (failures.length > 0) {
  console.error("Hex colours outside theme.css:");
  for (const failure of failures) console.error(`  ${failure}`);
  process.exit(1);
}
console.log("design tokens: no hex colours outside theme.css");
