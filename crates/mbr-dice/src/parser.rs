//! A hand-written tokenizer and recursive-descent parser. `docs/guides/dice.md` has the grammar.

use crate::ast::{Amount, BinOp, Condition, DiceTerm, ExplodeKind, Expr, MathFn, Modifier, Sides};
use crate::error::FormulaError;
use crate::keywords::{self, Keyword};
use crate::{Dialect, ParseOptions};

/// The longest formula, in bytes. It also bounds how deep a chain such as `1+1+1...` can get.
pub const MAX_FORMULA_LEN: usize = 1_000;

/// How deep parentheses, functions, pools and minus signs may nest.
pub const MAX_NESTING: usize = 64;

/// The most faces a die written as `d{...}` may list. Every die in a result carries its list.
pub const MAX_LISTED_FACES: usize = 100;

/// The longest label, in bytes. Every die in a result carries its label.
pub const MAX_LABEL_LEN: usize = 64;

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    LParen,
    RParen,
    LBrace,
    RBrace,
    Comma,
    Eq,
    Gt,
    Lt,
    Percent,
    /// `!`, `!p` or `!!`.
    Bang(ExplodeKind),
    /// `[fire]`, without the brackets or the spaces around the text.
    Label(String),
    Eof,
}

/// Parses all of `source`; anything left over is an error.
pub(crate) fn parse(source: &str, options: ParseOptions) -> Result<Expr, FormulaError> {
    check_length(source, options)?;
    let tokens = tokenize(source)?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
        options,
        amount_at: None,
    };
    let expr = parser.parse_expr()?;
    match parser.peek() {
        Token::Eof if depth(&expr) > options.limits.max_depth => Err(parser.too_deep()),
        Token::Eof => Ok(expr),
        _ => Err(parser.err("unexpected trailing input")),
    }
}

fn check_length(source: &str, options: ParseOptions) -> Result<(), FormulaError> {
    let max = options.limits.max_len;
    let (over, unit) = match options.dialect {
        Dialect::Standard => ((source.len() > max).then_some(max), "bytes"),
        Dialect::ThunderForge => (
            source.char_indices().nth(max).map(|(at, _)| at),
            "characters",
        ),
    };
    over.map_or(Ok(()), |position| {
        Err(FormulaError::ParseError {
            message: format!("a formula may be at most {max} {unit} long"),
            position,
        })
    })
}

/// How deep the tree is; a number or a placeholder is 1. A chain of operators leans left, so
/// this keeps its own stack.
fn depth(root: &Expr) -> usize {
    let mut deepest = 0;
    let mut stack = vec![(root, 1)];
    while let Some((expr, at)) = stack.pop() {
        deepest = deepest.max(at);
        match expr {
            Expr::Number(_) | Expr::Placeholder(_) | Expr::Labelled(..) => {}
            Expr::Neg(inner) | Expr::MathFn(_, inner) => stack.push((inner, at + 1)),
            Expr::BinOp(lhs, _, rhs) => stack.extend([(&**lhs, at + 1), (&**rhs, at + 1)]),
            Expr::Dice(term) => {
                stack.push((&term.count, at + 1));
                if let Sides::Numeric(sides) = &term.sides {
                    stack.push((sides, at + 1));
                }
            }
            Expr::Pool(items, _) => stack.extend(items.iter().map(|item| (item, at + 1))),
        }
    }
    deepest
}

fn tokenize(source: &str) -> Result<Vec<(Token, usize)>, FormulaError> {
    let mut tokens = Vec::new();
    let chars: Vec<(usize, char)> = source.char_indices().collect();
    let mut i = 0usize;
    let len = source.len();
    while i < chars.len() {
        let (pos, c) = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || c == '.' {
            let mut seen_dot = false;
            while i < chars.len() {
                let ch = chars[i].1;
                if ch.is_ascii_digit() {
                    i += 1;
                } else if ch == '.' && !seen_dot {
                    seen_dot = true;
                    i += 1;
                } else {
                    break;
                }
            }
            let end_byte = if i < chars.len() { chars[i].0 } else { len };
            let text = &source[pos..end_byte];
            let value: f64 = text.parse().map_err(|_| FormulaError::ParseError {
                message: format!("invalid number \"{text}\""),
                position: pos,
            })?;
            // Enough digits overflow to infinity.
            if !value.is_finite() {
                return Err(too_large(pos));
            }
            tokens.push((Token::Number(value), pos));
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start_byte = pos;
            while i < chars.len() {
                let ch = chars[i].1;
                // A digit ends a word: `4d6kh3` is `4`, `d`, `6`, `kh`, `3`.
                if ch.is_ascii_alphabetic() || ch == '_' {
                    i += 1;
                } else {
                    break;
                }
            }
            let end_byte = if i < chars.len() { chars[i].0 } else { len };
            tokens.push((Token::Ident(source[start_byte..end_byte].to_string()), pos));
        } else if c == '[' {
            let rest = &source[pos + 1..];
            let text = rest.split(']').next().unwrap_or_default();
            if text.len() == rest.len() {
                return Err(FormulaError::ParseError {
                    message: "a label needs a closing ']'".to_string(),
                    position: pos,
                });
            }
            tokens.push((Token::Label(check_label(text, pos)?), pos));
            i += text.chars().count() + 2;
        } else {
            i += 1;
            let tok = match c {
                '+' => Token::Plus,
                '-' => Token::Minus,
                '*' => Token::Star,
                '/' => Token::Slash,
                '(' => Token::LParen,
                ')' => Token::RParen,
                '{' => Token::LBrace,
                '}' => Token::RBrace,
                ',' => Token::Comma,
                '=' => Token::Eq,
                '>' => Token::Gt,
                '<' => Token::Lt,
                '%' => Token::Percent,
                '!' => {
                    // The whole spelling is one token, so a space inside it isn't read past.
                    let kind = match chars.get(i) {
                        Some((_, '!')) => ExplodeKind::Compounding,
                        Some((_, 'p' | 'P')) => ExplodeKind::Penetrating,
                        _ => ExplodeKind::Plain,
                    };
                    if kind != ExplodeKind::Plain {
                        i += 1;
                    }
                    Token::Bang(kind)
                }
                other => {
                    return Err(FormulaError::ParseError {
                        message: format!("unexpected character '{other}'"),
                        position: pos,
                    });
                }
            };
            tokens.push((tok, pos));
        }
    }
    tokens.push((Token::Eof, len));
    Ok(tokens)
}

fn check_label(text: &str, position: usize) -> Result<String, FormulaError> {
    let label = text.trim();
    let message = if label.is_empty() {
        "a label can't be empty".to_string()
    } else if label.len() > MAX_LABEL_LEN {
        format!("a label may be at most {MAX_LABEL_LEN} bytes long")
    } else if label.contains(|c: char| c == '[' || c.is_control()) {
        "a label can't hold square brackets or control characters".to_string()
    } else {
        return Ok(label.to_string());
    };
    Err(FormulaError::ParseError { message, position })
}

/// What to do with a number that should be whole.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fraction {
    Refuse,
    Cut,
}

struct Parser {
    tokens: Vec<(Token, usize)>,
    pos: usize,
    depth: usize,
    options: ParseOptions,
    /// Where a modifier's number in parentheses opened, while inside one. Nothing rolls there.
    amount_at: Option<usize>,
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos].0
    }

    fn peek_pos(&self) -> usize {
        self.tokens[self.pos].1
    }

    fn advance(&mut self) -> Token {
        let tok = self.tokens[self.pos].0.clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn err(&self, message: impl Into<String>) -> FormulaError {
        FormulaError::ParseError {
            message: message.into(),
            position: self.peek_pos(),
        }
    }

    fn is_thunderforge(&self) -> bool {
        self.options.dialect == Dialect::ThunderForge
    }

    fn too_deep(&self) -> FormulaError {
        self.err(format!(
            "a formula may be at most {} levels deep, counting each operator in a chain",
            self.options.limits.max_depth
        ))
    }

    /// Refuses a chain's next operator before it makes the tree too deep.
    fn check_chain(&self, operators: &mut usize) -> Result<(), FormulaError> {
        *operators += 1;
        if self.depth + 1 + *operators > self.options.limits.max_depth {
            return Err(self.too_deep());
        }
        Ok(())
    }

    // expr := term (('+' | '-') term)*
    fn parse_expr(&mut self) -> Result<Expr, FormulaError> {
        let mut left = self.parse_term()?;
        let mut operators = 0;
        loop {
            if matches!(self.peek(), Token::Plus | Token::Minus) {
                self.check_chain(&mut operators)?;
            }
            match self.peek() {
                Token::Plus => {
                    self.advance();
                    let right = self.parse_term()?;
                    left = Expr::BinOp(Box::new(left), BinOp::Add, Box::new(right));
                }
                Token::Minus => {
                    self.advance();
                    let right = self.parse_term()?;
                    left = Expr::BinOp(Box::new(left), BinOp::Sub, Box::new(right));
                }
                _ => break,
            }
        }
        Ok(left)
    }

    // term := unary (('*' | '/') unary)*
    fn parse_term(&mut self) -> Result<Expr, FormulaError> {
        let mut left = self.parse_unary()?;
        let mut operators = 0;
        loop {
            if matches!(self.peek(), Token::Star | Token::Slash) {
                self.check_chain(&mut operators)?;
            }
            match self.peek() {
                Token::Star => {
                    self.advance();
                    let right = self.parse_unary()?;
                    left = Expr::BinOp(Box::new(left), BinOp::Mul, Box::new(right));
                }
                Token::Slash => {
                    self.advance();
                    let right = self.parse_unary()?;
                    left = Expr::BinOp(Box::new(left), BinOp::Div, Box::new(right));
                }
                _ => break,
            }
        }
        Ok(left)
    }

    /// Every nested construct comes back through here, so this is where nesting is counted.
    fn parse_unary(&mut self) -> Result<Expr, FormulaError> {
        if self.depth > MAX_NESTING {
            return Err(self.err(format!(
                "a formula may nest at most {MAX_NESTING} levels deep"
            )));
        }
        if self.depth + 1 > self.options.limits.max_depth {
            return Err(self.too_deep());
        }
        self.depth += 1;
        let expr = self.parse_operand();
        self.depth -= 1;
        expr
    }

    fn parse_operand(&mut self) -> Result<Expr, FormulaError> {
        if matches!(self.peek(), Token::Minus) {
            self.advance();
            let inner = self.parse_unary()?;
            return Ok(Expr::Neg(Box::new(inner)));
        }
        self.parse_dice_or_primary()
    }

    /// A number or a parenthesized expression is the count of a dice term when a `d` follows.
    fn parse_dice_or_primary(&mut self) -> Result<Expr, FormulaError> {
        // `d20` is `1d20`. In a modifier's number there are no dice, so `DC` is a name there.
        if self.amount_at.is_none() && self.peek_starts_with_d() {
            self.check_lone_coin()?;
            self.consume_leading_d();
            return self.parse_dice_term(Expr::Number(1.0));
        }

        if self.amount_at.is_none() && self.peek_is_flip() {
            // `flip` is `1dc`: what follows the `d` is a `c`.
            self.tokens[self.pos].0 = Token::Ident("c".to_string());
            return self.parse_dice_term(Expr::Number(1.0));
        }

        let count_candidate = match self.peek().clone() {
            Token::Number(n) => {
                self.advance();
                // Before looking for a `d`: `2[a]d6` is not two dice.
                if matches!(self.peek(), Token::Label(_)) {
                    return Ok(self.labelled(Expr::Number(n)));
                }
                Some(Expr::Number(n))
            }
            Token::LParen => {
                self.advance();
                let inner = self.parse_expr()?;
                self.expect(&Token::RParen)?;
                Some(inner)
            }
            _ => None,
        };

        if let Some(candidate) = count_candidate {
            if self.peek_starts_with_d() {
                self.consume_leading_d();
                return self.parse_dice_term(candidate);
            }
            return Ok(candidate);
        }

        self.parse_atom()
    }

    /// Whether a `d` comes next. It is only asked where dice can start, so a placeholder there
    /// can't begin with a `d`.
    fn peek_starts_with_d(&self) -> bool {
        matches!(self.peek(), Token::Ident(name) if name.starts_with(['d', 'D']))
    }

    fn peek_is_flip(&self) -> bool {
        matches!(self.peek(), Token::Ident(name) if name.eq_ignore_ascii_case("flip"))
    }

    /// `1d20 + DC` most likely means a target number, so a coin needs its count. `dcc1` has a
    /// called face, which no name can have.
    fn check_lone_coin(&self) -> Result<(), FormulaError> {
        let Token::Ident(word) = self.peek() else {
            return Ok(());
        };
        let word = word.to_ascii_lowercase();
        if self.is_thunderforge() && word == "dc" {
            return Ok(());
        }
        if word.starts_with("dc") && word != "dcc" {
            return Err(self.err("write 'flip' or '1dc' for one coin"));
        }
        Ok(())
    }

    /// Takes the first letter off the current word, leaving the rest as the current token.
    fn consume_leading_d(&mut self) {
        self.split_word(1);
    }

    /// Splits the current word after `at` letters and steps past the first part.
    fn split_word(&mut self, at: usize) {
        if let (Token::Ident(word), position) = &mut self.tokens[self.pos]
            && at < word.len()
        {
            word.drain(..at);
            *position += at;
        } else {
            self.advance();
        }
    }

    /// Refuses a roll in a modifier's number as soon as it starts, so these never nest.
    fn check_can_roll(&self) -> Result<(), FormulaError> {
        self.amount_at.map_or(Ok(()), |position| {
            Err(FormulaError::ParseError {
                message: "a modifier's number can't roll dice".to_string(),
                position,
            })
        })
    }

    fn parse_dice_term(&mut self, count: Expr) -> Result<Expr, FormulaError> {
        self.check_can_roll()?;
        let mut modifiers = Vec::new();
        let sides = match self.peek().clone() {
            Token::Ident(word) if word.starts_with(['f', 'F']) => {
                self.split_word(1);
                Sides::Fate
            }
            Token::Ident(word) if word.starts_with(['c', 'C']) => {
                self.split_word(1);
                if word.eq_ignore_ascii_case("cc") {
                    modifiers.push(self.parse_called_face()?);
                }
                Sides::Coin
            }
            Token::Number(n) => {
                self.advance();
                Sides::Numeric(Box::new(Expr::Number(n)))
            }
            Token::Percent => {
                self.advance();
                Sides::Numeric(Box::new(Expr::Number(100.0)))
            }
            Token::LParen => {
                self.advance();
                let inner = self.parse_expr()?;
                self.expect(&Token::RParen)?;
                Sides::Numeric(Box::new(inner))
            }
            Token::LBrace => Sides::Faces(self.parse_faces()?),
            _ => return Err(self.err(
                "expected die size after 'd' (a number, '%', 'F', 'c', a list of faces in braces, or a parenthesized expression)",
            )),
        };

        modifiers.extend(self.parse_modifiers()?);
        self.check_explosions(&modifiers)?;
        if self.is_thunderforge() {
            modifiers = hide_unused(modifiers);
        } else {
            self.check_counting(&modifiers)?;
        }
        if compounds(&modifiers) {
            modifiers.iter_mut().for_each(count_the_sum);
        }
        let label = self.take_label();
        if label.is_some() && matches!(self.peek(), Token::Ident(_) | Token::Bang(_)) {
            return Err(self.err("a label goes after the modifiers"));
        }
        Ok(Expr::Dice(DiceTerm {
            count: Box::new(count),
            sides,
            modifiers,
            label,
        }))
    }

    fn take_label(&mut self) -> Option<String> {
        let Token::Label(label) = self.peek() else {
            return None;
        };
        let label = label.clone();
        self.advance();
        Some(label)
    }

    /// `expr` with the label after it, if there is one.
    fn labelled(&mut self, expr: Expr) -> Expr {
        match self.take_label() {
            Some(label) => Expr::Labelled(Box::new(expr), label),
            None => expr,
        }
    }

    /// `{0,0,1,1,2,3}`: whole numbers, negative ones included.
    fn parse_faces(&mut self) -> Result<Vec<i64>, FormulaError> {
        self.expect(&Token::LBrace)?;
        let mut faces = vec![self.parse_int(Fraction::Refuse)?];
        while matches!(self.peek(), Token::Comma) {
            self.advance();
            if faces.len() == MAX_LISTED_FACES {
                return Err(self.err(format!("a die may list at most {MAX_LISTED_FACES} faces")));
            }
            faces.push(self.parse_int(Fraction::Refuse)?);
        }
        self.expect(&Token::RBrace)?;
        Ok(faces)
    }

    /// Penetrating and compounding explosions don't mix with any other kind.
    fn check_explosions(&self, modifiers: &[Modifier<Amount>]) -> Result<(), FormulaError> {
        let mut kinds = modifiers.iter().filter_map(|m| match m {
            Modifier::Explode { kind, .. } => Some(*kind),
            Modifier::ExplodeOnce(_) => Some(ExplodeKind::Plain),
            _ => None,
        });
        if let Some(first) = kinds.next()
            && kinds.any(|kind| kind != first)
        {
            return Err(self.err("a die can only explode in one way: 'x', 'xp' or 'xs'"));
        }
        Ok(())
    }

    /// The `c0` or `c1` of `dcc1`: count the coins that show that face.
    fn parse_called_face(&mut self) -> Result<Modifier<Amount>, FormulaError> {
        self.advance();
        match self.parse_whole(Fraction::Refuse)? {
            face @ (0 | 1) => Ok(Modifier::CountSuccesses(Condition::Eq(Amount::Fixed(face)))),
            _ => Err(self.err("a called coin is 0 (tails) or 1 (heads)")),
        }
    }

    /// `ms` answers a different question from the other counts, so it stands alone.
    fn check_counting(&self, modifiers: &[Modifier<Amount>]) -> Result<(), FormulaError> {
        let margins = modifiers
            .iter()
            .filter(|m| matches!(m, Modifier::MarginOfSuccess(_)))
            .count();
        if margins > 0 && modifiers.iter().filter(|m| m.counts()).count() > 1 {
            return Err(self.err("'ms' can't be combined with another counting modifier"));
        }
        let implodes = modifiers.iter().any(|m| matches!(m, Modifier::Implode(_)));
        let counts_rolls = margins == 0 && modifiers.iter().any(Modifier::counts);
        if implodes && counts_rolls && !compounds(modifiers) {
            return Err(self.err("an imploding die can't be counted roll by roll"));
        }
        Ok(())
    }

    fn parse_modifiers(&mut self) -> Result<Vec<Modifier<Amount>>, FormulaError> {
        let mut modifiers = Vec::new();
        loop {
            let word = match self.peek().clone() {
                Token::Ident(word) => word,
                Token::Bang(kind) => {
                    self.advance();
                    if kind == ExplodeKind::Plain && matches!(self.peek(), Token::Bang(_)) {
                        return Err(self.err("write '!!' without a space"));
                    }
                    modifiers.push(self.parse_explode(kind)?);
                    continue;
                }
                _ => break,
            };
            let Some(keywords) = keywords::split(&word, self.options.dialect) else {
                return Err(self.err(format!("unknown modifier \"{word}\"")));
            };
            // Only the last keyword of a word can have a number after it. The others see the
            // rest of the word there, and take their defaults or ask for the number.
            for (keyword, len) in keywords {
                self.split_word(len);
                modifiers.push(self.parse_modifier(keyword)?);
            }
        }
        Ok(modifiers)
    }

    fn parse_modifier(&mut self, keyword: Keyword) -> Result<Modifier<Amount>, FormulaError> {
        Ok(match keyword {
            Keyword::KeepHighest => Modifier::KeepHighest(self.parse_optional_count()?),
            Keyword::KeepLowest => Modifier::KeepLowest(self.parse_optional_count()?),
            Keyword::DropHighest => Modifier::DropHighest(self.parse_optional_count()?),
            Keyword::DropLowest => Modifier::DropLowest(self.parse_optional_count()?),
            Keyword::Reroll => Modifier::Reroll(self.parse_condition()?),
            Keyword::RerollRecursive => Modifier::RerollRecursive(self.parse_condition()?),
            Keyword::Explode => self.parse_explode(ExplodeKind::Plain)?,
            Keyword::ExplodePenetrating => self.parse_explode(ExplodeKind::Penetrating)?,
            Keyword::ExplodeCompounding => self.parse_explode(ExplodeKind::Compounding)?,
            Keyword::ExplodeOnce => Modifier::ExplodeOnce(self.parse_condition()?),
            Keyword::Implode => Modifier::Implode(self.parse_condition_or(Condition::MinFace)?),
            Keyword::Min => Modifier::Min(self.parse_amount()?),
            Keyword::Max => Modifier::Max(self.parse_amount()?),
            Keyword::CountSuccesses => Modifier::CountSuccesses(self.parse_condition()?),
            Keyword::ExtraSuccess => Modifier::ExtraSuccess(self.parse_condition()?),
            Keyword::CountFailures => Modifier::CountFailures(self.parse_condition()?),
            Keyword::SubtractFailures => Modifier::SubtractFailureValue(self.parse_condition()?),
            Keyword::Even => Modifier::Even,
            Keyword::Odd => Modifier::Odd,
            Keyword::Margin => Modifier::MarginOfSuccess(self.parse_amount()?),
        })
    }

    /// `x6` explodes on a 6. `x3=6` does too, at most three times.
    fn parse_explode(&mut self, kind: ExplodeKind) -> Result<Modifier<Amount>, FormulaError> {
        let mut cap = None;
        let condition = if matches!(self.peek(), Token::Number(_) | Token::LParen) {
            let n = self.parse_amount()?;
            if matches!(self.peek(), Token::Eq | Token::Gt | Token::Lt) {
                cap = Some(n);
                self.parse_condition()?
            } else {
                Condition::Eq(n)
            }
        } else {
            self.parse_condition()?
        };
        Ok(Modifier::Explode {
            kind,
            cap,
            condition,
        })
    }

    /// The number of dice to keep or drop: 1 when it isn't written.
    fn parse_optional_count(&mut self) -> Result<Amount, FormulaError> {
        if matches!(self.peek(), Token::Number(_) | Token::LParen) {
            self.parse_amount_as(Fraction::Refuse)
        } else {
            Ok(Amount::Fixed(1))
        }
    }

    /// A modifier's number: written out, or worked out from what is in the parentheses.
    fn parse_amount(&mut self) -> Result<Amount, FormulaError> {
        self.parse_amount_as(if self.is_thunderforge() {
            Fraction::Cut
        } else {
            Fraction::Refuse
        })
    }

    fn parse_amount_as(&mut self, fraction: Fraction) -> Result<Amount, FormulaError> {
        match self.peek() {
            Token::LParen => {
                self.amount_at = Some(self.peek_pos());
                self.advance();
                let inner = self.parse_expr()?;
                self.amount_at = None;
                self.expect(&Token::RParen)?;
                Ok(Amount::Expr(Box::new(inner)))
            }
            Token::Number(_) | Token::Minus => Ok(Amount::Fixed(self.parse_int(fraction)?)),
            _ => Err(self.err("expected a number, or a placeholder in parentheses")),
        }
    }

    /// A whole number no larger than a die can be, which keeps every later sum in range.
    fn parse_whole(&mut self, fraction: Fraction) -> Result<i64, FormulaError> {
        let position = self.peek_pos();
        let &Token::Number(n) = self.peek() else {
            return Err(self.err("expected a number"));
        };
        self.advance();
        if fraction == Fraction::Refuse && n.fract() != 0.0 {
            return Err(FormulaError::ParseError {
                message: "expected a whole number".to_string(),
                position,
            });
        }
        whole(n.trunc())
            .filter(|n| *n <= i64::from(u32::MAX))
            .ok_or_else(|| too_large(position))
    }

    /// A whole number that may be negative, as a Fate die's faces can be.
    fn parse_int(&mut self, fraction: Fraction) -> Result<i64, FormulaError> {
        if matches!(self.peek(), Token::Minus) {
            self.advance();
            return Ok(-self.parse_whole(fraction)?);
        }
        self.parse_whole(fraction)
    }

    /// A comparison (`=n`, `>n`, `>=n`, `<n`, `<=n`), a bare `n` for `=n`, or nothing for the
    /// die's highest face.
    fn parse_condition(&mut self) -> Result<Condition<Amount>, FormulaError> {
        self.parse_condition_or(Condition::MaxFace)
    }

    fn parse_condition_or(
        &mut self,
        bare: Condition<Amount>,
    ) -> Result<Condition<Amount>, FormulaError> {
        match self.peek() {
            Token::Eq => {
                self.advance();
                Ok(Condition::Eq(self.parse_amount()?))
            }
            Token::Gt => {
                self.advance();
                if matches!(self.peek(), Token::Eq) {
                    self.advance();
                    Ok(Condition::Gte(self.parse_amount()?))
                } else {
                    Ok(Condition::Gt(self.parse_amount()?))
                }
            }
            Token::Lt => {
                self.advance();
                if matches!(self.peek(), Token::Eq) {
                    self.advance();
                    Ok(Condition::Lte(self.parse_amount()?))
                } else {
                    Ok(Condition::Lt(self.parse_amount()?))
                }
            }
            Token::Number(_) | Token::LParen => Ok(Condition::Eq(self.parse_amount()?)),
            _ => Ok(bare),
        }
    }

    fn parse_atom(&mut self) -> Result<Expr, FormulaError> {
        match self.peek().clone() {
            Token::Number(n) => {
                self.advance();
                Ok(Expr::Number(n))
            }
            Token::LParen => {
                self.advance();
                let inner = self.parse_expr()?;
                self.expect(&Token::RParen)?;
                Ok(inner)
            }
            Token::LBrace => self.parse_pool(),
            Token::Ident(name) => {
                self.advance();
                match name.to_ascii_lowercase().as_str() {
                    "floor" => self.parse_math_fn(MathFn::Floor),
                    "ceil" => self.parse_math_fn(MathFn::Ceil),
                    "round" => self.parse_math_fn(MathFn::Round),
                    "abs" => self.parse_math_fn(MathFn::Abs),
                    _ => Ok(self.labelled(Expr::Placeholder(name))),
                }
            }
            _ => Err(self.err("expected a number, placeholder, dice term, or '('")),
        }
    }

    fn parse_math_fn(&mut self, kind: MathFn) -> Result<Expr, FormulaError> {
        self.expect(&Token::LParen)?;
        let inner = self.parse_expr()?;
        self.expect(&Token::RParen)?;
        Ok(Expr::MathFn(kind, Box::new(inner)))
    }

    fn parse_pool(&mut self) -> Result<Expr, FormulaError> {
        self.check_can_roll()?;
        self.expect(&Token::LBrace)?;
        let mut items = vec![self.parse_expr()?];
        while matches!(self.peek(), Token::Comma) {
            self.advance();
            items.push(self.parse_expr()?);
        }
        self.expect(&Token::RBrace)?;
        let position = self.peek_pos();
        let mut modifiers = self.parse_modifiers()?;
        if self.is_thunderforge() {
            // It read the others and did nothing with them.
            modifiers.retain(|m| m.is_keep_drop() || !is_older(m));
        }
        if modifiers.iter().any(|m| !m.is_keep_drop()) {
            return Err(FormulaError::ParseError {
                message: "a pool can only keep or drop".to_string(),
                position,
            });
        }
        Ok(Expr::Pool(items, modifiers))
    }

    fn expect(&mut self, expected: &Token) -> Result<(), FormulaError> {
        if std::mem::discriminant(self.peek()) == std::mem::discriminant(expected) {
            self.advance();
            Ok(())
        } else {
            Err(self.err(format!("expected {expected:?}")))
        }
    }
}

/// The modifiers the `ThunderForge` dialect acts on. The first of each kind counts, except that
/// every keep, drop and clamp does. `ms` hides every other count, then `eo`, then `od`.
fn hide_unused(mut modifiers: Vec<Modifier<Amount>>) -> Vec<Modifier<Amount>> {
    const fn hides<N>(modifier: &Modifier<N>) -> Option<u8> {
        match modifier {
            Modifier::MarginOfSuccess(_) => Some(0),
            Modifier::Even => Some(1),
            Modifier::Odd => Some(2),
            _ => None,
        }
    }
    let alone = modifiers.iter().filter_map(hides).min();
    let mut seen = Vec::new();
    modifiers.retain(|m| {
        if m.is_keep_drop() || matches!(m, Modifier::Min(_) | Modifier::Max(_)) {
            return true;
        }
        let kind = std::mem::discriminant(m);
        let first = !seen.contains(&kind);
        seen.push(kind);
        first && (!m.counts() || alone.is_none() || hides(m) == alone)
    });
    modifiers
}

/// Whether `thunderforge-dice` had this modifier.
const fn is_older(modifier: &Modifier<Amount>) -> bool {
    !matches!(
        modifier,
        Modifier::Explode {
            kind: ExplodeKind::Penetrating | ExplodeKind::Compounding,
            ..
        } | Modifier::Explode { cap: Some(_), .. }
            | Modifier::Implode(_)
            | Modifier::ExtraSuccess(_)
    )
}

/// Whether counting tests a die by its sum.
pub(crate) fn compounds<N>(modifiers: &[Modifier<N>]) -> bool {
    modifiers.iter().any(|m| {
        matches!(
            m,
            Modifier::Explode {
                kind: ExplodeKind::Compounding,
                ..
            }
        )
    })
}

/// A compounding die is counted by its sum, which is past the highest face once it explodes. So
/// a bare condition means "or more".
fn count_the_sum(modifier: &mut Modifier<Amount>) {
    if let Modifier::CountSuccesses(c)
    | Modifier::ExtraSuccess(c)
    | Modifier::CountFailures(c)
    | Modifier::SubtractFailureValue(c) = modifier
        && matches!(c, Condition::MaxFace)
    {
        *c = Condition::MaxFaceOrMore;
    }
}

fn too_large(position: usize) -> FormulaError {
    FormulaError::ParseError {
        message: "number is too large".to_string(),
        position,
    }
}

/// `n` rounded to a whole number, when that is exact.
pub(crate) fn whole(n: f64) -> Option<i64> {
    /// 2^53: past this an `f64` skips whole numbers.
    const EXACT: f64 = 9_007_199_254_740_992.0;
    let n = n.round();
    #[expect(clippy::cast_possible_truncation, reason = "checked to be in range")]
    (n.abs() <= EXACT).then_some(n as i64)
}
