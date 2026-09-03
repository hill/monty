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
print("hello".reverse(), "".reverse())
print("hello".chars(), "".chars())
print("  one   two  ".words(), "   ".words())
print("don't stop believing".title(), "".title())
print("hello".contains("ell"), "hello".contains("z"))
print("banana".count("an"), "banana".count("z"))
print("a1b22c333".find_all("[0-9]+"), "abc".find_all("[0-9]+"))
# A pattern that captures still answers with whole matches.
print("a1b2".find_all("([a-z])([0-9])"))
print("a1b22c333".count_matches("[0-9]+"), "abc".count_matches("[0-9]+"))

let name = "monty"
let count = 3
let items = [1, 2]
let rec = {k: "v"}
print("bare")
print("${name} v${count}")
print("expr: ${count * 2 + 1}")
print("call: ${name.upper()}")
print("list: ${items}, record: ${rec}, duration: ${30s}")
print("absent: ${missing}, bool: ${true}")
print("nested quote: ${"inner ${count}"}")
print("braces: {literal} and ${count}")
print("a string inserts raw, so ${name} has no quotes")
print("${count} ${count} ${count}")
print("dollar stays: cost $5k and $ alone")
print("escaped: \${not run} but ${count} runs")
