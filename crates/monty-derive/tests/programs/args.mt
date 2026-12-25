use "sys"

## Say hello, as often as you like.
##
## name: who to greet
## times: how often to say it
@derive(Args)
type Greet = {
  name: str,
  times: num where it >= 1 = 1,
  loud: bool = false,
  skip: str[],
  style: "plain" or "warm" = "warm",
}

test "a line reads into the type" {
  let greet = Greet.parse(["Ada", "--times", "3", "--loud", "--skip=a", "--skip", "b"])
  assert greet == {name: "Ada", times: 3, loud: true, skip: ["a", "b"], style: "warm"}
}

test "a line that does not fit is refused" {
  assert fails {
    Greet.parse(["Ada", "--times", "0"])
  }
  assert fails {
    Greet.parse([])
  }
  assert fails {
    Greet.parse(["Ada", "--tims", "2"])
  }
}

test "the usage names every flag" {
  let usage = Greet.usage()
  assert "how often to say it (default 1)" in usage
  assert "--loud" in usage
}

fn main() {
  let greet = Greet.parse()
  for _ in range(greet.times) {
    print("hello ${greet.name}")
  }
}
