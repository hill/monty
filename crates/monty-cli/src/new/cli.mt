## Count the words in a file.
##
## path: the file to read
## top: how many words to show
@derive(Args)
type Options = {
  path: str,
  top: num where it >= 1 = 10,
}

fn count(text: str) -> {count: num, value: str}[] {
  return text.lower().words().tally()
}

fn main() {
  let options = Options.parse()
  for word in count(read(options.path)).take(options.top) {
    print("${word.count} ${word.value}")
  }
}

test "the commonest word comes first" {
  provide MemFs({"poem.txt": "The rose and the thorn"}) {
    assert count(read("poem.txt"))[0] == {count: 2, value: "the"}
  }
}

test "a line reads into options" {
  assert Options.parse(["poem.txt", "--top", "3"]) == {path: "poem.txt", top: 3}
}
