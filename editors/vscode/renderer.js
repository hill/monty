// Output renderer for Monty's semantic MIME bundles. Runs inside the
// notebook output webview, so it only builds DOM and talks to the extension
// through postMessage.

const ACCENT = "var(--vscode-charts-blue, #3794ff)";

const STYLE = `
.monty { font-family: var(--vscode-font-family); font-size: var(--vscode-font-size, 13px); color: var(--vscode-foreground); line-height: 1.45; }
.monty .mono { font-family: var(--vscode-editor-font-family); font-size: var(--vscode-editor-font-size); }
.monty .muted { color: var(--vscode-descriptionForeground); }
.monty button { font: inherit; color: var(--vscode-button-secondaryForeground); background: var(--vscode-button-secondaryBackground); border: 0; border-radius: 2px; padding: 2px 8px; cursor: pointer; }
.monty button:hover { background: var(--vscode-button-secondaryHoverBackground); }
.monty button.selected { color: var(--vscode-button-foreground); background: var(--vscode-button-background); }
.monty-distribution { max-width: 640px; }
.monty-distribution header { display: flex; align-items: baseline; gap: 8px; font-weight: 600; margin-bottom: 4px; }
.monty-distribution .summary { display: flex; flex-wrap: wrap; gap: 4px 18px; margin: 2px 0 8px; }
.monty-distribution .tabs { display: flex; gap: 4px; margin-bottom: 8px; }
.monty-distribution .panel { display: none; } .monty-distribution .panel.selected { display: block; }
.monty-distribution footer { margin-top: 6px; font-size: 11px; }
.monty .bar-row { display: grid; grid-template-columns: 150px 1fr 52px; align-items: center; gap: 8px; margin: 2px 0; }
.monty .bar-row span { text-align: right; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.monty .bar-row i { display: block; height: 14px; min-width: 1px; background: ${ACCENT}; border-radius: 2px; }
.monty .bar-row b { font-weight: 500; font-size: 11px; }
.monty .boxplot { position: relative; height: 56px; margin: 12px 12px 0; }
.monty .boxplot i { position: absolute; display: block; }
.monty .boxplot .whisker { top: 27px; height: 2px; background: var(--vscode-foreground); }
.monty .boxplot .whisker::before, .monty .boxplot .whisker::after { content: ""; position: absolute; top: -8px; width: 2px; height: 18px; background: var(--vscode-foreground); }
.monty .boxplot .whisker::before { left: 0; } .monty .boxplot .whisker::after { right: 0; }
.monty .boxplot .box { top: 12px; height: 32px; border: 2px solid ${ACCENT}; background: color-mix(in srgb, ${ACCENT} 20%, transparent); }
.monty .boxplot .median { top: 10px; width: 3px; height: 36px; background: ${ACCENT}; }
.monty .box-labels { display: flex; justify-content: space-between; font-size: 11px; }
.monty .density { width: 100%; height: 160px; overflow: visible; }
.monty .density polygon { fill: color-mix(in srgb, ${ACCENT} 22%, transparent); }
.monty .density polyline { fill: none; stroke: ${ACCENT}; stroke-width: 2; vector-effect: non-scaling-stroke; }
.monty-image { display: flex; gap: 12px; align-items: flex-start; }
.monty-image .frame { position: relative; max-width: 75%; }
.monty-image img { max-width: 100%; max-height: 520px; display: block; }
.monty-image canvas { position: absolute; inset: 0; width: 100%; height: 100%; pointer-events: none; }
.monty-image ul { list-style: none; padding: 0; margin: 0; }
.monty-image li { margin: 2px 0; }
.monty-media video { width: 100%; max-width: 720px; max-height: 480px; background: #000; display: block; }
.monty-media audio { width: 100%; max-width: 720px; display: block; }
.monty-media .clips { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 8px; }
.monty-transcript { max-width: 70ch; }
.monty-transcript article { margin-top: 8px; }
.monty-transcript .word { border: 0; padding: 0 1px; background: transparent; color: inherit; font: inherit; cursor: pointer; border-radius: 2px; }
.monty-transcript .word:hover, .monty-transcript .word.active { color: ${ACCENT}; }
.monty-gallery { display: grid; grid-template-columns: repeat(auto-fill, minmax(160px, 1fr)); gap: 8px; }
.monty-gallery .monty-image .frame { max-width: 100%; }
.monty-input { display: grid; grid-template-columns: auto minmax(160px, 320px) auto; align-items: center; gap: 10px; }
.monty-input input[type=range] { width: 100%; accent-color: ${ACCENT}; margin: 0; }
.monty-input small { grid-column: 2; }
.monty-colour { display: flex; align-items: center; gap: 10px; }
.monty-colour .swatch { width: 22px; height: 22px; border-radius: 4px; border: 1px solid var(--vscode-notebook-cellBorderColor, var(--vscode-editorWidget-border)); }
.monty-colours { display: flex; height: 32px; border-radius: 4px; overflow: hidden; border: 1px solid var(--vscode-notebook-cellBorderColor, var(--vscode-editorWidget-border)); }
.monty-colours .swatch { flex: 1; min-width: 2px; }
.monty-table { max-height: 420px; overflow: auto; }
.monty-table table { border-collapse: collapse; font-variant-numeric: tabular-nums; }
.monty-table th, .monty-table td { padding: 3px 18px 3px 0; text-align: left; vertical-align: top; }
.monty-table th { position: sticky; top: 0; font-weight: 600; white-space: nowrap; background: var(--vscode-notebook-outputContainerBackgroundColor, var(--vscode-editor-background)); }
.monty-table tr + tr td { border-top: 1px solid var(--vscode-notebook-cellBorderColor, var(--vscode-editorWidget-border)); }
.monty-table .n { text-align: right; white-space: nowrap; }
.monty-table .gone { font-style: italic; color: var(--vscode-descriptionForeground); }
.monty-chart svg { display: block; width: 100%; max-width: 720px; height: auto; }
.monty-fields { display: grid; grid-template-columns: max-content minmax(0, 1fr); gap: 3px 18px; margin: 0; }
.monty-fields dt { color: var(--vscode-descriptionForeground); }
.monty-fields dd { margin: 0; min-width: 0; }
.monty-fields .wide { grid-column: 1 / 3; } .monty-fields dt.wide { margin-top: 6px; }
.monty-fields pre { margin: 0; white-space: pre-wrap; max-height: 160px; overflow: auto; }
.monty-items { display: grid; gap: 12px; }
.monty-provenance { display: flex; flex-wrap: wrap; gap: 4px; }
.monty-provenance span { padding: 1px 7px; border: 1px solid var(--vscode-notebook-cellBorderColor, var(--vscode-editorWidget-border)); border-radius: 99px; font-size: 10px; color: var(--vscode-descriptionForeground); }
.monty-provenance span.computed { border-color: ${ACCENT}; }
`;

function el(tag, attrs = {}, children = []) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (key === "class") node.className = value;
    else if (key === "style") node.style.cssText = value;
    else if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
    else if (value != null) node.setAttribute(key, value);
  }
  for (const child of [].concat(children)) {
    if (child == null) continue;
    node.append(typeof child === "string" ? document.createTextNode(child) : child);
  }
  return node;
}

const precision = (value) => Number(value).toPrecision(4);
const short = (value) => Number(Number(value).toPrecision(3)).toString();
const percent = (value, digits = 1) => `${(value * 100).toFixed(digits)}%`;

function histogram(rows) {
  const max = Math.max(...rows.map((row) => row.probability), 0.00001);
  return el("div", { class: "bars" }, rows.map((row) => {
    const label = "value" in row ? String(row.value) : `${short(row.start)} to ${short(row.end)}`;
    return el("div", { class: "bar-row" }, [
      el("span", { class: "mono", title: label }, label),
      el("i", { style: `width:${(row.probability / max) * 100}%` }),
      el("b", {}, percent(row.probability)),
    ]);
  }));
}

function boxPlot(summary) {
  const low = summary.min;
  const span = summary.max - low || 1;
  const position = (value) => ((value - low) / span) * 100;
  const q = summary.quantiles;
  return el("div", {}, [
    el("div", { class: "boxplot" }, [
      el("i", { class: "whisker", style: `left:${position(low)}%;width:${position(summary.max) - position(low)}%` }),
      el("i", { class: "box", style: `left:${position(q["0.25"])}%;width:${position(q["0.75"]) - position(q["0.25"])}%` }),
      el("i", { class: "median", style: `left:${position(q["0.5"])}%` }),
    ]),
    el("div", { class: "box-labels mono" }, [el("span", {}, precision(low)), el("span", {}, precision(summary.max))]),
  ]);
}

function densityPlot(bins) {
  const maximum = Math.max(...bins.map((bin) => bin.probability), 0.00001);
  const points = bins.map((bin, index) => {
    const x = bins.length === 1 ? 50 : (index / (bins.length - 1)) * 100;
    return `${x},${100 - (bin.probability / maximum) * 90}`;
  }).join(" ");
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("class", "density");
  svg.setAttribute("viewBox", "0 0 100 100");
  svg.setAttribute("preserveAspectRatio", "none");
  const polygon = document.createElementNS("http://www.w3.org/2000/svg", "polygon");
  polygon.setAttribute("points", `0,100 ${points} 100,100`);
  const line = document.createElementNS("http://www.w3.org/2000/svg", "polyline");
  line.setAttribute("points", points);
  svg.append(polygon, line);
  return svg;
}

function distribution(view) {
  const rows = view.values || view.bins || [];
  const panels = { histogram: histogram(rows) };
  if (view.summary) panels.boxplot = boxPlot(view.summary);
  if (view.bins) panels.density = densityPlot(view.bins);
  const modes = Object.keys(panels);
  const preferred = modes.includes(view.preferred) ? view.preferred : "histogram";
  const titles = { histogram: "Histogram", boxplot: "Box plot", density: "Density" };
  const section = el("section", { class: "monty monty-distribution" });
  if (view.label || view.via) {
    section.append(el("header", {}, [view.label, view.via ? el("small", { class: "muted" }, `via ${view.via}`) : null]));
  }
  if (view.summary) {
    const s = view.summary;
    const stat = (name, value) => el("span", {}, [el("span", { class: "muted" }, `${name} `), el("b", { class: "mono" }, value)]);
    section.append(el("div", { class: "summary" }, [
      stat("mean", precision(s.mean)),
      stat("sd", precision(s.sd)),
      stat("median", precision(s.quantiles["0.5"])),
      stat("90%", `${precision(s.quantiles["0.05"])} to ${precision(s.quantiles["0.95"])}`),
    ]));
  }
  const buttons = {};
  const select = (mode) => {
    for (const name of modes) {
      panels[name].classList.toggle("selected", name === mode);
      buttons[name].classList.toggle("selected", name === mode);
    }
  };
  if (modes.length > 1) {
    section.append(el("div", { class: "tabs" }, modes.map((mode) => {
      buttons[mode] = el("button", { onclick: () => select(mode) }, titles[mode]);
      return buttons[mode];
    })));
  }
  for (const mode of modes) {
    panels[mode].classList.add("panel");
    section.append(panels[mode]);
  }
  if (modes.length > 1) select(preferred);
  else panels[modes[0]].classList.add("selected");
  const effective = view.effective_samples != null && view.effective_samples < view.sample_count
    ? ` (effective ${view.effective_samples})`
    : "";
  section.append(el("footer", { class: "muted" }, `${view.sample_count} samples${effective}`));
  return section;
}

function imageView(view) {
  const regions = view.regions || (view.box ? [{ box: view.box, label: "crop" }] : []);
  const image = el("img", { src: view.artifact.url, alt: "" });
  const canvas = el("canvas");
  const draw = () => {
    canvas.width = image.clientWidth;
    canvas.height = image.clientHeight;
    const sx = image.clientWidth / image.naturalWidth;
    const sy = image.clientHeight / image.naturalHeight;
    const context = canvas.getContext("2d");
    context.lineWidth = 2;
    context.font = "12px var(--vscode-font-family, system-ui)";
    const colour = getComputedStyle(canvas).getPropertyValue("--vscode-charts-red").trim() || "#ff4d6d";
    for (const region of regions) {
      const [x1, y1, x2, y2] = region.box;
      context.strokeStyle = colour;
      context.fillStyle = colour;
      context.strokeRect(x1 * sx, y1 * sy, (x2 - x1) * sx, (y2 - y1) * sy);
      const label = `${region.label || "region"}${region.confidence == null ? "" : ` ${percent(region.confidence, 0)}`}`;
      context.fillText(label, x1 * sx + 3, Math.max(12, y1 * sy - 4));
    }
  };
  image.addEventListener("load", draw);
  if (image.complete && image.naturalWidth) draw();
  new ResizeObserver(draw).observe(image);
  const list = regions.length
    ? el("ul", {}, regions.map((region) => el("li", {}, [el("b", {}, region.label || "region"), region.confidence == null ? "" : ` ${percent(region.confidence)}`])))
    : null;
  return el("section", { class: "monty monty-image" }, [el("div", { class: "frame" }, [image, canvas]), list]);
}

function boundPlayback(media, view) {
  if (view.start) media.addEventListener("loadedmetadata", () => { media.currentTime = view.start; }, { once: true });
  if (view.end != null) media.addEventListener("timeupdate", () => { if (media.currentTime >= view.end) media.pause(); });
}

function videoView(view) {
  const video = el("video", { controls: "", src: view.artifact.url, preload: "metadata" });
  boundPlayback(video, view);
  const clips = (view.clips || []).map((clip) => el("button", {
    onclick: () => { video.currentTime = clip.start; video.play(); },
  }, [`${clip.label} ${clip.start.toFixed(1)}s to ${clip.end.toFixed(1)}s `, clip.confidence == null ? null : el("b", {}, percent(clip.confidence, 0))]));
  return el("section", { class: "monty monty-media" }, [video, clips.length ? el("div", { class: "clips" }, clips) : null]);
}

function audioView(view) {
  const audio = el("audio", { controls: "", src: view.artifact.url, preload: "metadata" });
  boundPlayback(audio, view);
  return el("section", { class: "monty monty-media" }, [audio]);
}

function transcriptView(view) {
  const artifact = view.artifact;
  const media = artifact
    ? el(artifact.mime.startsWith("video/") ? "video" : "audio", { controls: "", src: artifact.url, preload: "metadata" })
    : null;
  const words = (view.words || []).map((word) => el("button", {
    class: "word",
    "data-start": word.start,
    "data-end": word.end,
    onclick: () => { if (media) { media.currentTime = word.start; media.play(); } },
  }, word.word));
  const article = el("article", {}, words.length ? words.flatMap((word) => [word, " "]) : view.text);
  if (media) {
    boundPlayback(media, view);
    media.addEventListener("timeupdate", () => {
      for (const word of words) {
        word.classList.toggle("active", Number(word.dataset.start) <= media.currentTime && Number(word.dataset.end) >= media.currentTime);
      }
    });
  }
  const section = el("section", { class: "monty monty-transcript monty-media" }, [media, article]);
  if (view.via) section.append(el("footer", { class: "muted" }, `via ${view.via}`));
  return section;
}

function inputView(view, context) {
  if (view.kind !== "slider") return el("pre", { class: "monty mono" }, JSON.stringify(view));
  const output = el("output", { class: "mono" }, String(view.value));
  const range = el("input", {
    type: "range",
    min: view.minimum,
    max: view.maximum,
    step: view.step || "any",
    value: view.value,
    oninput: (event) => { output.textContent = event.target.value; },
    onchange: (event) => {
      if (context.postMessage) context.postMessage({ type: "input", binding: view.binding, value: Number(event.target.value) });
    },
  });
  return el("label", { class: "monty monty-input" }, [
    el("span", {}, view.label || view.binding || "Value"),
    range,
    output,
    el("small", { class: "muted" }, `default ${view.default}`),
  ]);
}

function colourView(view) {
  return el("div", { class: "monty monty-colour" }, [
    el("span", { class: "swatch", style: `background:${view.hex}` }),
    el("code", { class: "mono" }, view.hex),
    el("small", { class: "muted" }, `luma ${view.luma}`),
  ]);
}

function coloursView(view) {
  return el("div", { class: "monty monty-colours" }, view.colours.map((hex) => el("span", {
    class: "swatch",
    style: `background:${hex}`,
    title: hex,
  })));
}

function tableView(view) {
  const numeric = view.columns.map((column) => (column.numeric ? "n" : null));
  const cell = (value, i) => value == null
    ? el("td", { class: `gone ${numeric[i] || ""}` }, "missing")
    : el("td", { class: numeric[i] || "" }, value);
  const table = el("table", {}, [
    el("thead", {}, el("tr", {}, view.columns.map((column, i) => el("th", { class: numeric[i] || "" }, column.name)))),
    el("tbody", {}, view.rows.map((row) => el("tr", {}, row.map(cell)))),
  ]);
  const count = view.total > view.rows.length ? `${view.rows.length} of ${view.total} rows` : view.total > 10 ? `${view.total} rows` : null;
  return el("section", { class: "monty" }, [el("div", { class: "monty-table" }, table), count && el("small", { class: "muted" }, count)]);
}

// A chart carries both palettes and picks by the system's theme. The editor
// has a theme of its own. Each chart also needs class names of its own, since
// a heatmap's colours mean something else in the next.
let charts = 0;
export function themed(svg, dark) {
  const [, head, style, body] = svg.match(/^([^]*?)<style>([^]*?)<\/style>([^]*)$/) || [null, svg, "", ""];
  const [light, night = ""] = style.split("@media (prefers-color-scheme: dark){");
  const own = `mp${++charts}-`;
  const rules = `${light}${dark ? night.replace(/\}$/, "") : ""}.mp-bg{fill:none}`;
  return `${head}<style>${rules.replaceAll(".mp-", `.${own}`)}</style>${body.replaceAll('class="mp-', `class="${own}`)}`;
}

const isDark = () => /vscode-dark|vscode-high-contrast(?!-light)/.test(document.body.className);

function chartView(view) {
  const box = el("div", { class: "monty monty-chart" });
  const draw = () => {
    const parsed = new DOMParser().parseFromString(themed(view.svg, isDark()), "image/svg+xml");
    box.replaceChildren(document.importNode(parsed.documentElement, true));
  };
  draw();
  const watcher = new MutationObserver(() => (box.isConnected ? draw() : watcher.disconnect()));
  watcher.observe(document.body, { attributes: true, attributeFilter: ["class"] });
  return box;
}

// One value inside a record or a list.
function part(data, context) {
  const rich = Object.keys(data).find((mime) => mime !== "text/plain");
  return rich ? render(rich, data[rich], context) : el("pre", { class: "mono" }, data["text/plain"]);
}

function fieldsView(view, context) {
  return el("dl", { class: "monty monty-fields" }, view.fields.flatMap(({ name, data }) => {
    const wide = Object.keys(data).length > 1 || data["text/plain"].includes("\n") ? "wide" : "";
    return [el("dt", { class: wide }, name), el("dd", { class: wide }, part(data, context))];
  }));
}

function itemsView(view, context) {
  const more = view.total - view.items.length;
  return el("div", { class: "monty monty-items" }, [
    ...view.items.map(({ data }) => part(data, context)),
    more > 0 ? el("small", { class: "muted" }, `${more} more`) : null,
  ]);
}

function provenanceView(view) {
  return el("div", { class: "monty monty-provenance" }, view.operations.map((operation) => el("span", {
    class: operation.status,
    title: `input ${operation.input}`,
  }, `${operation.operation}, ${operation.status}, ${operation.provider}`)));
}

function render(mime, view, context) {
  switch (mime) {
    case "application/vnd.monty.distribution+json": return distribution(view);
    case "application/vnd.monty.table+json": return tableView(view);
    case "application/vnd.monty.chart+json": return chartView(view);
    case "application/vnd.monty.fields+json": return fieldsView(view, context);
    case "application/vnd.monty.items+json": return itemsView(view, context);
    case "application/vnd.monty.image+json": return imageView(view);
    case "application/vnd.monty.video+json": return videoView(view);
    case "application/vnd.monty.audio+json": return audioView(view);
    case "application/vnd.monty.transcript+json": return transcriptView(view);
    case "application/vnd.monty.gallery+json": return el("div", { class: "monty monty-gallery" }, view.images.map(imageView));
    case "application/vnd.monty.colour+json": return colourView(view);
    case "application/vnd.monty.colours+json": return coloursView(view);
    case "application/vnd.monty.input+json": return inputView(view, context);
    case "application/vnd.monty.provenance+json": return provenanceView(view);
    default: return el("pre", { class: "monty mono" }, JSON.stringify(view, null, 2));
  }
}

export function activate(context) {
  if (!document.getElementById("monty-style")) {
    document.head.append(el("style", { id: "monty-style" }, STYLE));
  }
  return {
    renderOutputItem(item, element) {
      element.replaceChildren(render(item.mime, item.json(), context));
    },
    disposeOutputItem() {},
  };
}
