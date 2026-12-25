# Matrices of numbers, and what they factor into.
#
#     use "linalg"
#     let m = linalg.matrix([[2, 1], [1, 3]])
#     m.solve([3, 5])                  # [0.8, 1.4]
#     m.mul(m.inverse())
#
# A matrix never changes once it is made. A row or column counts from 0, and
# from the end when it is negative, as on a list.

## A dense matrix.
native type Matrix

## An orthogonal [q] and an upper triangular [r] whose product is the matrix.
type Qr = {
  q: Matrix,
  r: Matrix,
}

## Singular values [s], largest first, with their vectors as the columns of
## [u] and [v]. The matrix is `u * s * transpose(v)`.
type Svd = {
  u: Matrix,
  s: num[],
  v: Matrix,
}

## Eigenvalues, largest first, with their vectors as columns.
type Eigen = {
  values: num[],
  vectors: Matrix,
}

## A matrix from its rows.
native fn matrix(rows: num[][]) -> Matrix

## A matrix from its columns.
native fn from_columns(columns: num[][]) -> Matrix

## The square matrix with 1 on its diagonal and 0 elsewhere.
native fn identity(n: num) -> Matrix

## A matrix of one number throughout.
native fn fill(rows: num, columns: num, value: num = 0) -> Matrix

## How many rows and columns there are.
native fn shape(m: Matrix) -> (num, num)

## The rows as lists, which undoes [matrix].
native fn rows(m: Matrix) -> num[][]

## The entry at row i and column j.
native fn at(m: Matrix, i: num, j: num) -> num

## Row i.
native fn row(m: Matrix, i: num) -> num[]

## Column j.
native fn column(m: Matrix, j: num) -> num[]

## The sum of two matrices of one shape.
native fn add(a: Matrix, b: Matrix) -> Matrix

## The first matrix less the second.
native fn sub(a: Matrix, b: Matrix) -> Matrix

## Every entry times a number.
native fn scale(m: Matrix, by: num) -> Matrix

## The matrix product.
native fn mul(a: Matrix, b: Matrix) -> Matrix

## The product with a list taken as a column.
native fn apply(m: Matrix, x: num[]) -> num[]

## Rows as columns.
native fn transpose(m: Matrix) -> Matrix

## The sum of the diagonal.
native fn trace(m: Matrix) -> num

## The Frobenius norm, the square root of the summed squares.
native fn norm(m: Matrix) -> num

## The determinant.
native fn det(m: Matrix) -> num

## How many independent columns there are, to rounding.
native fn rank(m: Matrix) -> num

## How far a relative error can grow in [solve]. At 1e16 no digits are left.
native fn condition(m: Matrix) -> num

## The inverse. [solve] is quicker and more accurate for one system.
native fn inverse(m: Matrix) -> Matrix

## The x for which `apply(a, x)` is b.
native fn solve(a: Matrix, b: num[]) -> num[]

## [solve] for each column of b at once.
native fn solve_all(a: Matrix, b: Matrix) -> Matrix

## The x that brings `apply(a, x)` closest to b, when a has more rows than
## columns. `stats.ols` adds the errors and the intervals.
native fn least_squares(a: Matrix, b: num[]) -> num[]

## The lower triangular matrix whose product with its transpose is m, for a
## symmetric positive definite m.
native fn cholesky(m: Matrix) -> Matrix

## An orthogonal and a triangular factor.
native fn qr(m: Matrix) -> Qr

## The singular value decomposition.
native fn svd(m: Matrix) -> Svd

## The eigenvalues and eigenvectors of a symmetric matrix.
native fn eigen(m: Matrix) -> Eigen

## The matrix with a list on its diagonal and 0 elsewhere.
fn diagonal(xs: num[]) -> Matrix {
  let n = range(len(xs))
  return matrix(n.map(fn(i: num) => n.map(fn(j: num) => if i == j { xs[i] } else { 0 })))
}

## The dot product of two lists.
fn dot(a: num[], b: num[]) -> num {
  if len(a) != len(b) {
    fail("a dot product pairs two lists, and these hold ${len(a)} and ${len(b)} numbers")
  }
  return range(len(a)).map(fn(i: num) => a[i] * b[i]).sum()
}

fn _close(a: Matrix, b: Matrix) -> bool {
  return norm(sub(a, b)) < 1e-9
}

test "a solution solves" {
  let m = matrix([[2, 1], [1, 3]])
  let x = m.solve([3, 5])
  assert x[0] near 0.8
  assert x[1] near 1.4
  assert m.det() near 5
  assert _close(m.mul(m.inverse()), identity(2))
}

test "rows and columns" {
  let m = matrix([[1, 2, 3], [4, 5, 6]])
  assert m.shape() == (2, 3)
  assert m.row(-1) == [4, 5, 6]
  assert m.column(1) == [2, 5]
  assert m.transpose().rows() == [[1, 4], [2, 5], [3, 6]]
  assert m.apply([1, 0, 1]) == [4, 10]
}

test "matrices are equal entry by entry" {
  assert matrix([[1, 2]]) == matrix([[1, 2]])
  assert matrix([[1, 2]]) != matrix([[1], [2]])
}

test "factors multiply back" {
  let m = matrix([[4, 2, 1], [2, 5, 3], [1, 3, 6]])
  let l = m.cholesky()
  assert _close(l.mul(l.transpose()), m)
  let f = m.qr()
  assert _close(f.q.mul(f.r), m)
  let d = m.svd()
  assert _close(d.u.mul(diagonal(d.s)).mul(d.v.transpose()), m)
  let e = m.eigen()
  assert _close(e.vectors.mul(diagonal(e.values)).mul(e.vectors.transpose()), m)
  assert e.values.sum() near m.trace()
}

test "a matrix with no answer is refused" for bad in [
  fn() { matrix([[1, 2], [3]]) },
  fn() { matrix([]) },
  fn() { matrix([[1, 2], [2, 4]]).inverse() },
  fn() { matrix([[1, 2, 3], [4, 5, 6]]).det() },
  fn() { matrix([[1, 2], [2, 1]]).cholesky() },
  fn() { matrix([[1, 2]]).mul(matrix([[1, 2]])) },
] {
  assert fails {
    bad()
  }
}
