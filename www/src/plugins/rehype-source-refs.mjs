/**
 * Prose refers to the source as `monty/check.py:836`, always inside a code
 * span. Those become links pinned to a commit, not to main — a line number
 * against a moving branch rots inside a week.
 *
 * Matching only inline <code> means fenced blocks are untouched by
 * construction, with no need to track fence state.
 */
import { visit } from "unist-util-visit";

const REF = /^([\w./-]+\.(?:py|mt|js|json|toml))(?::(\d+)(?:-(\d+))?)?$/;

export default function rehypeSourceRefs({ repo, commit, noteSlugs = [] }) {
  const notes = new Set(noteSlugs);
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
      }
    });
  };
}
