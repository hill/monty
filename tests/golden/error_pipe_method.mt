# map is a method, not a free function, so it is not a pipe target.

let xs = [1, 2, 3]
print(xs |> map(fn(n: num) => n * 2))
