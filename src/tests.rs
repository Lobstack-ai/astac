use std::path::PathBuf;

use crate::interp::{Approver, Runtime, Status};
use crate::{load, parser, pick_agent};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lob-test-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn errors(src: &str) -> String {
    match load("test.lob", src) {
        Ok(_) => panic!("expected the checker to refuse this:\n{}", src),
        Err(e) => e,
    }
}

struct Ran {
    out: Vec<String>,
    receipts: Vec<(String, Status)>,
    err: Option<String>,
}

fn run(src: &str, folder: &PathBuf, answers: Vec<bool>) -> Ran {
    let l = load("test.lob", src).unwrap_or_else(|e| panic!("{}", e));
    let agent = pick_agent(&l.prog, None).unwrap();
    let mut rt = Runtime::new(&l.prog, agent, Approver::Answers(answers), folder.clone());
    rt.echo = false;
    rt.fixed_clock("2026-12-20", "09:41");
    let r = rt.run_main();
    Ran {
        out: rt.out.clone(),
        receipts: rt.receipts.iter().map(|r| (format!("{} {}", r.action, r.detail), r.status.clone())).collect(),
        err: r.err().map(|d| d.msg),
    }
}

fn example(name: &str) -> String {
    std::fs::read_to_string(format!("{}/examples/{}", env!("CARGO_MANIFEST_DIR"), name)).unwrap()
}

#[test]
fn hello_and_basics() {
    let d = temp("basics");
    assert_eq!(run(&example("hello.lob"), &d, vec![]).out, vec!["Hello, Dana. Lob is running."]);
    let r = run(&example("basics.lob"), &d, vec![]);
    assert_eq!(r.out[0], "3 items, $628.00 in all");
    assert_eq!(r.out[1], "Over $100: Cedar boards");
    assert_eq!(r.out[2], "Counted to 3");
    assert_eq!(r.out[5], "3 x $1.10 = $3.30");
    assert!(r.receipts.is_empty());
}

fn northwind(name: &str) -> PathBuf {
    let d = temp(name);
    std::fs::create_dir_all(d.join("invoices")).unwrap();
    std::fs::write(d.join("invoices/a-figma.txt"), "Figma\n$45.00\n").unwrap();
    std::fs::write(d.join("invoices/b-fly.txt"), "Fly.io\n$240.00\n").unwrap();
    std::fs::write(d.join("invoices/c-oakline.txt"), "Oakline Fencing\n$4,860.00\n").unwrap();
    d
}

#[test]
fn ledger_pays_only_what_was_approved() {
    let d = northwind("ledger-1");
    let r = run(&example("ledger.lob"), &d, vec![true, false]);
    // third invoice: no more answers, so the default is no
    assert_eq!(r.err, None);
    assert!(r.out.contains(&"Paid Figma".to_string()));
    assert!(r.out.contains(&"Left Fly.io for later".to_string()));
    assert!(r.out.contains(&"Left Oakline Fencing for later".to_string()));
    let pays = std::fs::read_to_string(d.join("payments.txt")).unwrap();
    assert_eq!(pays, "2026-12-20\tFigma\t$45.00\tInvoice a-figma.txt\n");
    assert!(r.receipts.contains(&("pay.send $45.00 to Figma".into(), Status::YouApproved)));
    assert!(r.receipts.contains(&("ask Pay Fly.io $240.00?".into(), Status::Declined)));
}

#[test]
fn spend_limit_holds_even_after_a_yes() {
    let d = northwind("ledger-2");
    let r = run(&example("ledger.lob"), &d, vec![true, true, true]);
    assert!(r.err.unwrap().contains("would go over this agent's limit of $500.00"));
    assert!(r.receipts.iter().any(|(t, s)| t.starts_with("pay.send $4,860.00") && *s == Status::Blocked));
    let pays = std::fs::read_to_string(d.join("payments.txt")).unwrap();
    assert_eq!(pays.lines().count(), 2);
}

#[test]
fn inbox_sends_only_after_yes() {
    let d = temp("inbox");
    std::fs::create_dir_all(d.join("mail/inbox")).unwrap();
    std::fs::write(d.join("mail/inbox/01.txt"), "From: priya@acme.com\nSubject: Urgent: agenda\n\nToday please.\n").unwrap();
    std::fs::write(d.join("mail/inbox/02.txt"), "From: news@x.com\nSubject: Weekly\n\nHello\n").unwrap();
    let r = run(&example("inbox.lob"), &d, vec![false]);
    assert_eq!(r.out[0], "2 emails, 1 urgent");
    assert!(d.join("drafts/2026-12-20-priya@acme.com.txt").exists());
    assert!(!d.join("mail/sent").exists());
    std::fs::remove_dir_all(d.join("drafts")).unwrap();
    let r = run(&example("inbox.lob"), &d, vec![true]);
    assert_eq!(r.err, None);
    let sent = std::fs::read_to_string(d.join("mail/sent/001.txt")).unwrap();
    assert!(sent.starts_with("To: priya@acme.com\nSubject: Re: Urgent: agenda"));
}

#[test]
fn refused_programs() {
    let e = errors(&example("refused/no-ask.lob"));
    assert!(e.contains("Sending money can't be undone, so a person has to say yes first."), "{}", e);
    assert!(!e.contains("mark main"), "{}", e);
    let e = errors(&example("refused/not-given.lob"));
    assert!(e.contains("Ledger can't use mail. It was only given: files."), "{}", e);
    let e = errors(&example("refused/hidden-bang.lob"));
    assert!(e.contains("write files.delete!(…)"), "{}", e);
    let e = errors(&example("refused/sneaky-helper.lob"));
    assert!(e.contains("files.read uses files, but peek doesn't say so."), "{}", e);
    assert!(e.contains("Did you mean secret?"), "{}", e);
    assert!(e.contains("2 problems found. Nothing ran."), "{}", e);
}

#[test]
fn pass_it_on() {
    let d = temp("rent");
    let r = run(&example("pass-it-on.lob"), &d, vec![true]);
    assert_eq!(r.err, None);
    assert!(r.receipts.contains(&("pay.send $1,800.00 to Landlord".into(), Status::YouApproved)));
    // a ! helper can't be called without ask
    let e = errors("agent A {\n  uses pay\n  fn go!() {\n    pay.send!(\"x\", $1, \"y\")\n  }\n  fn main() {\n    go!()\n  }\n}\n");
    assert!(e.contains("go does something that can't be undone"), "{}", e);
}

#[test]
fn main_cannot_skip_the_question() {
    let e = errors("agent A {\n  uses pay\n  fn main!() {\n    pay.send!(\"x\", $1, \"y\")\n  }\n}\n");
    assert!(e.contains("main can't be marked !"), "{}", e);
}

#[test]
fn uses_must_be_within_the_agent() {
    let e = errors("agent A {\n  uses files\n  fn main() uses files, mail {\n    print(\"hi\")\n  }\n}\n");
    assert!(e.contains("A can't use mail"), "{}", e);
    let e = errors("agent A {\n  uses wallet\n  fn main() {\n  }\n}\n");
    assert!(e.contains("There's no capability called wallet."), "{}", e);
}

#[test]
fn files_stay_inside_the_folder() {
    let d = temp("escape");
    let r = run("agent A {\n  uses files\n  fn main() {\n    print(files.read(\"../secret.txt\"))\n  }\n}\n", &d, vec![]);
    assert!(r.err.unwrap().contains("outside this program's folder"));
    let r = run("agent A {\n  uses files\n  fn main() {\n    print(files.read(\"/etc/passwd\"))\n  }\n}\n", &d, vec![]);
    assert!(r.err.unwrap().contains("outside this program's folder"));
}

#[test]
fn save_never_replaces() {
    let d = temp("save");
    let src = "agent A {\n  uses files\n  fn main() {\n    files.save(\"a.txt\", \"one\")\n    files.save(\"a.txt\", \"two\")\n  }\n}\n";
    let r = run(src, &d, vec![]);
    assert!(r.err.unwrap().contains("already exists"));
    assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(), "one");
}

#[test]
fn runtime_second_lock() {
    // Skip the checker on purpose: the runtime must still refuse.
    let src = "agent A {\n  uses pay\n  fn main() {\n    pay.send!(\"x\", $5, \"y\")\n  }\n}\n";
    let prog = parser::parse(src, 1).unwrap();
    let d = temp("lock");
    let mut rt = Runtime::new(&prog, Some(&prog.agents[0]), Approver::All(true), d.clone());
    rt.echo = false;
    let err = rt.run_main().unwrap_err();
    assert!(err.msg.contains("stopped because no one approved it"));
    assert_eq!(rt.receipts[0].status, Status::Blocked);
    assert!(!d.join("payments.txt").exists());
}

#[test]
fn types_and_syntax() {
    let e = errors("fn main() {\n  let x = 1 + \"a\"\n}\n");
    assert!(e.contains("Can't add Int and Text."), "{}", e);
    let e = errors("fn main() {\n  let x = $5 * $5\n}\n");
    assert!(e.contains("Money can be multiplied by an Int"), "{}", e);
    let e = errors("fn main() {\n  let x = 1\n  x = 2\n}\n");
    assert!(e.contains("x can't be changed, because it was made with let."), "{}", e);
    let e = errors("fn main() {\n  if 1 < 2 < 3 {\n  }\n}\n");
    assert!(e.contains("doesn't chain comparisons"), "{}", e);
    let e = errors("fn f() -> Int {\n  \"no\"\n}\nfn main() {\n}\n");
    assert!(e.contains("f should give back Int, but its last line gives Text."), "{}", e);
    let e = errors("type P {\n  name: String\n}\nfn main() {\n}\n");
    assert!(e.contains("Lob calls this type Text."), "{}", e);
    let e = errors("fn main() {\n  let xs = []\n}\n");
    assert!(e.contains("can't tell what goes in this empty list"), "{}", e);
    let e = errors("fn main() {\n  print(\"a\") print(\"b\")\n}\n");
    assert!(e.contains("Put each statement on its own line."), "{}", e);
}

#[test]
fn money_and_text() {
    let d = temp("money");
    let r = run("fn main() {\n  let a = $1,234.56\n  print(\"{a + $0.44} {[$1, $2.50].sum()} {$10 / 3} {-$2}\")\n  print(\"{parse_money(\" $4,860.00 \")}\")\n  print(\"{\"a,b\".split(\",\").join(\" & \")}\")\n}\n", &d, vec![]);
    assert_eq!(r.err, None);
    assert_eq!(r.out, vec!["$1,235.00 $3.50 $3.33 -$2.00", "$4,860.00", "a & b"]);
}
