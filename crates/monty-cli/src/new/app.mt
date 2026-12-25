use "http"
use "sys"

type Note = {
  id: num,
  text: str,
}

type Draft = {
  text: str where len(it) >= 1,
}

## Notes, newest last.
@derive(Http)
service Notes {
  @get("/notes")
  fn all() -> Note[]

  @get("/notes/{id}")
  fn find(id: num) -> Note?

  @post("/notes")
  fn add(draft: Draft) -> Note
}

layer Memory: Notes {
  let notes: Note[] = []

  fn all() -> Note[] => notes

  fn find(id: num) -> Note? => notes.find(fn(n: Note) => n.id == id)

  fn add(draft: Draft) -> Note {
    let note: Note = {id: len(notes) + 1, text: draft.text}
    notes.push(note)
    return note
  }
}

fn main() {
  let port = num(sys.env("PORT") ?? "8080")
  provide Memory {
    print("http://127.0.0.1:${port}/notes")
    Notes.serve(port)
  }
}

test "a note comes back by its id" {
  provide Memory {
    let made = Notes.handle(http.request("POST", "/notes", json_of({text: "milk"})))
    assert json_text(made.body) as Note == {id: 1, text: "milk"}
    assert Notes.handle(http.request("GET", "/notes/1")).status == 200
    assert Notes.handle(http.request("GET", "/notes/2")).status == 404
  }
}

test "an empty note is refused" {
  provide Memory {
    assert Notes.handle(http.request("POST", "/notes", json_of({text: ""}))).status == 400
  }
}
