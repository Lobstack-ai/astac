import { appendFileSync, existsSync, readFileSync, writeFileSync } from 'node:fs';
const [model, inp, outp] = [process.env.MODEL, +process.env.PIN, +process.env.POUT];
const spent = () => (existsSync('/w/spend') ? readFileSync('/w/spend', 'utf8').split('\n').reduce((n, x) => n + (+x || 0), 0) : 0);
if (existsSync('/w/STOP')) process.exit(3);
if (spent() > +process.env.CAP) { writeFileSync('/w/STOP', 'cap'); process.exit(3); }
const q = readFileSync(0, 'utf8');
let why = '';
for (let n = 0; n < 6; n++) {
  try {
    const r = await fetch('https://router.huggingface.co/v1/chat/completions', { method: 'POST', signal: AbortSignal.timeout(240000), headers: { authorization: `Bearer ${process.env.HF_TOKEN}`, 'content-type': 'application/json' }, body: JSON.stringify({ model: `${model}:${process.env.PROVIDER}`, max_tokens: 16000, messages: [{ role: 'user', content: q }] }) });
    if (r.status === 402) { writeFileSync('/w/STOP', 'no credit'); process.exit(3); }
    const t = await r.text();
    if (!r.ok) throw new Error(`${r.status} ${t.slice(0, 200)}`);
    const j = JSON.parse(t), u = j.usage ?? {}, c = j.choices[0];
    const cost = ((u.prompt_tokens ?? 0) * inp + (u.completion_tokens ?? 0) * outp) / 1e6;
    appendFileSync('/w/spend', `${cost}\n`);
    appendFileSync('/w/answers.jsonl', `${JSON.stringify({ model, run: process.env.RUN, job: process.env.JOB, q: q.slice(-4000), a: c.message.content, end: c.finish_reason, usage: u, cost })}\n`);
    process.stdout.write(JSON.stringify({ result: c.message.content ?? '', total_cost_usd: cost }));
    process.exit(0);
  } catch (e) { why = String(e); await new Promise((ok) => setTimeout(ok, 5000 * (n + 1))); }
}
appendFileSync('/w/failed', `${model} ${process.env.JOB} ${why.slice(0, 200)}\n`);
process.exit(4);
