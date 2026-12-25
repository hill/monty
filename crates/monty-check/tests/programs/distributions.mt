fn spread(d: Dist[num]) -> num => d.interval().high - d.interval().low

test "a distribution answers where its weight lies" {
  let d = uniform(0, 100)
  assert d.quantile(0.25) near 25 within 3
  assert d.median() near 50 within 3
  let r = d.interval()
  assert r.low near 5 within 2
  assert r.high near 95 within 2
  assert d.interval(0.5).low near 25 within 3
  assert d.interval(level: 0.5).high near 75 within 3
  assert (d | d > 50).median() near 75 within 3
  assert fails {
    d.quantile(2)
  }
}

test "a known number is a distribution with no spread" {
  assert spread(4) == 0
  let d: Dist[num] = 3
  assert mean(d) == 3
  assert sd(d) == 0
  assert sample(d) == 3
  assert d.median() == 3
  assert p(d > 2) == 1
  assert mean(d + uniform(0, 1)) near 3.5 within 0.1
  assert mean(gauss(1, 0)) == 1
  assert mean(d | d > 2) == 3
  let all: Dist[num][] = [1, gauss(0, 1)]
  assert len(all) == 2
  if (d > 2) @ 0.9 {
  } else {
    fail("no")
  }
}

test "an estimate takes the unit written beside it" {
  let a: Dist[num[m]] = 20 to 40
  let top: num[m] = a.quantile(0.9)
  let mid: num[m] = a.median()
  assert top > mid
  let b = (20 to 40) as Dist[num[m]]
  let c: num[m] = mean(b)
  assert c > a.interval().low
}
