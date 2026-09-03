# The global functions, and the record operations that have no method form.

print(str(1), str(3.5), str(true), str(missing), str([1, 2]), str({a: 1}), str(30s))
print(num("3.5"), num("-2"), num("0"))
print(abs(-3), abs(3), abs(0))
print(min(1, 2), min(2, 1), max(1, 2), max(-1, -2))
print(round(1.4), round(1.5), round(1.567), round(-1.5))
print(floor(1.9), floor(-1.1), floor(2))
print(sum([1, 2, 3]), sum([]), sum([-1, 1]))
print(len([1, 2]), len(""), len("abc"), len({a: 1, b: 2}))
print(range(0), range(3), range(1, 4), range(-2, 2))
print(chr(65), chr(233), ord("A"), ord("é"))
print(fields({b: 2, a: 1}), fields({}))

let base = {x: 1, y: 2}
print({...base})
print({...base, y: 9})
print({...base, z: 3})
print({...base, ...{x: 100}})

print(1.001 near 1 within 0.01)
print(1.5 near 1 within 0.01)
print(0 near 0 within 0)

print(is_null(null()))
print(json_str(json_text("\"hi\"")))
print(json_at(json_text("{\"a\": {\"b\": 7}}"), "a"))
print(json_names(json_text("{\"a\": 1, \"b\": 2}")))
print(json_kind(json_text("{}")), json_kind(json_text("[]")), json_kind(json_text("\"s\"")))
print(json_kind(json_text("1")), json_kind(json_text("true")), json_kind(json_text("null")))
print(json_items(json_text("[1, \"two\", []]")).map(fn(j: Json) => json_kind(j)))
print(json_items(json_text("[]")))

print(md5_hex(""), md5_hex("abc"))
print(sha1_hex("abc"))
print(sha256_hex("abc"))
