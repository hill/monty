# Total up a folder of receipt photos.
# Wants: uv sync --extra media, ollama serve, ollama pull qwen3-vl:4b
# Run: just run examples/receipts.monty  (drop some photos in examples/receipts/ first)

let total = 0
for path in files("examples/receipts/*.jpg") {
  let photo = image(path)
  let r = photo.ask({total: "num", vendor: "str"})
  let amount = r.total
  if amount == missing {
    print(path, "had no readable total")
  } else {
    # amount narrows from num? to num in this branch.
    print(r.vendor, amount)
    total = total + amount
  }
}
print("spent:", total)
