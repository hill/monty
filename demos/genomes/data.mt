# Where the sample files are, and where reports go.

use "sys"

## The path of one of the files in examples/data/bio.
fn path(name: str) -> str => beside("../../examples/data/bio/${name}")

## A list as a stream, for a function that takes one.
fn flow[T](items: T[]) -> Stream[T] {
  for item in items {
    yield item
  }
}

## Where a report goes: the first argument, or a file in /tmp.
fn report(name: str) -> str {
  let given = sys.args()
  return if len(given) > 0 { given[0] } else { "/tmp/${name}" }
}
