// The notebook file format is plain Monty source split by `# %%` markers.
// The kernel splits the text the same way, in crates/monty-syntax/src/cells.rs,
// and the two have to agree on where a cell ends.

const CELL_MARKER = /^#\s*%%(?:\s+\[(markdown)\])?(?:\s+([A-Za-z0-9][A-Za-z0-9_.-]*))?\s*$/;

function splitLines(text) {
  return text.match(/[^\r\n]*(?:\r\n|\n|\r)|[^\r\n]+$/g) || [];
}

function stripLineBreak(line) {
  return line.replace(/\r?\n$|\r$/, "");
}

function findMarkers(lines) {
  const markers = [];
  let inString = false;
  let escaped = false;
  lines.forEach((line, index) => {
    if (!inString) {
      const match = CELL_MARKER.exec(stripLineBreak(line));
      if (match) markers.push({ index, kind: match[1] ? "markdown" : "code", name: match[2] || null });
    }
    for (const char of line) {
      if (inString) {
        if (escaped) escaped = false;
        else if (char === "\\") escaped = true;
        else if (char === '"') inString = false;
      } else if (char === "#") {
        break;
      } else if (char === '"') {
        inString = true;
      }
    }
  });
  return markers;
}

function hasCellMarkers(text) {
  return findMarkers(splitLines(text)).length > 0;
}

function markdownValue(source) {
  return source
    .split("\n")
    .map((line) => {
      if (line.startsWith("# ")) return line.slice(2);
      if (line === "#") return "";
      if (line.startsWith("#")) return line.slice(1);
      return line;
    })
    .join("\n");
}

function cellValue(kind, source) {
  const text = source.replace(/\r\n/g, "\n").replace(/\r/g, "\n").replace(/\n+$/, "");
  return kind === "markdown" ? markdownValue(text) : text;
}

// Blank lines a new cell leaves before the next marker.
const standardGap = (kind) => (kind === "markdown" ? 1 : 0);

// The blank lines the author left there, when not the usual number, so that
// saving a file does not move its cells.
function gapOf(kind, source) {
  const value = source.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  if (!value.trim()) return {};
  const gap = Math.max(0, value.length - value.replace(/\n+$/, "").length - 1);
  return gap === standardGap(kind) ? {} : { gap };
}

function parseCells(text) {
  const newline = text.includes("\r\n") ? "\r\n" : "\n";
  const lines = splitLines(text);
  const markers = findMarkers(lines);
  if (!markers.length) {
    return { newline, cells: [{ kind: "code", name: null, preamble: true, value: cellValue("code", text) }] };
  }
  const cells = [];
  const preamble = lines.slice(0, markers[0].index).join("");
  if (preamble.trim()) {
    cells.push({ kind: "code", name: null, preamble: true, value: cellValue("code", preamble), ...gapOf("code", preamble) });
  }
  markers.forEach((marker, position) => {
    const next = position + 1 < markers.length ? markers[position + 1].index : lines.length;
    const source = lines.slice(marker.index + 1, next).join("");
    cells.push({ kind: marker.kind, name: marker.name, preamble: false, value: cellValue(marker.kind, source), ...(position + 1 < markers.length ? gapOf(marker.kind, source) : {}) });
  });
  return { newline, cells };
}

function markerLine(cell, name) {
  let marker = "# %%";
  if (cell.kind === "markdown") marker += " [markdown]";
  if (name) marker += ` ${name}`;
  return marker;
}

function storedSource(cell, newline) {
  const lines = cell.value.replace(/\r\n/g, "\n").replace(/\r/g, "\n").replace(/\n+$/, "").split("\n");
  if (lines.length === 1 && lines[0] === "") return "";
  const text = cell.kind === "markdown" ? lines.map((line) => (line ? `# ${line}` : "#")) : lines;
  return text.join(newline) + newline.repeat(1 + (cell.gap ?? standardGap(cell.kind)));
}

// Cells come back in editor order. Every cell gets a marker except a leading
// code cell that never had one, so a plain script opened as a notebook stays
// a plain script. Names repeated by copy and paste are dropped rather than
// written out as a lint error.
function serializeCells(cells, newline = "\n") {
  const seen = new Set();
  let out = "";
  cells.forEach((cell, index) => {
    let name = cell.name && !seen.has(cell.name) ? cell.name : null;
    if (name) seen.add(name);
    const preamble = index === 0 && cell.kind === "code" && cell.preamble;
    if (!preamble) out += markerLine(cell, name) + newline;
    out += storedSource(cell, newline);
  });
  return out;
}

module.exports = { parseCells, serializeCells, hasCellMarkers };
