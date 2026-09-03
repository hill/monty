# The web package: fetch, convert and reshape pages without leaving
# monty. Needs the network, so `monty test` skips it in CI.

use "web"
# %% page
# A response is data. A 404 is a status on the record, not a crash.
let home = web.get("https://example.org")
{status: home.status, ok: home.ok}
# %% markdown
# The whole page as markdown, which is how a model wants to read it.
web.markdown("https://example.org")
# %% api
# JSON comes back as Json; `as` turns it into the shape you claim.
type Repo = {
  name: str,
  stargazers_count: num,
}
let repo = web.json("https://api.github.com/repos/python/cpython") as Repo
"${repo.name} has ${repo.stargazers_count} stars"
