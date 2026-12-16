import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";

const COMPACT_TABLE_BOUNDARY = /\|\s*\|/;
const SEPARATOR_CELL = /^:?-+:?$/;

/** Split one glued row segment into trimmed cells, dropping the empty
 *  artefacts of a leading/trailing pipe. */
function compactTableCells(segment: string): string[] {
  const trimmed = segment.trim();
  const cells = segment.split("|").map((cell) => cell.trim());
  if (trimmed.startsWith("|")) cells.shift();
  if (trimmed.endsWith("|")) cells.pop();
  return cells;
}

/** Models sometimes emit a whole table glued onto one logical line, e.g.
 *  `| Employee | Dec status | Issue | |---|---|---| | Andi | Unpaid | … |`
 *  where `| |` joins what should be separate lines; `remark-gfm` alone
 *  leaves that as pipe text. Rewrite ONLY a line that starts a table
 *  (nothing but indentation before the first pipe) whose first glued
 *  segment is a non-empty header and whose second is a separator row
 *  with the same column count, and whose every following segment has
 *  exactly that many cells — into newline-separated GFM rows. Anything
 *  else (prose before the pipes, escaped pipes, mismatched columns,
 *  empty header cells) is left untouched. */
function normalizeCompactTableLine(line: string): string {
  if (line.includes("\\|") || !COMPACT_TABLE_BOUNDARY.test(line)) return line;
  const firstPipe = line.indexOf("|");
  const prefix = line.slice(0, firstPipe);
  if (prefix.trim() !== "") return line;
  const segments = line.slice(firstPipe).split(COMPACT_TABLE_BOUNDARY);
  if (segments.length < 2) return line;
  const header = compactTableCells(segments[0]);
  const separator = compactTableCells(segments[1]);
  if (
    header.length < 2 ||
    header.length !== separator.length ||
    header.some((cell) => cell === "") ||
    header.every((cell) => SEPARATOR_CELL.test(cell)) ||
    !separator.every((cell) => SEPARATOR_CELL.test(cell))
  ) {
    return line;
  }
  const rows = [header, separator];
  for (const segment of segments.slice(2)) {
    const cells = compactTableCells(segment);
    if (cells.length !== header.length) return line;
    rows.push(cells);
  }
  return prefix + rows.map((cells) => `| ${cells.join(" | ")} |`).join("\n");
}

function normalizeCompactTables(text: string): string {
  if (!text.includes("|")) return text;
  return text.split("\n").map(normalizeCompactTableLine).join("\n");
}

/** Assistant replies are model-authored markdown (LLMs emit `**bold**`,
 *  lists, headings). Render them as rich text instead of literal markers.
 *  `react-markdown` drops raw HTML and sanitises URLs by default, so model
 *  output can never inject markup or script into the shell. Links keep
 *  their href for copy/title but clicks are prevented: in a frameless
 *  desktop webview, following one would navigate the whole app away.
 *  `remark-gfm` adds tables (and strikethrough/task lists): without it a
 *  GFM table renders as literal `| a | b |` pipe text. */
export function MarkdownText({ text }: { text: string }) {
  return (
    <div className="markdown">
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        components={{
          a: ({ href, children }) => (
            <a href={href} title={href} onClick={(event) => event.preventDefault()}>
              {children}
            </a>
          ),
          table: ({ children }) => (
            <div className="md-table-wrap">
              <table>{children}</table>
            </div>
          ),
        }}
      >
        {normalizeCompactTables(text)}
      </ReactMarkdown>
    </div>
  );
}
