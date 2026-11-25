import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";

const root = new URL("../src", import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, "$1");
const failures = [];

function walk(dir) {
  for (const entry of readdirSync(dir)) {
    const path = join(dir, entry);
    const stat = statSync(path);
    if (stat.isDirectory()) {
      walk(path);
    } else if (/\.(ts|tsx|css)$/.test(entry)) {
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
