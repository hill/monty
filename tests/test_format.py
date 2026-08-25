from monty.format import format_source


def test_formats_complete_language_surface():
    source = """
# analysis
fn choose(x:num,y:Dist[num])->num{
if not x>2 and true{
return y[0]+1*2
}else if x==2{return 0}else{return -1}
}
let result:{name:str,score:num}?={name:"car",score:.5}
for item in [1,2,3]{print(item)}
video("clip.mp4")[1s:2.5s].find("car",every:1s)
"""

    assert format_source(source) == """# analysis
fn choose(x: num, y: Dist[num]) -> num {
  if not x > 2 and true {
    return y[0] + 1 * 2
  } else if x == 2 {
    return 0
  } else {
    return -1
  }
}
let result: {name: str, score: num}? = {name: "car", score: 0.5}
for item in [1, 2, 3] {
  print(item)
}
video("clip.mp4")[1s:2.5s].find("car", every: 1s)
"""


def test_formatting_is_idempotent_and_preserves_comments():
    source = """# before
let x = 1  # inline
# between
print("# not a comment", x)
"""

    formatted = format_source(source)

    assert format_source(formatted) == formatted
    assert formatted == source


def test_preserves_single_blank_lines_between_logical_sections():
    source = """let x=1


# Explain y.
let y=2

print(x+y)
"""

    assert format_source(source) == """let x = 1

# Explain y.
let y = 2

print(x + y)
"""


def test_confidence_operator_keeps_evidence_visibly_grouped():
    assert format_source("if x>2@.9 {print(x)}") == """if (x > 2) @ 0.9 {
  print(x)
}
"""


def test_formats_code_cells_without_rewriting_markdown():
    source = """# %% [markdown] intro
# # Exact prose
#
# Keep  two spaces.

# %% calculation
let   d=gauss(10,2)
hist(d)
"""

    assert format_source(source) == """# %% [markdown] intro
# # Exact prose
#
# Keep  two spaces.

# %% calculation
let d = gauss(10, 2)
hist(d)
"""


def test_estimate_operator_precedence():
    source = "let d = (1 to 10) + 1\nlet e = 1 to 10 * 2\nlet f = p((20 to 40) > 35)\n"
    assert format_source(source) == source
