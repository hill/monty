# Watch a folder, ask each photo what it is, move it into a folder named
# for the answer.
# Wants: uv sync --extra media, ollama serve, ollama pull qwen3-vl:4b
#        or MONTY_FAKE=1 for a run with no model at all
# Run: just run examples/inbox/sort.mt
use "sys"
use "./triage"

let LABELS = ["receipt", "screenshot", "landscape", "portrait", "document"]

# A sandbox under /tmp, because the demo moves every file it is given and
# a demo that eats the repository's own fixtures only works once.
let BOX = "/tmp/monty-inbox"
let INBOX = "${BOX}/inbox"
let SORTED = "${BOX}/sorted"

sys.sh("rm -rf ${BOX}")
sys.mkdir(INBOX)
for photo in files("examples/inbox/photos/*.jpg") {
  sys.copy(photo, "${INBOX}/${triage.basename(photo)}")
}

print("${len(files("${INBOX}/*.jpg"))} photos in the inbox\n")

let filed = triage.sweep(INBOX, SORTED, LABELS)
for row in filed {
  print("  ${triage.basename(row.source)}  ->  ${row.label}/  (${round(row.score, 3)})")
}

print("")
for count in triage.tally(filed) {
  print("  ${count.n}  ${count.label}")
}

triage.manifest(filed, "${BOX}/manifest.tsv")
print("\ninbox now holds ${len(files("${INBOX}/*.jpg"))}, ${SORTED} holds ${len(files("${SORTED}/*/*.jpg"))}")
print("what moved where: ${BOX}/manifest.tsv")

# The endless version. `watch` yields a path every time one appears, so
# this files a photo the moment it is dropped in and never returns.
# for row in triage.follow(INBOX, SORTED, LABELS) {
#   print(f"filed {triage.basename(row.source)} under {row.label}")
# }
