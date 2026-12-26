/** The page that explains each kind of value, and one line on what it is. */
export const TYPES = {
  num: ["/docs/values#numbers", "The one numeric type. There is no separate integer."],
  str: ["/docs/values#text", "Text."],
  bool: ["/docs/control-flow", "true or false."],
  dur: ["/docs/values#durations", "A duration, written 10s or 90s."],
  nil: ["/docs/functions", "The value of a function that returns nothing."],
  missing: ["/docs/values#absence", "The absent value an optional can hold."],
  Json: ["/docs/types#reading-untyped-data", "Untyped data, read with `as T` into a type."],
  Image: ["/docs/media", "A picture, with spatial extent. Slicing gives a view."],
  Region: ["/docs/media", "A view of an image that knows where it came from."],
  Audio: ["/docs/media", "A recording, with temporal extent."],
  Video: ["/docs/media", "Frames on a timeline."],
  Clip: ["/docs/media", "A slice of audio or video that keeps its offset."],
  Transcript: ["/docs/media", "The words in a recording, with their times."],
  Colour: ["/docs/pixels#colour", "Four encoded sRGB channels."],
  Dist: ["/docs/distributions", "A distribution, carried as samples. Arithmetic lifts over it."],
  Stream: ["/docs/streams", "A lazy sequence, pulled one element at a time."],
  Map: ["/docs/builtins#Map", "Keys to values."],
  Set: ["/docs/builtins#Set", "Distinct values."],
  Table: ["/docs/tables", "Rows of one record type, stored a field at a time."],
  Column: ["/docs/tables#columns", "One field of every row. Its operators work a value at a time."],
};

/** The same, for a type that is written with punctuation. */
const SHAPES = [
  [/\?$/, "/docs/types#optionals"],
  [/\[\]$/, "/docs/values#lists"],
  [/^fn\b/, "/docs/functions"],
  [/^\{/, "/docs/values#records"],
];

const WORDS = {
  to: "/docs/distributions#writing-an-estimate",
  near: "/docs/testing#testing-something-uncertain",
  within: "/docs/testing#testing-something-uncertain",
  as: "/docs/types#reading-untyped-data",
  where: "/docs/types#constraints",
  match: "/docs/control-flow#matching",
  yield: "/docs/streams",
  service: "/docs/services",
  layer: "/docs/services",
  provide: "/docs/services",
  needs: "/docs/services#what-a-function-reaches",
  derive: "/docs/derives",
};

export const typeHint = (name) => {
  const [href, what] = TYPES[name] ?? [];
  return href && { href, hint: `${name}\n${what}` };
};

/** Where a value of a type, spelled as the checker spells it, is explained. */
export function typePage(type) {
  const shape = SHAPES.find(([pattern]) => pattern.test(type));
  return shape?.[1] ?? TYPES[type.replace(/\[.*$/s, "")]?.[0] ?? null;
}

export const wordPage = (word) => WORDS[word] ?? null;
