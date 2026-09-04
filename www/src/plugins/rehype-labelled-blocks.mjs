/**
 * A `text` block under a program is its output, and a `monty-error` block is
 * a program shown to be rejected. Each is wrapped so a label can sit in the
 * margin beside it. The block itself scrolls, so a label cannot hang off it
 * directly, and the wrapper is what carries it.
 */
import { visit } from "unist-util-visit";

const LABELS = { text: "output", "monty-error": "rejected by the checker" };

export default function rehypeLabelledBlocks() {
  return (tree) => {
    visit(tree, "element", (node, index, parent) => {
      if (node.tagName !== "pre" || !parent) return;
      const label = LABELS[node.properties?.dataLanguage];
      if (!label) return;
      parent.children[index] = {
        type: "element",
        tagName: "div",
        properties: { class: `labelled ${node.properties.dataLanguage}`, "data-label": label },
        children: [node],
      };
    });
  };
}
