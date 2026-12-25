## Say hello, as often as you like.
##
## name: who to greet
## times: how often to say it
## loud: in capitals
@derive(Args)
type Greet = {
  name: str,
  times: num where it >= 1 = 1,
  loud: bool = false,
  skip: str[],
  style: "plain" or "warm" = "warm",
}
