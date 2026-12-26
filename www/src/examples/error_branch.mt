# The checker refuses this before it runs. An estimate is not a fact, so an if
# has to say how sure it wants to be, as in if (cost > 30) @ 0.9.
let cost = 20 to 40

if cost > 30 {
  print("too dear")
}
