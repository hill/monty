let prevalence = 0.005 to 0.02
let hit = 0.85 to 0.95
let false_alarm = 0.03 to 0.07

# The chance that someone who tested positive is ill.
let found = prevalence * hit
let ill = found / (found + (1 - prevalence) * false_alarm)

if (ill < 0.5) @ 0.95 {
  print("one test is not enough")
}
