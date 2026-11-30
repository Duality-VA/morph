//! A small Lua 5.4 lexer and scope resolver for the `Global_Scan_Test`.
//!
//! Test support only: it never runs Lua. It reads a source file and reports
//! the names that resolve to globals, the names assigned to globals, and the
//! banned `_G` / `_ENV` identifiers, each with its 1-based line.
//!
//! The lexer skips comments, short strings, long strings, and numbers, so
//! their contents never become names. The resolver tracks `local`, function
//! parameters, `for` variables, the implicit `self` of a `:` method, and
//! block scopes (`do`, `while`, `if`, `repeat`), including the body-local
//! visibility of a `repeat ... until` condition.

use std::collections::HashSet;

/// The result of scanning one source file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanReport {
    /// Global names read, with their 1-based line.
    pub reads: Vec<(String, usize)>,
    /// Global names assigned, with their 1-based line.
    pub writes: Vec<(String, usize)>,
    /// `_G` or `_ENV`, with its 1-based line.
    pub banned: Vec<(String, usize)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TokenKind {
    Name(String),
    Keyword(String),
    Symbol(String),
    Number,
    Str,
    Eof,
}

#[derive(Clone, Debug)]
struct Token {
    kind: TokenKind,
    line: usize,
}

const KEYWORDS: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in",
    "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

fn is_name_start(c: char) -> bool {
    c == '_' || c.is_ascii_alphabetic()
}

fn is_name_continue(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric()
}

struct Lexer<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    line: usize,
    tokens: Vec<Token>,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            chars: source.chars().peekable(),
            line: 1,
            tokens: Vec::new(),
        }
    }

    fn peek(&mut self) -> Option<char> {
        self.chars.peek().copied()
    }

    fn nth(&self, n: usize) -> Option<char> {
        let mut chars = self.chars.clone();
        for _ in 0..n {
            chars.next();
        }
        chars.next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.chars.next()?;
        if c == '\n' || (c == '\r' && self.chars.peek() != Some(&'\n')) {
            self.line += 1;
        }
        Some(c)
    }

    /// The `=` count of a long bracket at the current position, if one starts.
    fn long_bracket(&self) -> Option<usize> {
        if self.nth(0)? != '[' {
            return None;
        }
        let mut level = 0;
        let mut index = 1;
        loop {
            match self.nth(index)? {
                '=' => {
                    level += 1;
                    index += 1;
                }
                '[' => return Some(level),
                _ => return None,
            }
        }
    }

    fn skip_long_bracket(&mut self, level: usize) {
        self.bump(); // [
        for _ in 0..level {
            self.bump(); // =
        }
        self.bump(); // [
        while let Some(c) = self.bump() {
            if c != ']' {
                continue;
            }
            let mut closes = true;
            for _ in 0..level {
                if self.peek() == Some('=') {
                    self.bump();
                } else {
                    closes = false;
                    break;
                }
            }
            if closes && self.peek() == Some(']') {
                self.bump();
                return;
            }
        }
    }

    fn skip_short_string(&mut self, quote: char) {
        self.bump(); // opening quote
        while let Some(c) = self.bump() {
            if c == quote {
                return;
            }
            if c == '\\'
                && let Some(next) = self.bump()
                && next == '\r'
                && self.peek() == Some('\n')
            {
                self.bump();
            }
        }
    }

    fn read_name(&mut self) -> String {
        let mut name = String::new();
        while let Some(c) = self.peek() {
            if is_name_continue(c) {
                name.push(c);
                self.bump();
            } else {
                break;
            }
        }
        name
    }

    fn read_number(&mut self) {
        if self.peek() == Some('0') && matches!(self.nth(1), Some('x' | 'X')) {
            self.bump();
            self.bump();
            loop {
                match self.peek() {
                    Some(c) if c.is_ascii_hexdigit() || c == '.' => {
                        self.bump();
                    }
                    _ => break,
                }
            }
            if matches!(self.peek(), Some('p' | 'P')) {
                self.bump();
                if matches!(self.peek(), Some('+' | '-')) {
                    self.bump();
                }
                while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                    self.bump();
                }
            }
            return;
        }
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.bump();
        }
        if self.peek() == Some('.') && matches!(self.nth(1), Some(c) if c.is_ascii_digit()) {
            self.bump();
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.bump();
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            self.bump();
            if matches!(self.peek(), Some('+' | '-')) {
                self.bump();
            }
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.bump();
            }
        }
    }

    fn read_symbol(&mut self) -> String {
        let c = self.bump().expect("a symbol");
        match c {
            '.' => {
                if self.peek() == Some('.') {
                    self.bump();
                    if self.peek() == Some('.') {
                        self.bump();
                        "...".to_owned()
                    } else {
                        "..".to_owned()
                    }
                } else {
                    ".".to_owned()
                }
            }
            '=' => {
                if self.peek() == Some('=') {
                    self.bump();
                    "==".to_owned()
                } else {
                    "=".to_owned()
                }
            }
            '~' => {
                if self.peek() == Some('=') {
                    self.bump();
                    "~=".to_owned()
                } else {
                    "~".to_owned()
                }
            }
            '<' => {
                if self.peek() == Some('=') {
                    self.bump();
                    "<=".to_owned()
                } else if self.peek() == Some('<') {
                    self.bump();
                    "<<".to_owned()
                } else {
                    "<".to_owned()
                }
            }
            '>' => {
                if self.peek() == Some('=') {
                    self.bump();
                    ">=".to_owned()
                } else if self.peek() == Some('>') {
                    self.bump();
                    ">>".to_owned()
                } else {
                    ">".to_owned()
                }
            }
            '/' => {
                if self.peek() == Some('/') {
                    self.bump();
                    "//".to_owned()
                } else {
                    "/".to_owned()
                }
            }
            ':' => {
                if self.peek() == Some(':') {
                    self.bump();
                    "::".to_owned()
                } else {
                    ":".to_owned()
                }
            }
            other => other.to_string(),
        }
    }

    fn run(mut self) -> Vec<Token> {
        loop {
            while matches!(self.peek(), Some(c) if c.is_whitespace()) {
                self.bump();
            }
            let Some(c) = self.peek() else {
                break;
            };
            let line = self.line;
            if c == '-' && self.nth(1) == Some('-') {
                self.bump();
                self.bump();
                if let Some(level) = self.long_bracket() {
                    self.skip_long_bracket(level);
                } else {
                    while matches!(self.peek(), Some(c) if c != '\n' && c != '\r') {
                        self.bump();
                    }
                }
                continue;
            }
            if let Some(level) = self.long_bracket() {
                self.skip_long_bracket(level);
                self.tokens.push(Token {
                    kind: TokenKind::Str,
                    line,
                });
                continue;
            }
            if c == '\'' || c == '"' {
                self.skip_short_string(c);
                self.tokens.push(Token {
                    kind: TokenKind::Str,
                    line,
                });
                continue;
            }
            if c.is_ascii_digit()
                || (c == '.' && matches!(self.nth(1), Some(d) if d.is_ascii_digit()))
            {
                self.read_number();
                self.tokens.push(Token {
                    kind: TokenKind::Number,
                    line,
                });
                continue;
            }
            if is_name_start(c) {
                let name = self.read_name();
                let kind = if KEYWORDS.contains(&name.as_str()) {
                    TokenKind::Keyword(name)
                } else {
                    TokenKind::Name(name)
                };
                self.tokens.push(Token { kind, line });
                continue;
            }
            let symbol = self.read_symbol();
            self.tokens.push(Token {
                kind: TokenKind::Symbol(symbol),
                line,
            });
        }
        self.tokens.push(Token {
            kind: TokenKind::Eof,
            line: self.line,
        });
        self.tokens
    }
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    scopes: Vec<HashSet<String>>,
    report: ScanReport,
}

impl<'a> Parser<'a> {
    fn new(tokens: &'a [Token]) -> Self {
        Self {
            tokens,
            pos: 0,
            scopes: vec![HashSet::new()],
            report: ScanReport::default(),
        }
    }

    fn peek(&self) -> &TokenKind {
        &self.tokens[self.pos].kind
    }

    fn line(&self) -> usize {
        self.tokens[self.pos].line
    }

    fn advance(&mut self) {
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
    }

    fn at_eof(&self) -> bool {
        matches!(self.peek(), TokenKind::Eof)
    }

    fn at_keyword(&self, keyword: &str) -> bool {
        matches!(self.peek(), TokenKind::Keyword(k) if k == keyword)
    }

    fn at_symbol(&self, symbol: &str) -> bool {
        matches!(self.peek(), TokenKind::Symbol(s) if s == symbol)
    }

    fn eat_keyword(&mut self, keyword: &str) -> bool {
        if self.at_keyword(keyword) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn eat_symbol(&mut self, symbol: &str) -> bool {
        if self.at_symbol(symbol) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect_symbol(&mut self, symbol: &str) {
        if !self.eat_symbol(symbol) {
            self.advance();
        }
    }

    fn expect_keyword(&mut self, keyword: &str) {
        if !self.eat_keyword(keyword) {
            self.advance();
        }
    }

    fn expect_name(&mut self) -> String {
        if let TokenKind::Name(name) = self.peek().clone() {
            self.advance();
            name
        } else {
            self.advance();
            String::new()
        }
    }

    fn is_local(&self, name: &str) -> bool {
        self.scopes.iter().any(|scope| scope.contains(name))
    }

    fn declare(&mut self, name: String) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name);
        }
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashSet::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn note_banned(&mut self, name: &str, line: usize) {
        if name == "_G" || name == "_ENV" {
            self.report.banned.push((name.to_owned(), line));
        }
    }

    fn parse_block(&mut self, stops: &[&str]) {
        while !self.at_eof() && !stops.iter().any(|stop| self.at_keyword(stop)) {
            let before = self.pos;
            self.parse_stat();
            if self.pos == before {
                self.advance();
            }
        }
    }

    fn parse_stat(&mut self) {
        if self.eat_symbol(";") {
            return;
        }
        if self.eat_keyword("local") {
            self.parse_local();
            return;
        }
        if self.eat_keyword("function") {
            self.parse_function();
            return;
        }
        if self.eat_keyword("do") {
            self.push_scope();
            self.parse_block(&["end"]);
            self.pop_scope();
            self.expect_keyword("end");
            return;
        }
        if self.eat_keyword("while") {
            self.parse_expr();
            self.expect_keyword("do");
            self.push_scope();
            self.parse_block(&["end"]);
            self.pop_scope();
            self.expect_keyword("end");
            return;
        }
        if self.eat_keyword("repeat") {
            self.push_scope();
            self.parse_block(&["until"]);
            self.expect_keyword("until");
            self.parse_expr();
            self.pop_scope();
            return;
        }
        if self.eat_keyword("if") {
            self.parse_if();
            return;
        }
        if self.eat_keyword("for") {
            self.parse_for();
            return;
        }
        if self.eat_keyword("return") {
            if !self.at_eof()
                && !self.at_symbol(";")
                && !["end", "else", "elseif", "until"]
                    .iter()
                    .any(|stop| self.at_keyword(stop))
            {
                self.parse_expr_list();
            }
            return;
        }
        if self.eat_keyword("break") {
            return;
        }
        if self.eat_keyword("goto") {
            self.expect_name();
            return;
        }
        if self.eat_symbol("::") {
            self.expect_name();
            self.expect_symbol("::");
            return;
        }
        self.parse_assignment_or_call();
    }

    fn parse_local(&mut self) {
        if self.eat_keyword("function") {
            let line = self.line();
            let name = self.expect_name();
            self.note_banned(&name, line);
            self.declare(name);
            self.parse_funcbody(false);
            return;
        }
        let mut names = Vec::new();
        loop {
            let line = self.line();
            let name = self.expect_name();
            self.note_banned(&name, line);
            names.push(name);
            self.skip_attributes();
            if !self.eat_symbol(",") {
                break;
            }
        }
        if self.eat_symbol("=") {
            self.parse_expr_list();
        }
        for name in names {
            self.declare(name);
        }
    }

    fn skip_attributes(&mut self) {
        if self.eat_symbol("<") {
            self.expect_name();
            self.expect_symbol(">");
        }
    }

    fn parse_function(&mut self) {
        let line = self.line();
        let name = self.expect_name();
        self.note_banned(&name, line);
        if self.at_symbol(".") || self.at_symbol(":") {
            if !self.is_local(&name) {
                self.report.reads.push((name, line));
            }
        } else if !self.is_local(&name) {
            self.report.writes.push((name, line));
        }
        while self.eat_symbol(".") {
            let field_line = self.line();
            let field = self.expect_name();
            self.note_banned(&field, field_line);
        }
        let implicit_self = if self.eat_symbol(":") {
            let field_line = self.line();
            let field = self.expect_name();
            self.note_banned(&field, field_line);
            true
        } else {
            false
        };
        self.parse_funcbody(implicit_self);
    }

    fn parse_funcbody(&mut self, implicit_self: bool) {
        self.expect_symbol("(");
        self.push_scope();
        if implicit_self {
            self.declare("self".to_owned());
        }
        if !self.at_symbol(")") {
            loop {
                if self.eat_symbol("...") {
                    // `...` is not a name.
                } else {
                    let line = self.line();
                    let name = self.expect_name();
                    self.note_banned(&name, line);
                    self.declare(name);
                }
                if !self.eat_symbol(",") {
                    break;
                }
            }
        }
        self.expect_symbol(")");
        self.parse_block(&["end"]);
        self.expect_keyword("end");
        self.pop_scope();
    }

    fn parse_if(&mut self) {
        self.parse_expr();
        self.expect_keyword("then");
        self.push_scope();
        self.parse_block(&["elseif", "else", "end"]);
        self.pop_scope();
        while self.eat_keyword("elseif") {
            self.parse_expr();
            self.expect_keyword("then");
            self.push_scope();
            self.parse_block(&["elseif", "else", "end"]);
            self.pop_scope();
        }
        if self.eat_keyword("else") {
            self.push_scope();
            self.parse_block(&["end"]);
            self.pop_scope();
        }
        self.expect_keyword("end");
    }

    fn parse_for(&mut self) {
        let first = self.expect_name();
        if self.eat_symbol("=") {
            self.parse_expr();
            self.expect_symbol(",");
            self.parse_expr();
            if self.eat_symbol(",") {
                self.parse_expr();
            }
            self.expect_keyword("do");
            self.push_scope();
            self.declare(first);
            self.parse_block(&["end"]);
            self.pop_scope();
            self.expect_keyword("end");
        } else {
            let mut names = vec![first];
            while self.eat_symbol(",") {
                names.push(self.expect_name());
            }
            self.expect_keyword("in");
            self.parse_expr_list();
            self.expect_keyword("do");
            self.push_scope();
            for name in names {
                self.declare(name);
            }
            self.parse_block(&["end"]);
            self.pop_scope();
            self.expect_keyword("end");
        }
    }

    fn parse_assignment_or_call(&mut self) {
        if matches!(self.peek(), TokenKind::Name(_)) {
            let mut index = self.pos;
            let mut targets = Vec::new();
            while let Some(TokenKind::Name(name)) = self.tokens.get(index).map(|token| &token.kind)
            {
                let line = self.tokens[index].line;
                let name = name.clone();
                index += 1;
                let mut simple = true;
                loop {
                    match self.tokens.get(index).map(|token| &token.kind) {
                        Some(TokenKind::Symbol(symbol)) if symbol == "." || symbol == ":" => {
                            simple = false;
                            index += 2;
                        }
                        Some(TokenKind::Symbol(symbol)) if symbol == "[" => {
                            simple = false;
                            let mut depth = 1;
                            index += 1;
                            while index < self.tokens.len() && depth > 0 {
                                match &self.tokens[index].kind {
                                    TokenKind::Symbol(inner) if inner == "[" => depth += 1,
                                    TokenKind::Symbol(inner) if inner == "]" => depth -= 1,
                                    _ => {}
                                }
                                index += 1;
                            }
                        }
                        _ => break,
                    }
                }
                targets.push((name, line, simple));
                if matches!(
                    self.tokens.get(index).map(|token| &token.kind),
                    Some(TokenKind::Symbol(symbol)) if symbol == ","
                ) {
                    index += 1;
                } else {
                    break;
                }
            }
            if matches!(
                self.tokens.get(index).map(|token| &token.kind),
                Some(TokenKind::Symbol(symbol)) if symbol == "="
            ) {
                for (name, line, simple) in targets {
                    self.note_banned(&name, line);
                    if simple {
                        if !self.is_local(&name) {
                            self.report.writes.push((name, line));
                        }
                    } else if !self.is_local(&name) {
                        self.report.reads.push((name, line));
                    }
                }
                self.pos = index + 1;
                self.parse_expr_list();
                return;
            }
        }
        self.parse_expr();
    }

    fn parse_expr_list(&mut self) {
        self.parse_expr();
        while self.eat_symbol(",") {
            self.parse_expr();
        }
    }

    fn parse_expr(&mut self) {
        self.parse_unary();
        while self.at_binary() {
            self.advance();
            self.parse_unary();
        }
    }

    fn parse_unary(&mut self) {
        if self.at_symbol("-")
            || self.at_symbol("#")
            || self.at_symbol("~")
            || self.at_keyword("not")
        {
            self.advance();
            self.parse_unary();
        } else {
            self.parse_primary();
        }
    }

    fn parse_primary(&mut self) {
        match self.peek().clone() {
            TokenKind::Name(name) => {
                let line = self.line();
                self.advance();
                self.note_banned(&name, line);
                if !self.is_local(&name) {
                    self.report.reads.push((name, line));
                }
                self.parse_suffix();
            }
            TokenKind::Symbol(symbol) if symbol == "(" => {
                self.advance();
                self.parse_expr();
                self.expect_symbol(")");
                self.parse_suffix();
            }
            TokenKind::Symbol(symbol) if symbol == "{" => self.parse_table(),
            TokenKind::Keyword(keyword) if keyword == "function" => {
                self.advance();
                self.parse_funcbody(false);
            }
            _ => self.advance(),
        }
    }

    fn parse_suffix(&mut self) {
        loop {
            if self.eat_symbol(".") {
                self.expect_name();
            } else if self.eat_symbol(":") {
                self.expect_name();
                self.parse_args();
            } else if self.eat_symbol("[") {
                self.parse_expr();
                self.expect_symbol("]");
            } else if self.at_symbol("(")
                || self.at_symbol("{")
                || matches!(self.peek(), TokenKind::Str)
            {
                self.parse_args();
            } else {
                break;
            }
        }
    }

    fn parse_args(&mut self) {
        if self.eat_symbol("(") {
            if !self.at_symbol(")") {
                self.parse_expr_list();
            }
            self.expect_symbol(")");
        } else if self.at_symbol("{") {
            self.parse_table();
        } else if matches!(self.peek(), TokenKind::Str) {
            self.advance();
        }
    }

    fn parse_table(&mut self) {
        self.expect_symbol("{");
        while !self.at_eof() && !self.at_symbol("}") {
            let field_name = matches!(self.peek(), TokenKind::Name(_))
                && matches!(
                    self.tokens.get(self.pos + 1).map(|token| &token.kind),
                    Some(TokenKind::Symbol(symbol)) if symbol == "="
                );
            if self.eat_symbol("[") {
                self.parse_expr();
                self.expect_symbol("]");
                self.expect_symbol("=");
                self.parse_expr();
            } else if field_name {
                let field_line = self.line();
                let field = self.expect_name();
                self.note_banned(&field, field_line);
                self.expect_symbol("=");
                self.parse_expr();
            } else {
                self.parse_expr();
            }
            if !self.eat_symbol(",") && !self.eat_symbol(";") {
                break;
            }
        }
        self.expect_symbol("}");
    }

    fn at_binary(&self) -> bool {
        match self.peek() {
            TokenKind::Symbol(symbol) => matches!(
                symbol.as_str(),
                "+" | "-"
                    | "*"
                    | "/"
                    | "//"
                    | "%"
                    | "^"
                    | ".."
                    | "<"
                    | ">"
                    | "<="
                    | ">="
                    | "=="
                    | "~="
                    | "&"
                    | "|"
                    | "~"
                    | "<<"
                    | ">>"
            ),
            TokenKind::Keyword(keyword) => keyword == "and" || keyword == "or",
            _ => false,
        }
    }
}

/// Scans one Lua source and returns the globals it reads and writes.
pub fn scan(source: &str) -> ScanReport {
    let tokens = Lexer::new(source).run();
    let mut parser = Parser::new(&tokens);
    parser.parse_block(&[]);
    parser.report
}
