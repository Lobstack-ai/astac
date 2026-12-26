// The shape of a Astac program after parsing.

use crate::diag::Span;

#[derive(Debug, Clone, PartialEq)]
pub enum TypeExpr {
    Named(String, Span),
    List(Box<TypeExpr>, Span),
}

impl TypeExpr {
    pub fn span(&self) -> Span {
        match self {
            TypeExpr::Named(_, s) | TypeExpr::List(_, s) => *s,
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
    pub ops: Vec<OpSig>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AgentDecl {
    pub name: String,
    pub uses: Vec<(String, Span)>,
    /// Most money this agent may send in one run, in cents.
    pub spend_limit: Option<(i64, Span)>,
    /// The only websites this agent may open or send to.
    pub sites: Vec<(String, Span)>,
    /// When LobstackOS starts it, in plain words: "every weekday at 8:00".
    pub runs: Option<(String, Span)>,
    pub fns: Vec<FnDecl>,
    pub span: Span,
}

#[derive(Debug, Clone, Default)]
pub struct Program {
    pub types: Vec<TypeDecl>,
    pub caps: Vec<CapDecl>,
    pub fns: Vec<FnDecl>,
    pub agents: Vec<AgentDecl>,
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
    Call { callee: Box<Expr>, bang: bool, args: Vec<Expr>, span: Span },
    Bin(BinOp, Box<Expr>, Box<Expr>, Span),
    Un(UnOp, Box<Expr>, Span),
    Range(Box<Expr>, Box<Expr>, Span),
    If { cond: Box<Expr>, then: Block, els: Option<Box<Expr>>, span: Span },
    Block(Block),
    /// `ask "question" { … } else { … }`: a person decides.
    Ask { question: Box<Expr>, then: Block, els: Option<Block>, span: Span },
    /// `web.read(…) else ""`: what to use when an action doesn't work out.
    Or { try_: Box<Expr>, other: Box<Expr>, span: Span },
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
            | Expr::Index(_, _, s) | Expr::Bin(_, _, _, s) | Expr::Un(_, _, s) | Expr::Range(_, _, s) => *s,
            Expr::Record { span, .. } | Expr::Call { span, .. } | Expr::If { span, .. } | Expr::Ask { span, .. } | Expr::Or { span, .. } => *span,
            Expr::Block(b) => b.span,
        }
    }
}

impl Stmt {
    pub fn span(&self) -> Span {
        match self {
            Stmt::Let { span, .. } | Stmt::Assign { span, .. } | Stmt::While { span, .. } | Stmt::For { span, .. } => *span,
            Stmt::Return(_, s) => *s,
            Stmt::Expr(e) => e.span(),
        }
    }
}
