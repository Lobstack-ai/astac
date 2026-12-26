use std::path::PathBuf;

use crate::interp::{Approver, Runtime, Status};
use crate::{load, parser, pick_agent};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("astac-test-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn errors(src: &str) -> String {
    match load("test.astac", src) {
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
    let l = load("test.astac", src).unwrap_or_else(|e| panic!("{}", e));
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
    assert_eq!(run(&example("hello.astac"), &d, vec![]).out, vec!["Hello, Dana. Astac is running."]);
    let r = run(&example("basics.astac"), &d, vec![]);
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
    let r = run(&example("ledger.astac"), &d, vec![true, false]);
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
    let r = run(&example("ledger.astac"), &d, vec![true, true, true]);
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
    let r = run(&example("inbox.astac"), &d, vec![false]);
    assert_eq!(r.out[0], "2 emails, 1 urgent");
    assert!(d.join("drafts/2026-12-20-priya@acme.com.txt").exists());
    assert!(!d.join("mail/sent").exists());
    std::fs::remove_dir_all(d.join("drafts")).unwrap();
    let r = run(&example("inbox.astac"), &d, vec![true]);
    assert_eq!(r.err, None);
    let sent = std::fs::read_to_string(d.join("mail/sent/001.txt")).unwrap();
    assert!(sent.starts_with("To: priya@acme.com\nSubject: Re: Urgent: agenda"));
}

#[test]
fn refused_programs() {
    let e = errors(&example("refused/no-ask.astac"));
    assert!(e.contains("Sending money can't be undone, so a person has to say yes first."), "{}", e);
    assert!(!e.contains("mark main"), "{}", e);
    let e = errors(&example("refused/not-given.astac"));
    assert!(e.contains("Ledger can't use mail. It was only given: files."), "{}", e);
    let e = errors(&example("refused/hidden-bang.astac"));
    assert!(e.contains("write files.delete!(…)"), "{}", e);
    let e = errors(&example("refused/sneaky-helper.astac"));
    assert!(e.contains("files.read uses files, but peek doesn't say so."), "{}", e);
    assert!(e.contains("Did you mean secret?"), "{}", e);
    assert!(e.contains("2 problems found. Nothing ran."), "{}", e);
}

#[test]
fn pass_it_on() {
    let d = temp("rent");
    let r = run(&example("pass-it-on.astac"), &d, vec![true]);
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
    assert!(e.contains("Astac calls this type Text."), "{}", e);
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

// ---- 0.2: the web, the calendar, code, models, when an agent runs, and `else` ----

#[test]
fn web_only_opens_listed_sites() {
    let ok = r#"agent Rates {
  uses web, files
  sites "ecb.europa.eu"
  runs "every weekday at 8:00"
  fn main() {
    let t = web.read("https://www.ecb.europa.eu/rates/usd") else "none"
    print(t)
    let u = web.read("https://ecb.europa.eu/missing") else "no page"
    print(u)
  }
}"#;
    let d = temp("web");
    std::fs::create_dir_all(d.join("web/www.ecb.europa.eu")).unwrap();
    std::fs::write(d.join("web/www.ecb.europa.eu/rates-usd.txt"), "1.17").unwrap();
    let r = run(ok, &d, vec![]);
    assert_eq!(r.err, None);
    assert_eq!(r.out, vec!["1.17", "no page"]);
    assert_eq!(r.receipts.len(), 1);

    assert!(errors("agent A {\n  uses web\n  fn main() { print(\"x\") }\n}").contains("doesn't say which websites"));
    assert!(errors("agent A {\n  uses web\n  sites \"a.com\"\n  fn main() { print(web.read(\"https://b.com/x\")) }\n}").contains("b.com isn't on A's list"));
    assert!(errors("agent A {\n  uses web\n  sites \"a.com\"\n  fn main() { print(web.read(\"http://a.com/x\")) }\n}").contains("isn't an address"));
    assert!(errors("agent A {\n  uses files\n  sites \"a.com\"\n  fn main() { print(\"x\") }\n}").contains("can't use the web"));
    assert!(errors("agent A {\n  uses web\n  sites \"a.com/x\"\n  fn main() { print(\"x\") }\n}").contains("isn't a website name"));
}

#[test]
fn an_address_made_while_running_is_checked_too() {
    // The checker can't see these, so the runtime has to. `else` must not hide it.
    for made in ["evil.com", "a.com.evil.com", "nota.com", "a.com@evil.com", "a.com:8080"] {
        let src = format!("agent A {{\n  uses web\n  sites \"a.com\"\n  fn main() {{\n    let h = \"{}\"\n    print(web.read(\"https://{{h}}/x\") else \"hidden\")\n  }}\n}}", made);
        let r = run(&src, &temp("made"), vec![]);
        assert!(r.err.is_some(), "{} was let through", made);
        assert!(r.out.is_empty());
    }
}

#[test]
fn web_paths_stay_in_the_folder() {
    let d = temp("dots");
    std::fs::write(d.join("secret.txt"), "secret").unwrap();
    let r = run("agent A {\n  uses web\n  sites \"a.com\"\n  fn main() {\n    let p = \"../../secret\"\n    print(web.read(\"https://a.com/{p}\") else \"none\")\n  }\n}", &d, vec![]);
    assert!(r.out.iter().all(|l| !l.contains("secret")));
}

#[test]
fn permanent_actions_in_the_new_ones_need_a_yes() {
    for call in ["web.send!(\"https://a.com/form\", \"hi\")", "calendar.invite!(\"p@x.com\", \"Lunch\", \"2026-12-28\", \"12:00\")", "calendar.remove!(\"Lunch\", \"2026-12-28\")", "code.push!(\"Fix\")"] {
        let bare = format!("agent A {{\n  uses web, calendar, code\n  sites \"a.com\"\n  fn main() {{\n    {}\n  }}\n}}", call);
        assert!(errors(&bare).contains("a person has to say yes first"), "{}", call);
        let asked = format!("agent A {{\n  uses web, calendar, code\n  sites \"a.com\"\n  fn main() {{\n    ask \"OK?\" {{ {} }}\n  }}\n}}", call);
        let r = run(&asked, &temp("no"), vec![false]);
        assert!(r.err.is_none() && r.receipts.iter().all(|(_, s)| *s == Status::Declined), "{}", call);
    }
}

#[test]
fn calendar_code_and_model() {
    let d = temp("cal");
    std::fs::create_dir_all(d.join("code")).unwrap();
    std::fs::write(d.join("code/npm-test.txt"), "failed\n2 tests failed").unwrap();
    std::fs::write(d.join("model.txt"), "Two tests need fixing.").unwrap();
    let src = r#"agent A {
  uses calendar, code, model
  fn main() {
    calendar.add("Lunch", "2026-12-28", "12:00")
    ask "Invite Priya?" { calendar.invite!("priya@x.com", "Review", "2026-12-28", "09:30") }
    for e in calendar.events("2026-12-28") { print("{e.time} {e.title}") }
    let r = code.run("npm test")
    if not r.ok { print(model.answer("What broke?", r.text) else "No model") }
  }
}"#;
    let r = run(src, &d, vec![true]);
    assert_eq!(r.err, None);
    assert_eq!(r.out[1..], ["09:30 Review", "12:00 Lunch", "Two tests need fixing."]);
}

#[test]
fn else_is_only_for_things_that_might_not_work() {
    assert!(errors("fn two() -> Int { 2 }\nfn main() { let x = two() else 3\n print(x) }").contains("might not work out"));
    assert!(errors("agent A {\n  uses files\n  fn main() { let x = files.read(\"a\") else 3\n print(x) }\n}").contains("the else gives Int"));
    assert!(errors("agent A {\n  uses pay\n  fn main() { ask \"?\" { pay.send!(\"a\", $1, \"b\") else print(\"x\") } }\n}").contains("might not work out"));
    let r = run("fn main() { let x = parse_money(\"abc\") else $5\n print(x) }", &temp("else"), vec![]);
    assert_eq!(r.out, vec!["$5.00"]);
}

#[test]
fn going_over_the_limit_is_not_something_else_can_hide() {
    let r = run("agent A {\n  uses files\n  fn main() { print(files.read(\"../x\") else \"hidden\") }\n}", &temp("esc"), vec![]);
    assert!(r.err.unwrap().contains("outside this program's folder"));
}

#[test]
fn runs_is_plain_words() {
    for ok in ["every hour", "every day at 7:30", "every weekday at 8:00", "every Friday at 16:00", "when mail arrives"] {
        run(&format!("agent A {{\n  uses clock\n  runs \"{}\"\n  fn main() {{ print(\"x\") }}\n}}", ok), &temp("runs"), vec![]);
    }
    assert!(errors("agent A {\n  uses clock\n  runs \"now and then\"\n  fn main() { print(\"x\") }\n}").contains("doesn't know when"));
}
