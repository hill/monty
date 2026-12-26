# Search a recording for where something was said.
# Wants: monty setup. MONTY_FAKE=1 runs it with no model at all.
# Run: just run examples/meeting.mt

let call = audio("examples/call.m4a")
let t = call.text()
print(t)

for when in call.find("budget") {
  print("budget at", when)
}

if "next steps" in call {
  print("the call had next steps")
}

print("how pricing-heavy:", t ~ "a discussion about pricing")
