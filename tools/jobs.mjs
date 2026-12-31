// Who writes good Astac? 60 jobs in plain words, each with tests the writer
// never sees. The jobs are in jobs/: the comment on top is the job, then an
// answer that works, then the hidden tests.
//
//   node tools/jobs.mjs --self                  every answer passes its hidden
//                                               tests, and an agent that does
//                                               nothing fails them
//   node tools/jobs.mjs --model "<command>"     ask a model. The question goes in on
//                                               standard input, the answer comes out
//   node tools/jobs.mjs --answers <folder>      mark answers already written, one
//                                               file each: 01-count-files.astc
//   node tools/jobs.mjs --export <folder>       write guide.md and jobs.md, for a
//                                               writer that can't be run from here
//
//   --tries 3     how many goes a model gets. After the first it's told what the
//                 checker and its own tests said, never what the hidden tests are
//   --only 07,12  just these
//   --out x.json  keep the marks
//   --dir jobs/new  other jobs. These were written after the guide, and the guide
//                   isn't changed because of how anybody does on them
//
// A writer sees the guide and the job, and nothing else. If a command answers
// with JSON that has `result` and `total_cost_usd`, the cost is added up.
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const astac = join(root, 'target/release/astac');
const arg = (name) => {
  const i = process.argv.indexOf(`--${name}`);
  return i < 0 ? null : (process.argv[i + 1] ?? '');
};
const MARK = '// ---- hidden tests ----\n';
const RULES = `Write the whole program in Astac, with at least one test of your own.
Use the names, words and file names in the job exactly as they are written.
Ask once for each thing that can't be undone, unless the job says otherwise.
Answer with the program only.`;

if (!existsSync(astac)) throw new Error('Build it first: cargo build --release');
const work = mkdtempSync(join(tmpdir(), 'astac-jobs-'));
const only = arg('only')?.split(',');
const from = join(root, arg('dir') ?? 'jobs');
const jobs = readdirSync(from)
  .filter((f) => f.endsWith('.astc') && (!only || only.includes(f.slice(0, 2))))
  .sort()
  .map((f) => {
    const all = readFileSync(join(from, f), 'utf8');
    const [answer, tests] = all.split(MARK);
    const words = [];
    for (const line of all.split('\n')) {
      if (!line.startsWith('//')) break;
      words.push(line.replace(/^\/\/ ?/, ''));
    }
    if (!tests || !words.length) throw new Error(`${f} needs a job, an answer and hidden tests`);
    return { id: f.replace('.astc', ''), job: words.join(' '), answer: answer.split('\n').slice(words.length).join('\n'), tests };
  });

/** The program in a model's answer, whether or not it wrapped it in ```. */
const codeIn = (text) => {
  const blocks = [...text.matchAll(/```[a-z]*\n([\s\S]*?)```/g)].map((m) => m[1]);
  return (blocks.sort((a, b) => b.length - a.length)[0] ?? text).trim() + '\n';
};

/** The program without its own tests, so only the hidden ones are run. */
export function withoutTests(program) {
  const out = [];
  let raw = false;
  let inTest = false;
  for (const line of program.split('\n')) {
    if (!raw && !inTest && /^test\s+"/.test(line)) {
      inTest = !/\}\s*$/.test(line) || /\{\s*$/.test(line);
      if ((line.match(/"""/g) ?? []).length % 2) raw = true;
      continue;
    }
    if ((line.match(/"""/g) ?? []).length % 2) raw = !raw;
    if (!inTest) out.push(line);
    else if (!raw && /^\}/.test(line)) inTest = false;
  }
  return out.join('\n');
}

const run = (program, name) => {
  const file = join(work, `${name}.astc`);
  writeFileSync(file, program);
  const r = spawnSync(astac, ['test', file], { encoding: 'utf8', timeout: 30_000 });
  return { ok: r.status === 0, text: `${r.stdout}${r.stderr}`.replaceAll(file, 'program.astc') };
};
const hidden = (program, job) => run(`${withoutTests(program)}\n${job.tests}`, job.id);

/** The same program with every main doing nothing, to be sure the tests notice. */
const idle = (program) =>
  program.replace(/^ {2}fn main\((.*?)\)( -> ([^{]+))? \{\n[\s\S]*?^ {2}\}$/gm, (_, takes, __, gives) => {
    const g = (gives ?? '').trim();
    const nothing = g === 'Int' ? '0' : g === 'Money' ? '$0' : g === 'Text' ? '""' : g.startsWith('List') ? `var none: ${g} = []\n    none` : '';
    return `  fn main(${takes})${g ? ` -> ${g}` : ''} {\n    ${nothing}\n  }`;
  });

if (process.argv.includes('--self')) {
  let bad = 0;
  for (const j of jobs) {
    const right = hidden(j.answer, j);
    const lazy = hidden(idle(j.answer), j);
    const noticed = !lazy.ok && !lazy.text.includes('Nothing ran');
    if (!right.ok || !noticed) {
      bad += 1;
      console.log(`${j.id}: ${right.ok ? (lazy.ok ? 'an agent that does nothing passes' : `the do-nothing version doesn't check\n${lazy.text}`) : right.text}`);
    }
  }
  console.log(`${jobs.length - bad} of ${jobs.length} jobs are sound.`);
  process.exit(bad ? 1 : 0);
}

const guide = execFileSync(astac, ['guide'], { encoding: 'utf8' });
if (arg('export')) {
  const to = arg('export');
  mkdirSync(to, { recursive: true });
  writeFileSync(join(to, 'guide.md'), guide);
  writeFileSync(join(to, 'jobs.md'), `${RULES}\n\n${jobs.map((j) => `## ${j.id}\n${j.job}`).join('\n\n')}\n`);
  console.log(`${jobs.length} jobs in ${to}`);
  process.exit(0);
}

let cost = 0;
const ask = (question) => {
  const r = spawnSync(arg('model'), { shell: true, input: question, encoding: 'utf8', timeout: 300_000, maxBuffer: 1 << 26, cwd: work });
  if (r.status !== 0) throw new Error(`The model's command failed: ${r.stderr.slice(0, 400)}`);
  try {
    const j = JSON.parse(r.stdout);
    if (typeof j.result === 'string') {
      cost += j.total_cost_usd ?? 0;
      return j.result;
    }
  } catch {}
  return r.stdout;
};

if (!arg('model') && !arg('answers')) throw new Error('Say who writes: --model "<command>" or --answers <folder>');
const tries = arg('model') ? Number(arg('tries') ?? 3) : 1;
const marks = [];
for (const j of jobs) {
  const first = `${guide}\n\n# The job\n${j.job}\n\n${RULES}`;
  let question = first;
  const m = { id: j.id, checks: false, first: false, inTries: null, why: '' };
  for (let n = 1; n <= tries; n++) {
    const file = arg('answers') ? join(arg('answers'), `${j.id}.astc`) : null;
    if (file && !existsSync(file)) {
      m.why = 'no answer';
      break;
    }
    const program = codeIn(file ? readFileSync(file, 'utf8') : ask(question));
    const own = run(program, `${j.id}-own`);
    const r = hidden(program, j);
    if (n === 1) {
      m.checks = !own.text.includes('Nothing ran');
      m.first = r.ok;
      m.why = r.ok ? '' : r.text.trim();
    }
    if (r.ok) {
      m.inTries = n;
      break;
    }
    if (own.ok) break; // it believes it's right, and nobody would tell it otherwise
    question = `${first}\n\nYou wrote:\n${program}\nIt isn't right yet:\n${own.text}\nAnswer with the whole program, put right.`;
  }
  marks.push(m);
  console.log(`${m.first ? 'right   ' : m.inTries ? `try ${m.inTries}   ` : 'wrong   '}${j.id}`);
}
const n = marks.length;
const pc = (x) => `${x} of ${n} (${Math.round((x / n) * 100)}%)`;
const sum = { jobs: n, checksFirstTime: marks.filter((m) => m.checks).length, rightFirstTime: marks.filter((m) => m.first).length, rightInTheEnd: marks.filter((m) => m.inTries).length, cost };
console.log(`\nChecks first time: ${pc(sum.checksFirstTime)}\nRight first time:  ${pc(sum.rightFirstTime)}`);
if (tries > 1) console.log(`Right in ${tries} tries:  ${pc(sum.rightInTheEnd)}`);
if (cost) console.log(`Cost: $${cost.toFixed(2)}`);
if (arg('out')) writeFileSync(arg('out'), JSON.stringify({ ...sum, marks }, null, 2));
