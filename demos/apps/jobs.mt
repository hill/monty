# A job queue that survives a restart, retries with a growing wait, and gives
# up in the end. The tests own the clock, so an hour of waiting is instant.
# Run: monty run demos/apps/jobs.mt

use "sqlite"

@derive(Row)
type Job = {
  id: num?,
  task: str,
  tries: num = 0,
  due: num,
  state: "waiting" or "done" or "dead" = "waiting",
  problem: str?,
}

let TRIES = 5

service Worker {
  ## Does one task, and says what went wrong when something did.
  fn work(task: str) -> str?
}

## How long to wait after a number of failures.
##
##   backoff(1)  #=> 2s
##   backoff(4)  #=> 16s
fn backoff(tries: num) -> dur {
  return range(tries).reduce(fn(wait: dur, _: num) => wait * 2, 1s)
}

fn enqueue(db: sqlite.Db, task: str, wait: dur = 0s) -> Job {
  let job = {id: missing, task: task, tries: 0, due: Clock.now() + wait / 1s, state: "waiting", problem: missing}
  return Job.insert(db, job as Job)
}

fn attempt(db: sqlite.Db, job: Job) -> Job {
  let problem = Worker.work(job.task)
  let tries = job.tries + 1
  let state = match problem {
    missing            => "done"
    _ if tries < TRIES => "waiting"
    _                  => "dead"
  }
  let due = if state == "waiting" { Clock.now() + backoff(tries) / 1s } else { job.due }
  let after = {...job, tries: tries, due: due, state: state, problem: problem} as Job
  Job.update(db, after)
  return after
}

fn upcoming(db: sqlite.Db) -> Job? {
  return Job.where(db, "state = 'waiting' order by due, id limit 1", {}).first()
}

## Work until nothing is waiting, sleeping through the gaps.
fn drain(db: sqlite.Db) -> Stream[Job] {
  while true {
    let job = upcoming(db)
    if job == missing {
      break
    }
    let early = job.due - Clock.now()
    if early > 0 {
      Clock.sleep(early * 1s)
    }
    yield attempt(db, job)
  }
}

layer Flaky(failures: num): Worker {
  let seen: Map[str, num] = Map()

  fn work(task: str) -> str? {
    seen[task] = (seen.get(task) ?? 0) + 1
    return if seen[task] <= failures { "the line was busy" } else { missing }
  }
}

fn main() {
  let db = sqlite.memory()
  Job.create(db)
  enqueue(db, "send the invoice")
  enqueue(db, "resize the photos", wait: 1s)
  provide Flaky(1) {
    for job in drain(db) {
      print("${job.state.pad_end(8)} ${job.task} ${job.problem ?? ""}")
    }
  }
}

layer Hands(time: {now: num}): Clock {
  fn now() -> num => time.now
  fn sleep(wait: dur) -> nil {
    time.now = time.now + wait / 1s
  }
}

fn queue(tasks: str[]) -> sqlite.Db {
  let db = sqlite.memory()
  Job.create(db)
  tasks.map(fn(t: str) => enqueue(db, t))
  return db
}

test "a failure waits longer each time" {
  let time = {now: 0}
  provide Hands(time) {
    provide Flaky(3) {
      let runs = drain(queue(["mail"])).collect()
      assert runs.map(fn(j: Job) => j.state) == ["waiting", "waiting", "waiting", "done"]
      assert runs.map(fn(j: Job) => j.due) == [2, 6, 14, 14]
    }
  }
  assert time.now == 14
}

test "a hopeless job is given up" {
  let time = {now: 0}
  provide Hands(time) {
    provide Flaky(100) {
      let last = drain(queue(["mail"])).collect()[-1]
      assert last.state == "dead"
      assert last.problem == "the line was busy"
    }
  }
}

test "one bad job does not hold up the rest" {
  let time = {now: 0}
  provide Hands(time) {
    provide Flaky(1) {
      let order = drain(queue(["a", "b"])).map(fn(j: Job) => "${j.task} ${j.tries}").collect()
      assert order == ["a 1", "b 1", "a 2", "b 2"]
    }
  }
}

test "a job can be put off" {
  let time = {now: 100}
  provide Hands(time) {
    provide Flaky(0) {
      let db = queue([])
      enqueue(db, "report", wait: 3600s)
      drain(db).collect()
    }
  }
  assert time.now == 3700
}
