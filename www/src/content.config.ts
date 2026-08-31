import { defineCollection, z } from "astro:content";
import { glob } from "astro/loaders";

/** The website documents the language as you use it, and those pages live in
 *  docs/guide/. The design notes in docs/ argue for decisions, and the notes
 *  in docs/proposals/ describe unbuilt features. Neither is documentation, so
 *  neither is published. */
const guide = defineCollection({
  loader: glob({ base: "../docs/guide", pattern: ["*.md", "!README.md"] }),
  schema: z.object({
    title: z.string(),
    summary: z.string(),
    order: z.number(),
  }),
});

export const collections = { guide };
