# A command-line ledger. Every operation of the service is a subcommand, and
# the entries live in a CSV file that opens in any spreadsheet.
# Run: monty run demos/apps/spend.mt add 4.50 coffee --tag food

use "sys"

type Amount = num where it > 0

@derive(Csv)
type Entry = {
  day: str,
  amount: Amount,
  what: str,
  tag: str = "other",
}

## Keep track of what goes out.
@derive(Cli)
service Ledger {
  ## Write down something you paid for.
  ##
  ## amount: what it cost
  ## what: what it was
  ## tag: what to count it under
  fn add(amount: Amount, what: str, tag: str = "other") -> str

  ## Show the entries.
  ##
  ## tag: only the ones under this tag
  fn list(tag: str?) -> str

  ## Show what each tag comes to.
  fn total() -> str
}

## The date of a moment, in UTC.
##
##   day_of(0)  #=> "1970-01-01"
##   day_of(951_782_400)  #=> "2000-02-29"
##   day_of(1_798_761_599)  #=> "2026-12-31"
fn day_of(seconds: num) -> str {
  # Years counted from March keep the leap day at the end of one.
  let days = floor(seconds / 86_400) + 719_468
  let era = floor(days / 146_097)
  let of_era = days % 146_097
  let year = floor((of_era - floor(of_era / 1460) + floor(of_era / 36_524) - floor(of_era / 146_096)) / 365)
  let of_year = of_era - (365 * year + floor(year / 4) - floor(year / 100))
  let month = floor((5 * of_year + 2) / 153)
  let day = of_year - floor((153 * month + 2) / 5) + 1
  let calendar = if month < 10 { month + 3 } else { month - 9 }
  let shown = year + era * 400 + if calendar <= 2 { 1 } else { 0 }
  return "${shown}-${two(calendar)}-${two(day)}"
}

fn two(n: num) -> str => "${n}".pad_start(2, "0")

## An amount with its cents.
##
##   money(4.5)  #=> "4.50"
##   money(1200)  #=> "1200.00"
fn money(amount: num) -> str {
  let cents = round(amount * 100)
  return "${floor(cents / 100)}.${two(cents % 100)}"
}

layer Book(path: str): Ledger {
  fn add(amount: Amount, what: str, tag: str = "other") -> str {
    let entry = {day: day_of(Clock.now()), amount: amount, what: what, tag: tag} as Entry
    Entry.write_csv(path, entries(path) + [entry])
    return "${money(amount)} on ${what}"
  }

  fn list(tag: str?) -> str {
    let shown = entries(path).filter(fn(e: Entry) => tag == missing or e.tag == tag)
    return shown.map(fn(e: Entry) => "${e.day}  ${money(e.amount).pad_start(9)}  ${e.what}").join("\n")
  }

  fn total() -> str {
    let sums: Map[str, num] = Map()
    for e in entries(path) {
      sums[e.tag] = (sums.get(e.tag) ?? 0) + e.amount
    }
    let tags = sums.keys().sort(by: fn(t: str) => sums[t], desc: true)
    return tags.map(fn(t: str) => "${money(sums[t]).pad_start(9)}  ${t}").join("\n")
  }
}

fn entries(path: str) -> Entry[] {
  return if Fs.exists(path) { Entry.read_csv(path) } else { [] }
}

fn main() {
  provide Book(sys.env("LEDGER") ?? "spend.csv") {
    Ledger.cli()
  }
}

layer Noon(day: num): Clock {
  fn now() -> num => day * 86_400 + 43_200
  fn sleep(time: dur) -> nil {
  }
}

test "what is written down adds up" {
  provide MemFs(Map()) {
    provide Noon(20_000) {
      provide Book("spend.csv") {
        Ledger.add(4.5, "coffee", tag: "food")
        Ledger.add(30, "a book, used")
        Ledger.add(12.25, "lunch", tag: "food")
        assert Ledger.total() == "    30.00  other\n    16.75  food"
        assert Ledger.list("food") == "2024-10-04       4.50  coffee\n2024-10-04      12.25  lunch"
        assert len(Ledger.list(missing).lines()) == 3
      }
    }
  }
}

test "the command line reaches the same ledger" {
  provide MemFs(Map()) {
    provide Noon(0) {
      provide Book("spend.csv") {
        Ledger.cli(["add", "4.50", "coffee", "--tag", "food"])
        assert Fs.read("spend.csv").lines() == ["day,amount,what,tag", "1970-01-01,4.5,coffee,food"]
        assert fails {
          Ledger.cli(["add", "-1", "refund"])
        }
      }
    }
  }
}
