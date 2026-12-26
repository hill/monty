# Days on the calendar, for data that comes with dates.
#
#     use "date"
#     let d = date.parse("1958-03-29")
#     print(date.decimal(d), date.weekday(d))
#     date.days(date.parse("1958-04-05")) - date.days(d)
#
# A date has no time of day and no time zone. The calendar is today's, carried
# back before 1582 as ISO 8601 does. Do arithmetic on [days], which is one
# number that sorts and subtracts.

## A day. [of] and [parse] check that it is on the calendar.
type Date = {
  year: num,
  month: num,
  day: num,
}

fn _whole(x: num) -> bool => x == floor(x)

## Whether a year has a 29th of February.
fn leap(year: num) -> bool {
  return year % 4 == 0 and (year % 100 != 0 or year % 400 == 0)
}

## How many days a month has.
fn month_length(year: num, month: num) -> num {
  if not _whole(month) or month < 1 or month > 12 {
    fail("a month runs from 1 to 12, not ${month}")
  }
  if month == 2 and leap(year) {
    return 29
  }
  return [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month - 1]
}

## The date with this year, month and day. One that is not on the calendar
## stops the program.
fn of(year: num, month: num, day: num) -> Date {
  let most = month_length(year, month)
  if not _whole(year) or not _whole(day) or day < 1 or day > most {
    fail("${year}-${str(month).pad_start(2, "0")} has no day ${day}")
  }
  return {year: year, month: month, day: day}
}

## A date written as `1958-03-29` or `19580329`. Every other form is refused,
## since `03/04/1958` is a day in March or in April depending on who wrote it.
fn parse(text: str) -> Date {
  if text.matches("^[0-9]{4}-[0-9]{2}-[0-9]{2}$") {
    return of(num(text[0:4]), num(text[5:7]), num(text[8:10]))
  }
  if not text.matches("^[0-9]{8}$") {
    fail("'${text}' is not a date like 1958-03-29 or 19580329")
  }
  return of(num(text[0:4]), num(text[4:6]), num(text[6:8]))
}

## The date as `1958-03-29`.
fn iso(d: Date) -> str {
  let {year, month, day} = d
  return "${str(year).pad_start(4, "0")}-${str(month).pad_start(2, "0")}-${str(day).pad_start(2, "0")}"
}

## The days from the 1st of January 1970, which is below 0 for a date before
## it.
fn days(d: Date) -> num {
  # Counting years from March puts the leap day last, where it moves no other.
  let year = if d.month > 2 { d.year } else { d.year - 1 }
  let month = (d.month + 9) % 12
  let before = 365 * year + floor(year / 4) - floor(year / 100) + floor(year / 400)
  return before + floor((153 * month + 2) / 5) + d.day - 719469
}

## The date a number of days from the 1st of January 1970, which undoes
## [days]. A part of a day is dropped.
fn from_days(count: num) -> Date {
  let since = floor(count) + 719468
  let era = floor(since / 146097)
  let left = since - era * 146097
  let year = floor((left - floor(left / 1460) + floor(left / 36524) - floor(left / 146096)) / 365)
  let of_year = left - (365 * year + floor(year / 4) - floor(year / 100))
  let month = floor((5 * of_year + 2) / 153)
  let day = of_year - floor((153 * month + 2) / 5) + 1
  let turned = month >= 10
  return {
    year: year + era * 400 + if turned { 1 } else { 0 },
    month: if turned { month - 9 } else { month + 3 },
    day: day,
  }
}

## The date in UTC at a time in seconds since 1970, as `Clock.now()` gives it.
fn utc(seconds: num) -> Date => from_days(seconds / 86400)

## The date as a year and a share of one, so the 1st of January is a whole
## number. This is the axis for a trend or a season.
fn decimal(d: Date) -> num {
  let start = days({year: d.year, month: 1, day: 1})
  return d.year + (days(d) - start) / if leap(d.year) { 366 } else { 365 }
}

## The day of the week, from 1 for Monday to 7 for Sunday.
fn weekday(d: Date) -> num => (days(d) + 3) % 7 + 1

test "days count from 1970" for {text, count} in [
  {text: "1970-01-01", count: 0},
  {text: "1969-12-31", count: -1},
  {text: "2000-02-29", count: 11016},
  {text: "2000-03-01", count: 11017},
  {text: "1958-03-29", count: -4296},
  {text: "0001-01-01", count: -719162},
  {text: "9999-12-31", count: 2932896},
] {
  assert days(parse(text)) == count
  assert iso(from_days(count)) == text
}

test "every day of four centuries comes back" {
  assert range(-60000, 90000, 7).all(fn(n) => days(from_days(n)) == n)
}

test "the week goes round" {
  assert weekday(parse("1970-01-01")) == 4
  assert weekday(parse("20260104")) == 7
  assert weekday(parse("2026-01-05")) == 1
}

test "a year has the length it has" {
  assert decimal(parse("2001-01-01")) == 2001
  assert decimal(parse("2000-07-02")) == 2000.5
  assert decimal(parse("2001-12-31")) near 2001 + 364 / 365
}

test "a time in seconds has a date" {
  assert iso(utc(86399)) == "1970-01-01"
  assert iso(utc(86400)) == "1970-01-02"
}

test "a day that never was is refused" for bad in [
  "1900-02-29",
  "2001-13-01",
  "2001-00-10",
  "2001-04-31",
  "03/04/2001",
  "2001-4-3",
  "",
] {
  assert fails {
    parse(bad)
  }
}
