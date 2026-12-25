use std::path::{Path, PathBuf};

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if path.is_dir() {
            if !["target", "node_modules", ".git", ".venv", "build", "dist"].contains(&name.as_str()) {
                sources(&path, out);
            }
        } else if name.ends_with(".mt") {
            out.push(path);
        }
    }
}

#[test]
fn every_program_in_the_repository_parses() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    sources(&root, &mut files);
    assert!(files.len() > 30, "found only {} programs", files.len());
    let failures: Vec<String> = files
        .iter()
        .filter_map(|f| {
            let src = std::fs::read_to_string(f).unwrap();
            monty_syntax::parse(&src).err().map(|e| format!("{}: {e}", f.display()))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn services_layers_and_attributes_parse() {
    let src = r#"
@derive(Table)
type User = { id: num, name: str }

service Users default Live {
  ## One user.
  @get("/users/{id}")
  fn get(id: num) -> User
}

layer Fixed(name: str): Users {
  let seen = []
  fn get(id: num) -> User { return {id: id, name: name} }
}

fn hello(id: num) -> str needs { Users } => "hi ${Users.get(id).name}"

let service = 1e-3 + 1_000_000
let r = provide Fixed("ada") { hello(3) }
"#;
    let program = monty_syntax::parse(src).unwrap();
    assert_eq!(program.len(), 6);
}
