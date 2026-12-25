const rows = [...document.querySelectorAll('button')];
const draw = tallies => {
  const all = tallies.reduce((sum, t) => sum + t.votes, 0);
  for (const { name, votes } of tallies) {
    const row = rows.find(r => r.value === name);
    row.style.setProperty('--share', all ? votes / all : 0);
    row.querySelector('output').textContent = votes;
  }
};
const choose = name => rows.forEach(r => r.setAttribute('aria-pressed', r.value === name));
let mine = sessionStorage.vote;
choose(mine);
rows.forEach(row => row.onclick = async () => {
  if (row.value === mine) return;
  const was = mine;
  choose(mine = row.value);
  const sent = await fetch('/votes', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ name: mine, was }),
  }).catch(() => ({ ok: false }));
  if (sent.ok) sessionStorage.vote = mine; else choose(mine = was);
});
new EventSource('/live').onmessage = e => draw(JSON.parse(e.data));
