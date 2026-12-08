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
      // Hex colours and rgb()/hsl() literals are design tokens: they may
      // only live in theme.css. Report the first hit per file per kind.
      const hex = text.match(/#[0-9a-fA-F]{3,8}\b/);
      if (hex) failures.push(`${rel}: ${hex[0]}`);
      const fn = text.match(/\b(?:rgb|rgba|hsl|hsla)\([^)]*\)/);
      if (fn) failures.push(`${rel}: ${fn[0].slice(0, 60)}`);
    }
  }
}

walk(root);
if (failures.length > 0) {
  console.error("Raw colours outside theme.css (use design tokens):");
  for (const failure of failures) console.error(`  ${failure}`);
  process.exit(1);
}
console.log("design tokens: no raw colours outside theme.css");
