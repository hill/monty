/**
 * Inline code in prose that names something the site knows becomes a link.
 *
 * `crates/monty-check/src/checker.rs:411` links to the source, pinned to a commit rather than
 * to main, because a line number against a moving branch rots inside a
 * week. `packages.md` links to the sibling page. A type such as `Dist[T]`
 * or a builtin such as `mean` links to the page that explains it, with its
 * hint on hover, the same as the names inside a program.
 *
 * Matching only inline <code> means fenced blocks are untouched by
 * construction, with no need to track fence state.
 */
import { visit } from "unist-util-visit";

const REF = /^([\w./-]+\.(?:rs|mt|js|json|toml))(?::(\d+)(?:-(\d+))?)?$/;

export default function rehypeSourceRefs({ repo, commit, noteSlugs = [], typeHint = () => null, builtins = { entries: [] } }) {
  const notes = new Set(noteSlugs);
  const builtin = new Map(builtins.entries.map((e) => [e.name, e]));
  const known = (text) => {
    const entry = builtin.get(text);
    if (entry) {
      const summary = (entry.doc ?? "").split("\n")[0];
      return { href: `/docs/builtins#${text}`, hint: summary ? `${entry.signature}\n${summary}` : entry.signature };
    }
    const bare = text.replace(/\[.*$/, "").replace(/\?$/, "").replace(/\[\]$/, "");
    const type = typeHint(bare);
    if (type && /^[A-Za-z]\w*(\[[\w, ]+\])?(\[\])?\??$/.test(text)) return type;
    return null;
  };
  return (tree) => {
    visit(tree, "element", (node, index, parent) => {
      if (node.tagName !== "code" || !parent || parent.tagName === "pre") return;
      if (node.children.length !== 1 || node.children[0].type !== "text") return;
      const value = node.children[0].value;

      const ref = REF.exec(value);
      if (ref) {
        const [, path, start, end] = ref;
        const hash = start ? `#L${start}${end ? `-L${end}` : ""}` : "";
        parent.children[index] = {
          type: "element",
          tagName: "a",
          properties: { href: `${repo}/blob/${commit}/${path}${hash}`, class: "srcref" },
          children: [node],
        };
        return;
      }

      // `packages.md` in prose is a sibling note; link it.
      const note = /^([a-z]+)\.md$/.exec(value);
      if (note && notes.has(note[1])) {
        parent.children[index] = {
          type: "element",
          tagName: "a",
          properties: { href: `/docs/${note[1]}` },
          children: [node],
        };
        return;
      }

      const target = known(value);
      if (target) {
        parent.children[index] = {
          type: "element",
          tagName: "a",
          properties: { href: target.href, class: "hov", "data-hint": target.hint },
          children: [node],
        };
      }
    });
  };
}
