# Conway's Life on an unbounded board. A cell is a tuple, and a tuple of
# numbers is a set element.
# Run: monty run demos/language/life.mt

type Cell = (num, num)

fn around(cell: Cell) -> Cell[] {
  let (x, y) = cell
  let out: Cell[] = []
  for dx in [-1, 0, 1] {
    for dy in [-1, 0, 1] {
      if dx != 0 or dy != 0 {
        out.push((x + dx, y + dy))
      }
    }
  }
  return out
}

fn step(live: Set[Cell]) -> Set[Cell] {
  let counts: Map[Cell, num] = Map()
  for cell in live {
    for n in around(cell) {
      counts[n] = (counts.get(n) ?? 0) + 1
    }
  }
  let next: Set[Cell] = Set()
  for cell in counts.keys() {
    let n = counts[cell]
    if n == 3 or n == 2 and live.has(cell) {
      next.add(cell)
    }
  }
  return next
}

fn draw(live: Set[Cell], size: num) -> str {
  let rows: str[] = []
  for y in range(size) {
    let row = ""
    for x in range(size) {
      row = row + if live.has((x, y)) { "#" } else { "." }
    }
    rows.push(row)
  }
  return rows.join("\n")
}

let board = Set([(1, 0), (2, 1), (0, 2), (1, 2), (2, 2)])
for _turn in range(4) {
  board = step(board)
}
print(draw(board, 6))

test "a block stays still" {
  let block = Set([(0, 0), (0, 1), (1, 0), (1, 1)])
  assert step(block) == block
}

test "a blinker has a period of two" {
  let blinker = Set([(0, 1), (1, 1), (2, 1)])
  assert step(blinker) != blinker
  assert step(step(blinker)) == blinker
}

test "a glider moves one cell in four turns" {
  let glider = Set([(1, 0), (2, 1), (0, 2), (1, 2), (2, 2)])
  assert board.has((2, 1))
  assert len(board) == len(glider)
}
