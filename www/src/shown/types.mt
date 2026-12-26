type Reading = {
  station: str where len(it) >= 1,
  celsius: num[C] where it > -90,
  method: "probe" or "satellite" = "probe",
}

let raw = json_text("[{\"station\": \"north\", \"celsius\": 11.5}, {\"station\": \"\", \"celsius\": 8}]")
let good, issues = raw as Reading[]

print(len(good), issues[0].path)  # 1 [1].station
