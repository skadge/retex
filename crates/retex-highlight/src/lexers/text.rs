//! Pygments' `text` lexer: all of the code as plain text.

use crate::Token;
use crate::token;

pub fn lex<'a>(code: &'a str, out: &mut Vec<Token<'a>>) {
    if !code.is_empty() {
        out.push(Token::new(token::TEXT, code));
    }
}
