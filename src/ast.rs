// The shape of an Astac program after parsing.

use std::cell::Cell;

use crate::diag::Span;

/// What an empty list adds up to. The checker knows the type; an empty list doesn't.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Zero {
    #[default]
    Int,
    Float,
    Money,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TypeExpr {
    Named(String, Span),
    List(Box<TypeExpr>, Span),
    Map(Box<TypeExpr>, Box<TypeExpr>, Span),
}

impl TypeExpr {
    pub fn span(&self) -> Span {
        match self {
            TypeExpr::Named(_, s) | TypeExpr::List(_, s) | TypeExpr::Map(_, _, s) => *s,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub ty: TypeExpr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct FnDecl {
    pub name: String,
    /// Ends in `!`: does something that can't be undone, so callers must ask.
    pub irreversible: bool,
    pub params: Vec<Param>,
    pub ret: Option<TypeExpr>,
    /// None means "not written": inside an agent that inherits the agent's list.
    pub uses: Option<Vec<(String, Span)>>,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct TypeDecl {
    pub name: String,
    pub fields: Vec<Param>,
    pub span: Span,
}

/// `enum Kind { Invoice(Money), Question }`: a value that is exactly one of these.
#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub name: String,
    pub variants: Vec<(String, Vec<TypeExpr>, Span)>,
    pub span: Span,
}

/// `test "pays only what was approved" { … }`: runs on made-up files, never the real ones.
#[derive(Debug, Clone)]
pub struct TestDecl {
    pub name: String,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct OpSig {
    pub name: String,
    pub irreversible: bool,
    pub params: Vec<Param>,
    pub ret: Option<TypeExpr>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct CapDecl {
    pub name: String,
    /// A connected app, declared by the program. Otherwise one LobstackOS provides.
    pub app: bool,
    pub ops: Vec<OpSig>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AgentDecl {
    pub name: String,
    pub uses: Vec<(String, Span)>,
    /// Most money this agent may send in one run, in cents.
    pub spend_limit: Option<(i64, Span)>,
    /// Most questions this agent may put to a model in one run.
    pub model_limit: Option<(i64, Span)>,
    /// Most times this agent may stop and ask a person in one run.
    pub ask_limit: Option<(i64, Span)>,
    /// Agents it can hand work to. None of them can touch more than it can.
    pub team: Vec<(String, Span)>,
    /// What it may give to agents it builds. It can never go past this.
    pub builds: Vec<(String, Span)>,
    /// The only websites this agent may open or send to.
    pub sites: Vec<(String, Span)>,
    /// `sites "wttr.in" with "cities.txt"`: what an address on that website may carry without asking.
    pub carries: Vec<(Carry, Span)>,
    /// The agents outside this program it may hand a job to, by their names in Lobstack.
    pub helpers: Vec<(String, Span)>,
    /// When LobstackOS starts it, in plain words: "every weekday at 8:00".
    pub runs: Option<(String, Span)>,
    pub fns: Vec<FnDecl>,
    pub span: Span,
}

/// Something it reads that may go into the addresses it opens on one website.
#[derive(Debug, Clone, PartialEq)]
pub struct Carry {
    pub site: String,
    /// A capability or an app, "files" for one file or folder, or "start" for what starts it.
    pub cap: String,
    /// Which file or folder.
    pub path: String,
}

#[derive(Debug, Clone, Default)]
pub struct Program {
    /// `package "dates@1.0.0"`: this file is one. See packages.rs.
    pub package: Option<(String, Span)>,
    pub imports: Vec<Import>,
    /// Once it's put together: every package in it, and what each one may touch.
    pub packages: Vec<(String, Vec<String>)>,
    pub types: Vec<TypeDecl>,
    pub enums: Vec<EnumDecl>,
    pub caps: Vec<CapDecl>,
    pub fns: Vec<FnDecl>,
    pub agents: Vec<AgentDecl>,
    pub tests: Vec<TestDecl>,
    pub rules: Vec<RuleDecl>,
}

/// `import "invoices@1.2.0" only total uses files`
#[derive(Debug, Clone)]
pub struct Import {
    pub path: String,
    pub at: Span,
    /// The only names it takes. None is all of them.
    pub only: Option<Vec<(String, Span)>>,
    /// What a package may touch.
    pub uses: Vec<(String, Span)>,
    /// The whole line.
    pub span: Span,
}

/// `rule "…" { on mail.send(to)  refuse when … }`: only in a workspace's rules. See rules.rs.
#[derive(Debug, Clone)]
pub struct RuleDecl {
    pub name: String,
    pub name_span: Span,
    /// About a connected app, not something LobstackOS provides.
    pub app: bool,
    pub cap: String,
    /// One action, or all of them.
    pub op: Option<String>,
    /// What the rule calls the things the action takes.
    pub with: Vec<(String, Span)>,
    pub lines: Vec<RuleLine>,
    pub on: Span,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct RuleLine {
    /// `refuse`, or `ask`.
    pub refuse: bool,
    /// None is `always`.
    pub when: Option<Expr>,
    /// Where the condition's own words are.
    pub words: (usize, usize),
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Let { name: String, mutable: bool, ty: Option<TypeExpr>, value: Expr, span: Span },
    Assign { target: Expr, op: AssignOp, value: Expr, span: Span },
    Return(Option<Expr>, Span),
    While { cond: Expr, body: Block, span: Span },
    For { var: String, iter: Expr, body: Block, span: Span },
    Break(Span),
    Continue(Span),
    /// `expect a == b`, only in tests.
    Expect(Expr, Span),
    /// `expect stop "over the limit" { … }`: the block has to be stopped, for that reason.
    ExpectStop { words: Expr, body: Block, span: Span },
    Expr(Expr),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AssignOp {
    Set,
    Add,
    Sub,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BinOp {
    Add, Sub, Mul, Div, Rem,
    Eq, Ne, Lt, Le, Gt, Ge,
    And, Or,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Debug, Clone)]
pub enum Expr {
    Int(i64, Span),
    Float(f64, Span),
    Money(i64, Span),
    Bool(bool, Span),
    Text(Vec<TextSeg>, Span),
    List(Vec<Expr>, Span),
    Ident(String, Span),
    Record { name: String, fields: Vec<(String, Expr, Span)>, span: Span },
    Field(Box<Expr>, String, Span),
    Index(Box<Expr>, Box<Expr>, Span),
    /// A call: `f(x)`, `list.push(x)` or `mail.send!(…)`.
    Call { callee: Box<Expr>, bang: bool, args: Vec<Expr>, span: Span, empty: Cell<Zero> },
    Bin(BinOp, Box<Expr>, Box<Expr>, Span),
    Un(UnOp, Box<Expr>, Span),
    Range(Box<Expr>, Box<Expr>, Span),
    If { cond: Box<Expr>, then: Block, els: Option<Box<Expr>>, span: Span },
    Block(Block),
    /// `ask "question" { … } else why { … }`: a person decides. With `each`, one question for every
    /// item of a list, all on one card: `ask each inv in invoices "Pay {inv.vendor}?" { … }`.
    Ask { each: Option<(String, Box<Expr>)>, question: Box<Expr>, then: Block, els: Option<Block>, why: Option<String>, span: Span },
    /// `web.read(…) else ""`: what to use when an action doesn't work out.
    Or { try_: Box<Expr>, other: Box<Expr>, span: Span },
    /// `match kind { Invoice(amount) { … } else { … } }`
    Match { subject: Box<Expr>, arms: Vec<Arm>, els: Option<Block>, span: Span },
    /// `Map[Text, Money]`: a new, empty map.
    NewMap(TypeExpr, TypeExpr, Span),
}

#[derive(Debug, Clone)]
pub struct Arm {
    pub pat: Pat,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum Pat {
    /// A variant's name, and a name for each value it carries.
    Variant(String, Vec<String>),
    /// A plain value: text, a number, an amount, true or false.
    Is(Expr),
}

#[derive(Debug, Clone)]
pub enum TextSeg {
    Lit(String),
    Expr(Expr),
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::Int(_, s) | Expr::Float(_, s) | Expr::Money(_, s) | Expr::Bool(_, s)
            | Expr::Text(_, s) | Expr::List(_, s) | Expr::Ident(_, s) | Expr::Field(_, _, s)
            | Expr::Index(_, _, s) | Expr::Bin(_, _, _, s) | Expr::Un(_, _, s) | Expr::Range(_, _, s) | Expr::NewMap(_, _, s) => *s,
            Expr::Record { span, .. } | Expr::Call { span, .. } | Expr::If { span, .. } | Expr::Ask { span, .. } | Expr::Or { span, .. } | Expr::Match { span, .. } => *span,
            Expr::Block(b) => b.span,
        }
    }
}

impl Stmt {
    pub fn span(&self) -> Span {
        match self {
            Stmt::Let { span, .. } | Stmt::Assign { span, .. } | Stmt::While { span, .. } | Stmt::For { span, .. } | Stmt::ExpectStop { span, .. } => *span,
            Stmt::Return(_, s) | Stmt::Break(s) | Stmt::Continue(s) | Stmt::Expect(_, s) => *s,
            Stmt::Expr(e) => e.span(),
        }
    }
}
