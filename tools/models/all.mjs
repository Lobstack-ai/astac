import { spawn } from 'node:child_process';
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
const M = JSON.parse(process.env.MODELS), RUNS = +process.env.RUNS, ONLY = process.env.ONLY?.split(',');
const jobs = [['jobs', 'old'], ['jobs/new', 'new']].flatMap(([d, k]) => readdirSync(`/w/astac/${d}`).filter((f) => f.endsWith('.astc')).map((f) => ({ d, k, id: f.slice(0, 2) }))).filter((j) => !ONLY || ONLY.includes(j.id));
const marks = [];
const one = (m, run, j) => new Promise((ok) => {
  const out = `/w/out-${m.id.replace(/\W/g, '_')}-${run}-${j.id}.json`;
  const p = spawn('node', ['tools/jobs.mjs', '--dir', j.d, '--only', j.id, '--tries', '3', '--model', 'node /w/call.mjs', '--out', out], { cwd: '/w/astac', env: { ...process.env, MODEL: m.id, PROVIDER: m.by, PIN: m.in, POUT: m.out, RUN: run, JOB: j.id }, stdio: 'ignore' });
  p.on('close', () => { marks.push({ model: m.id, run, kind: j.k, job: j.id, ...(existsSync(out) ? JSON.parse(readFileSync(out, 'utf8')).marks[0] : { none: true }) }); ok(); });
});
for (let run = 1; run <= RUNS && !existsSync('/w/STOP'); run++) {
  await Promise.all(M.map(async (m) => { const todo = [...jobs]; await Promise.all(Array.from({ length: 6 }, async () => { for (let j; (j = todo.shift()); ) if (!existsSync('/w/STOP')) await one(m, run, j); })); }));
  writeFileSync('/w/marks.json', JSON.stringify(marks));
}
const spend = readFileSync('/w/spend', 'utf8').split('\n').reduce((n, x) => n + (+x || 0), 0);
for (const m of M) for (const k of ['old', 'new']) {
  const s = marks.filter((x) => x.model === m.id && x.kind === k), a = s.filter((x) => !x.none);
  console.log(`${m.id} ${k}: ${a.filter((x) => x.checks).length} check, ${a.filter((x) => x.first).length} first, ${a.filter((x) => x.inTries).length} in 3, of ${a.length} (${s.length - a.length} no answer)`);
}
console.log(`spent $${spend.toFixed(2)}`, existsSync('/w/STOP') ? `STOPPED: ${readFileSync('/w/STOP')}` : '');
if (existsSync('/w/failed')) console.log(readFileSync('/w/failed', 'utf8').split('\n').slice(0, 3).join(' || ').slice(0, 500));
