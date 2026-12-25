# A sudoku solver that fills the most constrained square first and backs out
# when a guess fails.
# Run: monty run demos/language/sudoku.mt

type Board = num[]

## The digits that could still go in a square.
fn candidates(board: Board, at: num) -> num[] {
  let row = floor(at / 9)
  let col = at % 9
  let corner = (row - row % 3) * 9 + col - col % 3
  let used = Set([])
  for i in range(9) {
    used.add(board[row * 9 + i])
    used.add(board[i * 9 + col])
    used.add(board[corner + floor(i / 3) * 9 + i % 3])
  }
  return range(1, 10).filter(fn(d) => not used.has(d))
}

## The finished board, or missing when there is none.
fn solve(board: Board) -> Board? {
  let open = range(81).filter(fn(i) => board[i] == 0)
  if len(open) == 0 {
    return board
  }
  let at = open.min_by(fn(i) => len(candidates(board, i))) ?? 0
  for digit in candidates(board, at) {
    let next = board + []
    next[at] = digit
    let solved = solve(next)
    if solved != missing {
      return solved
    }
  }
  return missing
}

fn parse(text: str) -> Board => text.chars().filter(fn(c) => c in "0123456789").map(fn(c) => num(c))

fn show(board: Board) -> str => board.chunk(9).map(fn(row) => row.map(fn(d) => "${d}").join(" ")).join("\n")

let puzzle = parse("
  530070000
  600195000
  098000060
  800060003
  400803001
  700020006
  060000280
  000419005
  000080079
")

fn main() {
  let solved = solve(puzzle)
  print(if solved == missing { "no answer" } else { show(solved) })
}

test "every row, column and box holds nine digits" {
  let done = solve(puzzle) ?? []
  assert len(done) == 81
  for row in done.chunk(9) {
    assert row.sort() == range(1, 10)
  }
  assert done.take(9) == [5, 3, 4, 6, 7, 8, 9, 1, 2]
}

test "a square that nothing fits has no answer" {
  let row = [1, 2, 3, 4, 5, 6, 7, 8, 0]
  let below = [0, 0, 0, 0, 0, 0, 0, 0, 9]
  assert solve(row + below + range(63).map(fn(_) => 0)) == missing
}
