---
title: A first program
summary: Ten minutes, one file, most of the language.
order: 1
---

Every line below runs. Save it as `orders.mt` and run `monty run orders.mt`.

```monty
type Order = {
  sku: str where len(it) >= 1,
  qty: num where it >= 1,
  price: num where it >= 0,
  currency: str in ["USD", "AUD", "EUR"] = "AUD",
}

fn total(o: Order) -> num {
  return o.qty * o.price
}

let raw = json_text("{\"sku\": \"A-11\", \"qty\": 3, \"price\": 12.5}")
let order = raw as Order

print(order.sku, "costs", total(order), order.currency)
```

```text
A-11 costs 37.5 AUD
```

The type did three jobs. It described the shape, it validated the JSON, and it
told the checker what `order.sku` is.

## Bad data stops at the door

```monty
type Order = {sku: str where len(it) >= 1, qty: num where it >= 1}

let bad = json_text("{\"sku\": \"\", \"qty\": 0}")
let order, issues = bad as Order

for i in issues {
  print(i.path, "-", i.message)
}
```

```text
qty - 0 fails qty >= 1
sku - "" fails len(sku) >= 1
```

Binding the issues is what stops a conversion from ending the program. Without
that second name, a value that does not fit is a failure.

## Numbers you are not sure about

An estimate is written as a 90% interval and behaves like a number.

```monty
let cost = 20 to 40
let units = 900 to 1100
let spend = cost * units

print("mean:", mean(spend))
print("p(over 40k):", p(spend > 40000))
```

```text
mean: 28567.66
p(over 40k): 0.0515
```

## Branching needs a threshold

```monty
let spend = (20 to 40) * (900 to 1100)

if (spend > 40000) @ 0.9 {
  print("almost certainly over budget")
} else {
  print("not sure enough to say")
}
```

```text
not sure enough to say
```

Drop the `@ 0.9` and the program never runs.

```monty-error
let spend = (20 to 40) * (900 to 1100)

if spend > 40000 {
  print("over budget")
}
```

```text
error (line 3, col 10): branching on a distribution (Dist[bool]) without a confidence level
  try: if p(d) > 0.9 { } or if (d) @ 0.9 { }
```

## Tests live beside the code

```monty
fn total(qty: num, price: num) -> num {
  return qty * price
}

test "a line total multiplies out" {
  assert total(3, 12.5) == 37.5
}

test "the table of cases" for {qty, price, want} in [
  {qty: 1, price: 10, want: 10},
  {qty: 4, price: 2.5, want: 10},
] {
  assert total(qty, price) == want
}
```

`monty test` runs both.

## Where to go next

Read [values](/docs/values) for the types you start from, then
[distributions](/docs/distributions) for the part that makes monty different.
