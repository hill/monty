use "stats"

# Dried weights of plants, from Dobson (1983).
let control = [4.17, 5.58, 5.18, 6.11, 4.5, 4.61, 5.17, 4.53, 5.33, 5.14]
let treated = [6.31, 5.12, 5.54, 5.5, 5.37, 5.29, 4.92, 6.15, 5.8, 5.26]

let t = stats.t_test_two(treated, control)
print(round(t.p, 3))  # 0.048
print(round(t.effect.low, 3), round(t.effect.high, 2))  # 0.005 0.98
