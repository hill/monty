# Every string method, and f-string interpolation of every value kind.

let s = "  Hello, World  "
print(s.trim(), s.trim_start() + "|", "|" + s.trim_end())
print(s.lower(), s.upper())
print("a,b,,c".split(","))
print("one\ntwo\nthree".lines())
print("a-b-c".replace("-", "+"))
print("hello".starts_with("he"), "hello".starts_with("x"))
print("hello".ends_with("lo"), "hello".ends_with("x"))
print("hello".index_of("l"), "hello".index_of("z"))
print("ab".repeat(3), "ab".repeat(0))
print("7".pad_start(3), "7".pad_start(3, "0"), "7".pad_end(3, "."))
print("hello".matches("l+o"), "hello".matches("^z"))
print("a1b22c".search("[0-9]+"), "abc".search("[0-9]+"))
print(["a", "b", "c"].join(" / "), [].join(","))

let name = "monty"
let count = 3
let items = [1, 2]
let rec = {k: "v"}
print(f"bare")
print(f"{name} v{count}")
print(f"expr: {count * 2 + 1}")
print(f"call: {name.upper()}")
print(f"list: {items}, record: {rec}, duration: {30s}")
print(f"absent: {missing}, bool: {true}")
print(f"nested quote: {f"inner {count}"}")
print(f"braces: {{literal}} and {count}")
print(f"a string inserts raw, so {name} has no quotes")
print(f"{count} {count} {count}")
