# Declaration, defaults, named arguments, generics, closures, recursion.

fn add(a: num, b: num) -> num {
  return a + b
}
print(add(1, 2), add(b: 4, a: 3), add(5, b: 6))

fn greet(who: str, greeting: str = "hello", mark: str = "!") -> str {
  return greeting + ", " + who + mark
}
print(greet("tom"))
print(greet("tom", "hi"))
print(greet("tom", mark: "?"))
print(greet(greeting: "yo", who: "ada", mark: "."))

fn square(x: num) => x * x
fn label(x: num) => f"<{x}>"
print(square(4), label(9))

fn first_of[T](items: T[]) -> T {
  return items[0]
}
print(first_of([1, 2]), first_of(["a"]), first_of([[true]]))

fn pair[A, B](a: A, b: B) -> {left: A, right: B} {
  return {left: a, right: b}
}
print(pair(1, "one"))

fn counter() -> fn() -> num {
  let n = 0
  fn next() -> num {
    n = n + 1
    return n
  }
  return next
}
let tick = counter()
print(tick(), tick(), tick())

fn fact(n: num) -> num {
  if n <= 1 {
    return 1
  }
  return n * fact(n - 1)
}
print(fact(0), fact(5), fact(10))

fn apply(f: fn(num) -> num, x: num) -> num {
  return f(x)
}
print(apply(square, 6), apply(fn(v: num) => v + 100, 1))

fn no_return(x: num) {
  if x > 0 {
    print("positive")
  }
}
print(no_return(1))

fn describe({name, age}: {age: num, name: str}) -> str {
  return f"{name} is {age}"
}
print(describe({name: "ada", age: 36}))

print([1, 2, 3].map(square))
print([1, 2, 3, 4].filter(fn(n: num) => n % 2 == 0))
print([1, 2, 3, 4].reduce(add, 0))
print([].map(square))
