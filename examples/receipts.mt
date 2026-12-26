# Total up a folder of receipt photos.
# Wants: ollama serve, ollama pull qwen3-vl:4b. MONTY_FAKE=1 runs it with
# no model at all.
# Run: just run examples/receipts.mt  (drop some photos in examples/receipts/ first)

# The type is the schema. It drives the model, validates the reply, and is
# the parameter type downstream: one description, not three.
type Receipt = {
  currency: str in ["USD", "AUD", "EUR", "GBP"] = "AUD",
  tax: num?,
  total: num where it >= 0,
  vendor: str where len(it) >= 1,
}

## What a receipt actually cost, tax included when there is a tax line.
fn charged(r: Receipt) -> num {
  return r.total + (r.tax ?? 0)
}

let spent = 0
let rejected = 0

for path in files("examples/receipts/*.jpg") {
  # Binding the issues is what stops an unreadable photo from ending the
  # run. Drop the second name and a bad extraction raises instead.
  let receipt, issues = image(path).ask(Receipt) as Receipt

  match receipt {
    missing => {
      rejected = rejected + 1
      print("${path} did not read:")
      for issue in issues {
        print("  ${issue.path}: ${issue.message}")
      }
    }
    r       => {
      print("${r.vendor}: ${charged(r)} ${r.currency}")
      spent = spent + charged(r)
    }
  }
}

print("spent ${spent} across ${len(files("examples/receipts/*.jpg")) - rejected} receipts")
