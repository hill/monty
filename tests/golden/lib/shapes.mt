## Areas, for the module corpus case.
type Rect = {
  h: num,
  w: num,
}

fn area(r: Rect) -> num {
  return r.w * r.h
}

fn scale(r: Rect, by: num) -> Rect {
  return {w: r.w * by, h: r.h * by}
}

fn _private(x: num) -> num {
  return x
}

let unit = {w: 1, h: 1}
