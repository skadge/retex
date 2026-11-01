//! Token types, as Pygments names them.
//!
//! A type is its path in Pygments' token hierarchy, written with the
//! short names its LaTeX formatter uses: `k+kt` is `Keyword.Type`,
//! `l+m+mi` is `Literal.Number.Integer`, `+w` is `Text.Whitespace` (the
//! short name of `Text` is empty). Plain `Text` (`""`) is written without
//! a macro around it.

/// A token type (see the module documentation).
pub type Tok = &'static str;

/// `Text`.
pub const TEXT: Tok = "";
/// `Text.Whitespace`.
pub const WHITESPACE: Tok = "+w";
/// `Escape`.
pub const ESCAPE: Tok = "esc";
/// `Error`.
pub const ERROR: Tok = "err";
/// `Other`.
pub const OTHER: Tok = "x";

/// `Keyword`.
pub const KEYWORD: Tok = "k";
/// `Keyword.Constant`.
pub const KEYWORD_CONSTANT: Tok = "k+kc";
/// `Keyword.Declaration`.
pub const KEYWORD_DECLARATION: Tok = "k+kd";
/// `Keyword.Namespace`.
pub const KEYWORD_NAMESPACE: Tok = "k+kn";
/// `Keyword.Pseudo`.
pub const KEYWORD_PSEUDO: Tok = "k+kp";
/// `Keyword.Reserved`.
pub const KEYWORD_RESERVED: Tok = "k+kr";
/// `Keyword.Type`.
pub const KEYWORD_TYPE: Tok = "k+kt";

/// `Name`.
pub const NAME: Tok = "n";
/// `Name.Attribute`.
pub const NAME_ATTRIBUTE: Tok = "n+na";
/// `Name.Builtin`.
pub const NAME_BUILTIN: Tok = "n+nb";
/// `Name.Builtin.Pseudo`.
pub const NAME_BUILTIN_PSEUDO: Tok = "n+nb+bp";
/// `Name.Class`.
pub const NAME_CLASS: Tok = "n+nc";
/// `Name.Constant`.
pub const NAME_CONSTANT: Tok = "n+no";
/// `Name.Decorator`.
pub const NAME_DECORATOR: Tok = "n+nd";
/// `Name.Entity`.
pub const NAME_ENTITY: Tok = "n+ni";
/// `Name.Exception`.
pub const NAME_EXCEPTION: Tok = "n+ne";
/// `Name.Function`.
pub const NAME_FUNCTION: Tok = "n+nf";
/// `Name.Function.Magic`.
pub const NAME_FUNCTION_MAGIC: Tok = "n+nf+fm";
/// `Name.Property`.
pub const NAME_PROPERTY: Tok = "n+py";
/// `Name.Label`.
pub const NAME_LABEL: Tok = "n+nl";
/// `Name.Namespace`.
pub const NAME_NAMESPACE: Tok = "n+nn";
/// `Name.Other`.
pub const NAME_OTHER: Tok = "n+nx";
/// `Name.Tag`.
pub const NAME_TAG: Tok = "n+nt";
/// `Name.Variable`.
pub const NAME_VARIABLE: Tok = "n+nv";
/// `Name.Variable.Class`.
pub const NAME_VARIABLE_CLASS: Tok = "n+nv+vc";
/// `Name.Variable.Global`.
pub const NAME_VARIABLE_GLOBAL: Tok = "n+nv+vg";
/// `Name.Variable.Instance`.
pub const NAME_VARIABLE_INSTANCE: Tok = "n+nv+vi";
/// `Name.Variable.Magic`.
pub const NAME_VARIABLE_MAGIC: Tok = "n+nv+vm";

/// `Literal`.
pub const LITERAL: Tok = "l";
/// `Literal.Date`.
pub const LITERAL_DATE: Tok = "l+ld";
/// `Literal.String`.
pub const STRING: Tok = "l+s";
/// `Literal.String.Affix`.
pub const STRING_AFFIX: Tok = "l+s+sa";
/// `Literal.String.Backtick`.
pub const STRING_BACKTICK: Tok = "l+s+sb";
/// `Literal.String.Char`.
pub const STRING_CHAR: Tok = "l+s+sc";
/// `Literal.String.Delimiter`.
pub const STRING_DELIMITER: Tok = "l+s+dl";
/// `Literal.String.Doc`.
pub const STRING_DOC: Tok = "l+s+sd";
/// `Literal.String.Double`.
pub const STRING_DOUBLE: Tok = "l+s+s2";
/// `Literal.String.Escape`.
pub const STRING_ESCAPE: Tok = "l+s+se";
/// `Literal.String.Heredoc`.
pub const STRING_HEREDOC: Tok = "l+s+sh";
/// `Literal.String.Interpol`.
pub const STRING_INTERPOL: Tok = "l+s+si";
/// `Literal.String.Other`.
pub const STRING_OTHER: Tok = "l+s+sx";
/// `Literal.String.Regex`.
pub const STRING_REGEX: Tok = "l+s+sr";
/// `Literal.String.Single`.
pub const STRING_SINGLE: Tok = "l+s+s1";
/// `Literal.String.Symbol`.
pub const STRING_SYMBOL: Tok = "l+s+ss";

/// `Literal.Number`.
pub const NUMBER: Tok = "l+m";
/// `Literal.Number.Bin`.
pub const NUMBER_BIN: Tok = "l+m+mb";
/// `Literal.Number.Float`.
pub const NUMBER_FLOAT: Tok = "l+m+mf";
/// `Literal.Number.Hex`.
pub const NUMBER_HEX: Tok = "l+m+mh";
/// `Literal.Number.Integer`.
pub const NUMBER_INTEGER: Tok = "l+m+mi";
/// `Literal.Number.Integer.Long`.
pub const NUMBER_INTEGER_LONG: Tok = "l+m+mi+il";
/// `Literal.Number.Oct`.
pub const NUMBER_OCT: Tok = "l+m+mo";

/// `Operator`.
pub const OPERATOR: Tok = "o";
/// `Operator.Word`.
pub const OPERATOR_WORD: Tok = "o+ow";

/// `Punctuation`.
pub const PUNCTUATION: Tok = "p";
/// `Punctuation.Marker`.
pub const PUNCTUATION_MARKER: Tok = "p+pm";

/// `Comment`.
pub const COMMENT: Tok = "c";
/// `Comment.Hashbang`.
pub const COMMENT_HASHBANG: Tok = "c+ch";
/// `Comment.Multiline`.
pub const COMMENT_MULTILINE: Tok = "c+cm";
/// `Comment.Preproc`.
pub const COMMENT_PREPROC: Tok = "c+cp";
/// `Comment.PreprocFile`.
pub const COMMENT_PREPROC_FILE: Tok = "c+cpf";
/// `Comment.Single`.
pub const COMMENT_SINGLE: Tok = "c+c1";
/// `Comment.Special`.
pub const COMMENT_SPECIAL: Tok = "c+cs";

/// `Generic`.
pub const GENERIC: Tok = "g";
/// `Generic.Deleted`.
pub const GENERIC_DELETED: Tok = "g+gd";
/// `Generic.Emph`.
pub const GENERIC_EMPH: Tok = "g+ge";
/// `Generic.EmphStrong`.
pub const GENERIC_EMPH_STRONG: Tok = "g+ges";
/// `Generic.Error`.
pub const GENERIC_ERROR: Tok = "g+gr";
/// `Generic.Heading`.
pub const GENERIC_HEADING: Tok = "g+gh";
/// `Generic.Inserted`.
pub const GENERIC_INSERTED: Tok = "g+gi";
/// `Generic.Output`.
pub const GENERIC_OUTPUT: Tok = "g+go";
/// `Generic.Prompt`.
pub const GENERIC_PROMPT: Tok = "g+gp";
/// `Generic.Strong`.
pub const GENERIC_STRONG: Tok = "g+gs";
/// `Generic.Subheading`.
pub const GENERIC_SUBHEADING: Tok = "g+gu";
/// `Generic.Traceback`.
pub const GENERIC_TRACEBACK: Tok = "g+gt";

/// Whether `t` is `parent` or one of its subtypes.
pub fn is_in(t: Tok, parent: Tok) -> bool {
    t == parent || (t.starts_with(parent) && t.as_bytes().get(parent.len()) == Some(&b'+'))
}

/// Whether `t` is a string (`Literal.String` or a subtype).
pub fn is_string(t: Tok) -> bool {
    is_in(t, STRING)
}

/// Whether `t` is a comment.
pub fn is_comment(t: Tok) -> bool {
    is_in(t, COMMENT)
}

/// Whether `t` is a keyword.
pub fn is_keyword(t: Tok) -> bool {
    is_in(t, KEYWORD)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hierarchy() {
        assert!(is_in(KEYWORD_TYPE, KEYWORD));
        assert!(is_in(KEYWORD, KEYWORD));
        assert!(!is_in(NAME_BUILTIN, NAME_BUILTIN_PSEUDO));
        assert!(is_in(NAME_BUILTIN_PSEUDO, NAME_BUILTIN));
        assert!(!is_in("kx", KEYWORD));
        assert!(is_string(STRING_DOUBLE));
        assert!(!is_string(NAME));
    }
}
