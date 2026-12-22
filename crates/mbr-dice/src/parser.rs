//! A hand-written tokenizer and recursive-descent parser. `docs/guides/dice.md` has the grammar.

use crate::ast::{BinOp, Condition, DiceTerm, Expr, MathFn, Modifier, Sides};
use crate::error::FormulaError;
use crate::keywords::{self, Keyword};

/// The longest formula, in bytes. It also bounds how deep a chain such as `1+1+1...` can get.
pub const MAX_FORMULA_LEN: usize = 1_000;

/// How deep parentheses, functions, pools and minus signs may nest.
pub const MAX_NESTING: usize = 64;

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
    Eof,
}

/// Parses all of `source`; anything left over is an error.
pub(crate) fn parse(source: &str) -> Result<Expr, FormulaError> {
    if source.len() > MAX_FORMULA_LEN {
        return Err(FormulaError::ParseError {
            message: format!("a formula may be at most {MAX_FORMULA_LEN} bytes long"),
            position: MAX_FORMULA_LEN,
        });
    }
    let tokens = tokenize(source)?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
    };
    let expr = parser.parse_expr()?;
    match parser.peek() {
        Token::Eof => Ok(expr),
        _ => Err(parser.err("unexpected trailing input")),
    }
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

struct Parser {
    tokens: Vec<(Token, usize)>,
    pos: usize,
    depth: usize,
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

    // expr := term (('+' | '-') term)*
    fn parse_expr(&mut self) -> Result<Expr, FormulaError> {
        let mut left = self.parse_term()?;
        loop {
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
        loop {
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
        // `d20` is `1d20`.
        if self.peek_starts_with_d() {
            self.consume_leading_d();
            return self.parse_dice_term(Expr::Number(1.0));
        }

        let count_candidate = match self.peek().clone() {
            Token::Number(n) => {
                self.advance();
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

    fn parse_dice_term(&mut self, count: Expr) -> Result<Expr, FormulaError> {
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
            Token::LParen => {
                self.advance();
                let inner = self.parse_expr()?;
                self.expect(&Token::RParen)?;
                Sides::Numeric(Box::new(inner))
            }
            _ => return Err(self.err(
                "expected die size after 'd' (a number, 'F', 'c', or a parenthesized expression)",
            )),
        };

        modifiers.extend(self.parse_modifiers()?);
        self.check_counting(&modifiers)?;
        Ok(Expr::Dice(DiceTerm {
            count: Box::new(count),
            sides,
            modifiers,
        }))
    }

    /// The `c0` or `c1` of `dcc1`: count the coins that show that face.
    fn parse_called_face(&mut self) -> Result<Modifier, FormulaError> {
        self.advance();
        match self.parse_whole()? {
            face @ (0 | 1) => Ok(Modifier::CountSuccesses(Condition::Eq(face))),
            _ => Err(self.err("a called coin is 0 (tails) or 1 (heads)")),
        }
    }

    /// `ms` answers a different question from the other counts, so it stands alone.
    fn check_counting(&self, modifiers: &[Modifier]) -> Result<(), FormulaError> {
        let margins = modifiers
            .iter()
            .filter(|m| matches!(m, Modifier::MarginOfSuccess(_)))
            .count();
        if margins > 0 && modifiers.iter().filter(|m| m.counts()).count() > 1 {
            return Err(self.err("'ms' can't be combined with another counting modifier"));
        }
        Ok(())
    }

    fn parse_modifiers(&mut self) -> Result<Vec<Modifier>, FormulaError> {
        let mut modifiers = Vec::new();
        while let Token::Ident(word) = self.peek().clone() {
            let Some(keywords) = keywords::split(&word) else {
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

    fn parse_modifier(&mut self, keyword: Keyword) -> Result<Modifier, FormulaError> {
        Ok(match keyword {
            Keyword::KeepHighest => Modifier::KeepHighest(self.parse_optional_count()?),
            Keyword::KeepLowest => Modifier::KeepLowest(self.parse_optional_count()?),
            Keyword::DropHighest => Modifier::DropHighest(self.parse_optional_count()?),
            Keyword::DropLowest => Modifier::DropLowest(self.parse_optional_count()?),
            Keyword::Reroll => Modifier::Reroll(self.parse_condition()?),
            Keyword::RerollRecursive => Modifier::RerollRecursive(self.parse_condition()?),
            Keyword::Explode => self.parse_explode()?,
            Keyword::ExplodeOnce => Modifier::ExplodeOnce(self.parse_condition()?),
            Keyword::Min => Modifier::Min(self.parse_int()?),
            Keyword::Max => Modifier::Max(self.parse_int()?),
            Keyword::CountSuccesses => Modifier::CountSuccesses(self.parse_condition()?),
            Keyword::CountFailures => Modifier::CountFailures(self.parse_condition()?),
            Keyword::SubtractFailures => Modifier::SubtractFailureValue(self.parse_condition()?),
            Keyword::Even => Modifier::Even,
            Keyword::Odd => Modifier::Odd,
            Keyword::Margin => Modifier::MarginOfSuccess(self.parse_int()?),
        })
    }

    /// `x6` explodes on a 6. `x3=6` does too, at most three times.
    fn parse_explode(&mut self) -> Result<Modifier, FormulaError> {
        let next = self.tokens.get(self.pos + 1).map(|(token, _)| token);
        let capped = matches!(self.peek(), Token::Number(_))
            && matches!(next, Some(Token::Eq | Token::Gt | Token::Lt));
        let cap = if capped {
            Some(self.parse_optional_count()?)
        } else {
            None
        };
        Ok(Modifier::Explode {
            cap,
            condition: self.parse_condition()?,
        })
    }

    /// The number of dice to keep or drop: 1 when it isn't written.
    fn parse_optional_count(&mut self) -> Result<u32, FormulaError> {
        if !matches!(self.peek(), Token::Number(_)) {
            return Ok(1);
        }
        let position = self.peek_pos();
        let n = self.parse_whole()?;
        u32::try_from(n).map_err(|_| too_large(position))
    }

    /// A whole number no larger than a die can be, which keeps every later sum in range.
    fn parse_whole(&mut self) -> Result<i64, FormulaError> {
        let position = self.peek_pos();
        let &Token::Number(n) = self.peek() else {
            return Err(self.err("expected a number"));
        };
        self.advance();
        if n.fract() != 0.0 {
            return Err(FormulaError::ParseError {
                message: "expected a whole number".to_string(),
                position,
            });
        }
        whole(n)
            .filter(|n| *n <= i64::from(u32::MAX))
            .ok_or_else(|| too_large(position))
    }

    /// A whole number that may be negative, as a Fate die's faces can be.
    fn parse_int(&mut self) -> Result<i64, FormulaError> {
        if matches!(self.peek(), Token::Minus) {
            self.advance();
            return Ok(-self.parse_whole()?);
        }
        self.parse_whole()
    }

    /// A comparison (`=n`, `>n`, `>=n`, `<n`, `<=n`), a bare `n` for `=n`, or nothing for the
    /// die's highest face.
    fn parse_condition(&mut self) -> Result<Condition, FormulaError> {
        match self.peek() {
            Token::Eq => {
                self.advance();
                Ok(Condition::Eq(self.parse_int()?))
            }
            Token::Gt => {
                self.advance();
                if matches!(self.peek(), Token::Eq) {
                    self.advance();
                    Ok(Condition::Gte(self.parse_int()?))
                } else {
                    Ok(Condition::Gt(self.parse_int()?))
                }
            }
            Token::Lt => {
                self.advance();
                if matches!(self.peek(), Token::Eq) {
                    self.advance();
                    Ok(Condition::Lte(self.parse_int()?))
                } else {
                    Ok(Condition::Lt(self.parse_int()?))
                }
            }
            Token::Number(_) => Ok(Condition::Eq(self.parse_whole()?)),
            _ => Ok(Condition::MaxFace),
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
                    _ => Ok(Expr::Placeholder(name)),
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
        self.expect(&Token::LBrace)?;
        let mut items = vec![self.parse_expr()?];
        while matches!(self.peek(), Token::Comma) {
            self.advance();
            items.push(self.parse_expr()?);
        }
        self.expect(&Token::RBrace)?;
        let position = self.peek_pos();
        let modifiers = self.parse_modifiers()?;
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
