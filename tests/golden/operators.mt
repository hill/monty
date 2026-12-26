# Arithmetic, comparison, logic, membership, indexing and precedence.

print(7 + 2, 7 - 2, 7 * 2, 7 / 2, 7 % 2)
print(2 + 3 * 4, (2 + 3) * 4, -(2 + 3))
print(7 / 2 * 2, 1 / 3)
print(1 + 2 == 3, 1 < 2, 2 <= 2, 3 > 4, 4 >= 4, 1 != 2)
print("a" + "b" + "c", "ab" == "ab", "a" < "b")
print([1] + [2, 3])
print(true and false, true or false, not true)
print(true and not false or false)
print(30s + 15s, 60s - 30s, 10s * 3, 60s / 2)
print(1 in [1, 2], 9 in [1, 2], "el" in "hello")

let xs = [10, 20, 30, 40, 50]
print(xs[0], xs[4], xs[-1], xs[-2])
print(xs[1:3], xs[:2], xs[3:], xs[:], xs[2:2])
print("hello"[0], "hello"[1:4], "hello"[-1])
# A slice clamps at both ends where a single index refuses.
print("hello"[9:], "hello"[1:99], "hello"[-3:], "hello"[:-3], "hello"[3:1])

let r = {a: 1, nested: {b: 2}}
print(r.a, r.nested.b)

print(missing ?? "fallback")
let absent: num? = missing
let present: num? = 5
print(absent ?? -1, present ?? -1)

print(len(xs), len("hello"), len([]), len({a: 1}))

let (five, three) = (5, 3)
print(5 & 3, 5 | 3, five ^ three, 12 & 10, 12 | 10)
print(1 << 4, 32 >> 2, 1 << 0, 0 >> 3)
print(~0, ~5, ~-1)
print((5 | 2) == 7, 255 & 0 == 0)
