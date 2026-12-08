import ReactMarkdown from "react-markdown";

/** Assistant replies are model-authored markdown (LLMs emit `**bold**`,
 *  lists, headings). Render them as rich text instead of literal markers.
 *  `react-markdown` drops raw HTML and sanitises URLs by default, so model
 *  output can never inject markup or script into the shell. Links keep
 *  their href for copy/title but clicks are prevented: in a frameless
 *  desktop webview, following one would navigate the whole app away. */
export function MarkdownText({ text }: { text: string }) {
  return (
    <div className="markdown">
      <ReactMarkdown
        components={{
          a: ({ href, children }) => (
            <a href={href} title={href} onClick={(event) => event.preventDefault()}>
              {children}
            </a>
          ),
        }}
      >
        {text}
      </ReactMarkdown>
    </div>
  );
}
