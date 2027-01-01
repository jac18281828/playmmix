//! Line tokenizer backing the editor's highlight overlay. Cosmetic only: a
//! per-line lexical scan that reads lines as checksmix 1.0.0 does, with no
//! symbol table. MMIX source has no multi-line constructs, so each line
//! classifies on its own. `$CHECKSMIX/src/mmixal.pest` names the rules.
//!
//! * A statement opens with a name, an ASCII digit or `:`. Anything else
//!   there, `;` included, opens a comment.
//! * A name holds letters of any language, emoji, digits, `_`, `:` and the
//!   characters that join them.
//! * A statement is LABEL, OP and operands. LABEL exists only in column 1 or
//!   after `;`, and only when the first word there is no keyword.
//! * The operand field is the comma-separated list of the longest expressions
//!   that stand there: data expressions, strings included, for the data
//!   directives and for an unknown or missing operation, a prefix for
//!   `PREFIX`, and none for `HALT` and `ESPEC`. A group is part of it only
//!   when complete. Strings, character constants and registers are styled
//!   within it.
//! * A `;` straight after the operands or a lone label, blanks allowed, starts
//!   another statement.
//! * A comment starts at the first nonblank after a blank that the operand
//!   field cannot cross, and at a `%` that touches the field or stands where it
//!   would start. It runs to the end of the line. Other text that touches the
//!   field stays unstyled.
//! * An operand still being typed is no comment. To the end of the line, a
//!   string with no closing quote stays a string in a data list, and a group
//!   with no closing parenthesis stays unstyled.
//! * After an operator with blanks on both sides, a name with words after it
//!   opens a comment.

use std::collections::HashSet;
use std::sync::LazyLock;

use pest::unicode::{
    DEFAULT_IGNORABLE_CODE_POINT, EMOJI_MODIFIER, EMOJI_PRESENTATION, EXTENDED_PICTOGRAPHIC,
    XID_CONTINUE, XID_START,
};

/// One highlighted category, each backed by its own CSS class so tests and
/// styling can target them independently (`playmmix-s3-editor-pane.md` §1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Comment,
    String,
    Char,
    Register,
    Label,
    Keyword,
    /// A non-keyword token in the OP field -- the statement's first word if
    /// indented or a keyword, otherwise its second -- so a misspelled
    /// mnemonic reads as distinctly wrong rather than losing its
    /// syntax-highlight color like a legitimate unstyled operand. See
    /// `scan_label_and_op`.
    UnknownMnemonic,
}

impl TokenKind {
    /// The CSS class the overlay applies to a span of this kind.
    pub fn css_class(self) -> &'static str {
        match self {
            TokenKind::Comment => "tok-comment",
            TokenKind::String => "tok-string",
            TokenKind::Char => "tok-char",
            TokenKind::Register => "tok-register",
            TokenKind::Label => "tok-label",
            TokenKind::Keyword => "tok-keyword",
            TokenKind::UnknownMnemonic => "tok-unknown-mnemonic",
        }
    }
}

/// A classified region of one line, as byte offsets into that line's `&str`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub kind: TokenKind,
}

/// MMIXAL mnemonics and directives, case-sensitive. Extracted from the
/// quoted string literals in `mnemonic_*`/`directive_*` rules of
/// `$CHECKSMIX/src/mmixal.pest` with:
///
/// ```sh
/// grep -E '^(mnemonic|directive)_' src/mmixal.pest \
///   | grep -oE '"[^"]+"' \
///   | sed -E 's/^"//; s/"$//' \
///   | sort -u
/// ```
///
/// This walks rule *names*, not line numbers, and reads every alternation a
/// rule carries, so it survives grammar edits that only add or reorder
/// rules. Re-run it against a newer `mmixal.pest` if the keyword set drifts.
///
/// A keyword matches only its upper-case spelling: the grammar has no
/// case-insensitive literals.
static KEYWORDS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    [
        "16ADDU", "16ADDUI", "2ADDU", "2ADDUI", "4ADDU", "4ADDUI", "8ADDU", "8ADDUI", "ADD",
        "ADDI", "ADDU", "ADDUI", "AND", "ANDI", "ANDN", "ANDNH", "ANDNI", "ANDNL", "ANDNMH",
        "ANDNML", "BDIF", "BDIFI", "BEV", "BEVB", "BN", "BNB", "BNN", "BNNB", "BNP", "BNPB", "BNZ",
        "BNZB", "BOD", "BODB", "BP", "BPB", "BSPEC", "BYTE", "BZ", "BZB", "CMP", "CMPI", "CMPU",
        "CMPUI", "CSEV", "CSEVI", "CSN", "CSNI", "CSNN", "CSNNI", "CSNP", "CSNPI", "CSNZ", "CSNZI",
        "CSOD", "CSODI", "CSP", "CSPI", "CSWAP", "CSWAPI", "CSZ", "CSZI", "DIV", "DIVI", "DIVU",
        "DIVUI", "ESPEC", "FADD", "FCMP", "FCMPE", "FDIV", "FEQL", "FEQLE", "FINT", "FIX", "FIXU",
        "FLOT", "FLOTI", "FLOTU", "FLOTUI", "FMUL", "FREM", "FSQRT", "FSUB", "FUN", "FUNE", "GET",
        "GETA", "GETAB", "GO", "GOI", "GREG", "HALT", "INCH", "INCL", "INCMH", "INCML", "IS",
        "JMP", "JMPB", "LDA", "LDAI", "LDB", "LDBI", "LDBU", "LDBUI", "LDHT", "LDHTI", "LDO",
        "LDOI", "LDOU", "LDOUI", "LDSF", "LDSFI", "LDT", "LDTI", "LDTU", "LDTUI", "LDUNC",
        "LDUNCI", "LDVTS", "LDVTSI", "LDW", "LDWI", "LDWU", "LDWUI", "LOC", "LOCAL", "MOR", "MORI",
        "MUL", "MULI", "MULU", "MULUI", "MUX", "MUXI", "MXOR", "MXORI", "NAND", "NANDI", "NEG",
        "NEGI", "NEGU", "NEGUI", "NOR", "NORI", "NXOR", "NXORI", "OCTA", "ODIF", "ODIFI", "OR",
        "ORH", "ORI", "ORL", "ORMH", "ORML", "ORN", "ORNI", "PBEV", "PBEVB", "PBN", "PBNB", "PBNN",
        "PBNNB", "PBNP", "PBNPB", "PBNZ", "PBNZB", "PBOD", "PBODB", "PBP", "PBPB", "PBZ", "PBZB",
        "POP", "PREFIX", "PREGO", "PREGOI", "PRELD", "PRELDI", "PREST", "PRESTI", "PUSHGO",
        "PUSHGOI", "PUSHJ", "PUSHJB", "PUT", "PUTI", "RESUME", "SADD", "SADDI", "SAVE", "SET",
        "SETH", "SETI", "SETL", "SETMH", "SETML", "SFLOT", "SFLOTI", "SFLOTU", "SFLOTUI", "SL",
        "SLI", "SLU", "SLUI", "SR", "SRI", "SRU", "SRUI", "STB", "STBI", "STBU", "STBUI", "STCO",
        "STCOI", "STHT", "STHTI", "STO", "STOI", "STOU", "STOUI", "STSF", "STSFI", "STT", "STTI",
        "STTU", "STTUI", "STUNC", "STUNCI", "STW", "STWI", "STWU", "STWUI", "SUB", "SUBI", "SUBU",
        "SUBUI", "SWYM", "SYNC", "SYNCD", "SYNCDI", "SYNCID", "SYNCIDI", "TDIF", "TDIFI", "TETRA",
        "TRAP", "TRIP", "UNSAVE", "WDIF", "WDIFI", "WYDE", "XOR", "XORI", "ZSEV", "ZSEVI", "ZSN",
        "ZSNI", "ZSNN", "ZSNNI", "ZSNP", "ZSNPI", "ZSNZ", "ZSNZI", "ZSOD", "ZSODI", "ZSP", "ZSPI",
        "ZSZ", "ZSZI",
    ]
    .into_iter()
    .collect()
});

fn is_keyword(word: &str) -> bool {
    KEYWORDS.contains(word)
}

fn is_blank(c: char) -> bool {
    c == ' ' || c == '\t'
}

type Chars = [(usize, char)];

fn char_at(chars: &Chars, i: usize) -> Option<char> {
    chars.get(i).map(|&(_, c)| c)
}

/// The byte offset `chars[idx]` starts at, or `line_len` past the last
/// character -- so a scan that walked off the end of `chars` still yields a
/// valid span end.
fn byte_at(chars: &Chars, idx: usize, line_len: usize) -> usize {
    chars.get(idx).map(|&(b, _)| b).unwrap_or(line_len)
}

/// Styles the characters from `start` up to `end`.
fn push_span(
    spans: &mut Vec<Span>,
    chars: &Chars,
    start: usize,
    end: usize,
    line_len: usize,
    kind: TokenKind,
) {
    spans.push(Span {
        start: byte_at(chars, start, line_len),
        end: byte_at(chars, end, line_len),
        kind,
    });
}

/// The first index at or after `i` that isn't blank (or `chars.len()`).
fn skip_blanks(chars: &Chars, mut i: usize) -> usize {
    while char_at(chars, i).is_some_and(is_blank) {
        i += 1;
    }
    i
}

/// Whether the character at `i` shows as a colour picture.
fn is_emoji(chars: &Chars, i: usize) -> bool {
    char_at(chars, i).is_some_and(|c| {
        EMOJI_PRESENTATION(c)
            || EXTENDED_PICTOGRAPHIC(c)
                && char_at(chars, i + 1)
                    .is_some_and(|next| next == '\u{FE0F}' || EMOJI_MODIFIER(next))
    })
}

/// The end of the joiners at `i`, the invisible characters that extend a
/// visible one outside ASCII.
fn joiners_end(chars: &Chars, mut i: usize) -> usize {
    loop {
        match (char_at(chars, i), char_at(chars, i + 1)) {
            (Some('\u{200D}'), Some(next)) if EXTENDED_PICTOGRAPHIC(next) => i += 2,
            (Some('\u{E0020}'..='\u{E007F}'), _) => i += 1,
            (Some(c), _) if DEFAULT_IGNORABLE_CODE_POINT(c) && XID_CONTINUE(c) => i += 1,
            _ => return i,
        }
    }
}

/// The end of the character that starts a name at `i`, its joiners included.
fn name_start_end(chars: &Chars, i: usize) -> Option<usize> {
    let c = char_at(chars, i)?;
    if c.is_ascii() {
        return (c.is_ascii_alphabetic() || c == '_').then_some(i + 1);
    }
    let starts = !DEFAULT_IGNORABLE_CODE_POINT(c) && (XID_START(c) || is_emoji(chars, i));
    starts.then(|| joiners_end(chars, i + 1))
}

/// The end of the character that continues a name at `i`, its joiners
/// included.
fn name_continue_end(chars: &Chars, i: usize) -> Option<usize> {
    let c = char_at(chars, i)?;
    if c.is_ascii() {
        return (c.is_ascii_alphanumeric() || c == '_').then_some(i + 1);
    }
    if c == '\u{FE0F}' && char_at(chars, i + 1) == Some('\u{20E3}') {
        return Some(joiners_end(chars, i + 2));
    }
    let continues = !DEFAULT_IGNORABLE_CODE_POINT(c)
        && (XID_CONTINUE(c) || c == '\u{20E3}' || is_emoji(chars, i));
    continues.then(|| joiners_end(chars, i + 1))
}

/// The end of the name at `i`, colons aside.
fn name_end(chars: &Chars, i: usize) -> Option<usize> {
    let mut end = name_start_end(chars, i)?;
    while let Some(next) = name_continue_end(chars, end) {
        end = next;
    }
    Some(end)
}

/// The end of the symbol at `i`: names joined by `:`, a leading one allowed.
fn symbol_end(chars: &Chars, i: usize) -> Option<usize> {
    let mut end = name_end(chars, i + usize::from(char_at(chars, i) == Some(':')))?;
    while char_at(chars, end) == Some(':')
        && let Some(next) = name_end(chars, end + 1)
    {
        end = next;
    }
    Some(end)
}

/// The end of the first character of a statement at `i`: a name's, an ASCII
/// digit or `:`.
fn statement_opening_end(chars: &Chars, i: usize) -> Option<usize> {
    match char_at(chars, i)? {
        c if c.is_ascii_digit() || c == ':' => Some(i + 1),
        _ => name_start_end(chars, i),
    }
}

/// The end of the names and `:`s that carry on from `end`.
fn qualified_end(chars: &Chars, mut end: usize) -> usize {
    loop {
        match char_at(chars, end) {
            Some(':') => end += 1,
            _ => match name_continue_end(chars, end) {
                Some(next) => end = next,
                None => return end,
            },
        }
    }
}

/// The end of the label or operation word at `i`, a `:` anywhere included.
fn word_end(chars: &Chars, i: usize) -> Option<usize> {
    statement_opening_end(chars, i).map(|end| qualified_end(chars, end))
}

/// `Keyword` when `word` names one, `UnknownMnemonic` otherwise -- the OP
/// field's only two possible spans.
fn op_kind(word: &str) -> TokenKind {
    if is_keyword(word) {
        TokenKind::Keyword
    } else {
        TokenKind::UnknownMnemonic
    }
}

/// What an operation reads as its operands.
#[derive(Clone, Copy)]
enum Operands {
    Expressions,
    Data,
    Prefix,
    Absent,
}

fn operands_of(op_word: Option<&str>) -> Operands {
    match op_word {
        Some("HALT" | "ESPEC") => Operands::Absent,
        Some("PREFIX") => Operands::Prefix,
        Some("BYTE" | "WYDE" | "TETRA" | "OCTA") => Operands::Data,
        Some(word) if is_keyword(word) => Operands::Expressions,
        _ => Operands::Data,
    }
}

/// The smallest piece of an expression.
enum Atom {
    Name,
    Value,
    Char,
    String,
}

impl Atom {
    fn kind(&self) -> Option<TokenKind> {
        match self {
            Atom::Char => Some(TokenKind::Char),
            Atom::String => Some(TokenKind::String),
            Atom::Name | Atom::Value => None,
        }
    }
}

fn digits_end(chars: &Chars, mut i: usize, is_digit: fn(&char) -> bool) -> usize {
    while char_at(chars, i).is_some_and(|c| is_digit(&c)) {
        i += 1;
    }
    i
}

/// The end of the hexadecimal digits at `i`, when there are any.
fn hex_end(chars: &Chars, i: usize) -> Option<usize> {
    let end = digits_end(chars, i, char::is_ascii_hexdigit);
    (end > i).then_some(end)
}

/// The end of the number or local reference at `i`, an ASCII digit.
fn number_end(chars: &Chars, i: usize) -> usize {
    if char_at(chars, i) == Some('0')
        && matches!(char_at(chars, i + 1), Some('x' | 'X'))
        && let Some(end) = hex_end(chars, i + 2)
    {
        return end;
    }
    if matches!(char_at(chars, i + 1), Some('B' | 'F')) && name_continue_end(chars, i + 2).is_none()
    {
        return i + 2;
    }
    digits_end(chars, i, char::is_ascii_digit)
}

/// The index of the `"` that closes the string opening at `i`.
fn closing_quote(chars: &Chars, i: usize) -> Option<usize> {
    let length = chars[i + 1..].iter().position(|&(_, c)| c == '"')?;
    Some(i + 1 + length)
}

/// The end of the string or character constant that opens at `i`. A string
/// with no closing quote takes the rest of the line. A character constant is
/// quote, one character (possibly a quote itself), quote.
fn literal_end(chars: &Chars, i: usize) -> Option<usize> {
    match char_at(chars, i)? {
        '"' => Some(closing_quote(chars, i).map_or(chars.len(), |quote| quote + 1)),
        '\'' => (char_at(chars, i + 2) == Some('\'')).then_some(i + 3),
        _ => None,
    }
}

/// The opening parentheses that never close, in order.
fn unclosed_groups(chars: &Chars) -> Vec<usize> {
    let mut open = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if let Some(end) = literal_end(chars, i) {
            i = end;
            continue;
        }
        match chars[i].1 {
            '(' => open.push(i),
            ')' => {
                open.pop();
            }
            _ => {}
        }
        i += 1;
    }
    open
}

/// The atom at `i` and its end. A string is an atom only in `data`.
fn atom_at(chars: &Chars, i: usize, data: bool) -> Option<(Atom, usize)> {
    match char_at(chars, i)? {
        '@' => Some((Atom::Value, i + 1)),
        '\'' => literal_end(chars, i).map(|end| (Atom::Char, end)),
        '"' if data => closing_quote(chars, i).map(|quote| (Atom::String, quote + 1)),
        '#' => hex_end(chars, i + 1).map(|end| (Atom::Value, end)),
        c if c.is_ascii_digit() => Some((Atom::Value, number_end(chars, i))),
        _ => symbol_end(chars, i).map(|end| (Atom::Name, end)),
    }
}

/// The end of the binary operator at `i`.
fn operator_end(chars: &Chars, i: usize) -> Option<usize> {
    match (char_at(chars, i)?, char_at(chars, i + 1)) {
        ('/', Some('/')) | ('<', Some('<')) | ('>', Some('>')) => Some(i + 2),
        ('*' | '/' | '%' | '&' | '+' | '-' | '|' | '^', _) => Some(i + 1),
        _ => None,
    }
}

fn is_unary_operator(c: char) -> bool {
    matches!(c, '+' | '-' | '~' | '$' | '&')
}

/// Where the next operand starts when an operator links it to the one ending
/// at `i`, and whether the operator stands between blanks. Inside a group
/// blanks are free; outside, an operator takes them on both sides or neither,
/// and `%` and `//` take none.
fn link_at(chars: &Chars, i: usize, grouped: bool) -> Option<(usize, bool)> {
    let at = skip_blanks(chars, i);
    let end = operator_end(chars, at)?;
    let next = skip_blanks(chars, end);
    if grouped {
        return Some((next, false));
    }
    if at == i {
        return Some((end, false));
    }
    let comment_opener = matches!(
        (char_at(chars, at), char_at(chars, at + 1)),
        (Some('%'), _) | (Some('/'), Some('/'))
    );
    (!comment_opener && next > end).then_some((next, true))
}

/// Whether the text at `i` opens with words: a visible letter or digit of any
/// script, `_` or an emoji.
fn opens_with_words(chars: &Chars, i: usize) -> bool {
    char_at(chars, i).is_some_and(|c| c.is_alphanumeric() && !DEFAULT_IGNORABLE_CODE_POINT(c))
        || name_start_end(chars, i).is_some()
}

/// Passes the unary operators and opening parentheses at `i`, styling the
/// registers among them and counting the groups they open into `depth`.
fn scan_openers(
    spans: &mut Vec<Span>,
    chars: &Chars,
    mut i: usize,
    line_len: usize,
    depth: &mut usize,
) -> usize {
    while let Some(c) = char_at(chars, i)
        && (is_unary_operator(c) || c == '(')
    {
        if c == '(' {
            *depth += 1;
        }
        let register_end = digits_end(chars, i + 1, char::is_ascii_digit);
        if c == '$' && register_end > i + 1 {
            push_span(spans, chars, i, register_end, line_len, TokenKind::Register);
        }
        i += 1;
        if *depth > 0 {
            i = skip_blanks(chars, i);
        }
    }
    i
}

/// Passes the parentheses at `i` that close the groups counted in `depth`.
fn close_groups(chars: &Chars, mut i: usize, depth: &mut usize) -> usize {
    while *depth > 0 && char_at(chars, skip_blanks(chars, i)) == Some(')') {
        i = skip_blanks(chars, i) + 1;
        *depth -= 1;
    }
    i
}

/// The end of the longest expression at `i`, styling the strings, character
/// constants and registers it holds, or `None` where no expression starts.
/// A group counts only when complete, and a name with words after it ends the
/// expression before an operator that stands between blanks.
fn scan_expression(
    spans: &mut Vec<Span>,
    chars: &Chars,
    mut i: usize,
    line_len: usize,
    data: bool,
) -> Option<usize> {
    let mut depth = 0;
    let mut spaced = false;
    let mut end = None;
    let mut kept = spans.len();

    loop {
        i = scan_openers(spans, chars, i, line_len, &mut depth);
        let Some((atom, atom_end)) = atom_at(chars, i, data) else {
            break;
        };
        if depth == 0
            && spaced
            && matches!(atom, Atom::Name)
            && opens_with_words(chars, skip_blanks(chars, atom_end))
        {
            break;
        }
        if let Some(kind) = atom.kind() {
            push_span(spans, chars, i, atom_end, line_len, kind);
        }
        i = close_groups(chars, atom_end, &mut depth);
        if depth == 0 {
            end = Some(i);
            kept = spans.len();
        }
        let Some((next, between_blanks)) = link_at(chars, i, depth > 0) else {
            break;
        };
        spaced = between_blanks;
        i = next;
    }

    spans.truncate(kept);
    end
}

/// The end of the prefix at `i`, the text `PREFIX` takes.
fn prefix_end(chars: &Chars, i: usize) -> Option<usize> {
    let opening_end = match char_at(chars, i)? {
        ':' => i + 1,
        _ => name_start_end(chars, i)?,
    };
    Some(qualified_end(chars, opening_end))
}

fn scan_operand(
    spans: &mut Vec<Span>,
    chars: &Chars,
    i: usize,
    line_len: usize,
    operands: Operands,
) -> Option<usize> {
    match operands {
        Operands::Absent => None,
        Operands::Prefix => prefix_end(chars, i),
        Operands::Expressions => scan_expression(spans, chars, i, line_len, false),
        Operands::Data => scan_expression(spans, chars, i, line_len, true),
    }
}

/// Whether the operand at `i`, unary operators aside, is still being typed: a
/// group that never closes, or in a data list a string with no closing quote,
/// which is styled.
fn scan_unfinished(
    spans: &mut Vec<Span>,
    chars: &Chars,
    mut i: usize,
    line_len: usize,
    operands: Operands,
    unclosed: &[usize],
) -> bool {
    let data = match operands {
        Operands::Data => true,
        Operands::Expressions => false,
        Operands::Prefix | Operands::Absent => return false,
    };
    while char_at(chars, i).is_some_and(is_unary_operator) {
        i += 1;
    }
    match char_at(chars, i) {
        Some('(') => unclosed.binary_search(&i).is_ok(),
        Some('"') if data && closing_quote(chars, i).is_none() => {
            push_span(spans, chars, i, chars.len(), line_len, TokenKind::String);
            true
        }
        _ => false,
    }
}

/// The end of the operand at `i`. One still being typed takes the rest of the
/// line.
fn scan_item(
    spans: &mut Vec<Span>,
    chars: &Chars,
    i: usize,
    line_len: usize,
    operands: Operands,
    unclosed: &[usize],
) -> Option<usize> {
    scan_operand(spans, chars, i, line_len, operands).or_else(|| {
        scan_unfinished(spans, chars, i, line_len, operands, unclosed).then_some(chars.len())
    })
}

/// The end of the operand field at `i`: comma-separated operands, blanks
/// beside a comma included. A comma that no operand follows belongs to the
/// field only where it touches the operand before it. `None` where no operand
/// starts.
fn scan_field(
    spans: &mut Vec<Span>,
    chars: &Chars,
    i: usize,
    line_len: usize,
    operands: Operands,
    unclosed: &[usize],
) -> Option<usize> {
    let mut end = scan_item(spans, chars, i, line_len, operands, unclosed)?;
    loop {
        let comma = skip_blanks(chars, end);
        if char_at(chars, comma) != Some(',') {
            return Some(end);
        }
        let next = skip_blanks(chars, comma + 1);
        match scan_item(spans, chars, next, line_len, operands, unclosed) {
            Some(operand_end) => end = operand_end,
            None => return Some(if comma == end { comma + 1 } else { end }),
        }
    }
}

/// The end of the text at `i` that touches a statement: the first `;`, or the
/// first blank outside a string, character constant or group that touches no
/// comma.
fn touching_end(chars: &Chars, mut i: usize) -> usize {
    let n = chars.len();
    let mut depth = 0usize;
    while i < n {
        if let Some(end) = literal_end(chars, i) {
            i = end;
            continue;
        }
        match chars[i].1 {
            ';' => break,
            '(' => {
                depth += 1;
                i += 1;
            }
            ')' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            c if is_blank(c) && depth == 0 => {
                let next = skip_blanks(chars, i);
                let beside_comma =
                    i > 0 && chars[i - 1].1 == ',' || char_at(chars, next) == Some(',');
                if !beside_comma {
                    break;
                }
                i = next;
            }
            _ => i += 1,
        }
    }
    i
}

fn push_comment(spans: &mut Vec<Span>, chars: &Chars, i: usize, line_len: usize) {
    push_span(spans, chars, i, chars.len(), line_len, TokenKind::Comment);
}

/// LABEL, where `label_eligible` and the first word is no keyword, then OP,
/// for the statement that opens at `i`. Returns the index just past the last
/// of them, and OP's text. `None` where no statement opens.
fn scan_label_and_op<'a>(
    spans: &mut Vec<Span>,
    line: &'a str,
    chars: &Chars,
    i: usize,
    label_eligible: bool,
) -> Option<(usize, Option<&'a str>)> {
    let line_len = line.len();
    let text = |start, end| &line[byte_at(chars, start, line_len)..byte_at(chars, end, line_len)];
    let first_end = word_end(chars, i)?;
    let first_word = text(i, first_end);

    if !label_eligible || is_keyword(first_word) {
        let kind = op_kind(first_word);
        push_span(spans, chars, i, first_end, line_len, kind);
        return Some((first_end, Some(first_word)));
    }

    push_span(spans, chars, i, first_end, line_len, TokenKind::Label);
    let op_start = skip_blanks(chars, first_end);
    let Some(op_end) = word_end(chars, op_start) else {
        return Some((first_end, None));
    };
    let op_word = text(op_start, op_end);
    push_span(spans, chars, op_start, op_end, line_len, op_kind(op_word));
    Some((op_end, Some(op_word)))
}

/// Classifies the statement at `start` and what follows it. Returns where the
/// next statement starts, just past its `;`, or `None` once the line is
/// done.
fn scan_statement(
    spans: &mut Vec<Span>,
    line: &str,
    chars: &Chars,
    start: usize,
    label_eligible: bool,
    unclosed: &[usize],
) -> Option<usize> {
    let line_len = line.len();
    let i = skip_blanks(chars, start);
    if i >= chars.len() {
        return None;
    }
    let Some((head_end, op_word)) = scan_label_and_op(spans, line, chars, i, label_eligible) else {
        push_comment(spans, chars, i, line_len);
        return None;
    };

    let field_start = skip_blanks(chars, head_end);
    let operands = operands_of(op_word);
    let field_end = scan_field(spans, chars, field_start, line_len, operands, unclosed);
    let end = field_end.unwrap_or(head_end);
    let at = skip_blanks(chars, end);
    match char_at(chars, at)? {
        ';' => Some(at + 1),
        c if at > end || c == '%' => {
            push_comment(spans, chars, at, line_len);
            None
        }
        _ => {
            let after = skip_blanks(chars, touching_end(chars, at));
            match char_at(chars, after)? {
                ';' => Some(after + 1),
                _ => {
                    push_comment(spans, chars, after, line_len);
                    None
                }
            }
        }
    }
}

/// Classify one line of MMIX source into highlighted spans. Byte offsets are
/// relative to `line` and always fall on `char` boundaries, disjoint and in
/// order.
pub fn classify(line: &str) -> Vec<Span> {
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let indented = chars.first().is_some_and(|&(_, c)| is_blank(c));
    let unclosed = unclosed_groups(&chars);
    let mut spans = Vec::new();
    let mut next = Some(0);
    while let Some(start) = next {
        let label_eligible = start > 0 || !indented;
        next = scan_statement(&mut spans, line, &chars, start, label_eligible, &unclosed);
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span_text<'a>(line: &'a str, span: &Span) -> &'a str {
        &line[span.start..span.end]
    }

    fn assert_disjoint_and_ordered(line: &str, spans: &[Span]) {
        for pair in spans.windows(2) {
            assert!(
                pair[0].end <= pair[1].start,
                "overlapping spans in {line:?}: {spans:?}"
            );
        }
    }

    #[test]
    fn classifies_label_and_string_from_hello_world() {
        let line = r#"Text	BYTE	"Hello world!",10,0"#;
        let spans = classify(line);

        let label = spans
            .iter()
            .find(|s| s.kind == TokenKind::Label)
            .expect("label span");
        assert_eq!(span_text(line, label), "Text");

        let string = spans
            .iter()
            .find(|s| s.kind == TokenKind::String)
            .expect("string span");
        assert_eq!(span_text(line, string), r#""Hello world!""#);
    }

    #[test]
    fn comment_delimiter_inside_a_string_is_not_a_comment() {
        let line = "X\tBYTE\t\"100%\"\t% real comment";
        let spans = classify(line);

        let string = spans
            .iter()
            .find(|s| s.kind == TokenKind::String)
            .expect("string span");
        assert_eq!(span_text(line, string), "\"100%\"");

        let comment = spans
            .iter()
            .find(|s| s.kind == TokenKind::Comment)
            .expect("comment span");
        assert_eq!(span_text(line, comment), "% real comment");
    }

    #[test]
    fn mnemonic_after_label_is_a_keyword() {
        let line = "Main\tLDA\t$255,Text";
        let spans = classify(line);

        assert_eq!(
            spans
                .iter()
                .find(|s| s.kind == TokenKind::Label)
                .map(|s| span_text(line, s)),
            Some("Main")
        );
        assert_eq!(
            spans
                .iter()
                .find(|s| s.kind == TokenKind::Keyword)
                .map(|s| span_text(line, s)),
            Some("LDA")
        );
    }

    #[test]
    fn bare_mnemonic_line_has_no_label() {
        let line = "\tLDA\t\t$255,Text";
        let spans = classify(line);

        assert!(!spans.iter().any(|s| s.kind == TokenKind::Label));
        assert_eq!(
            spans
                .iter()
                .find(|s| s.kind == TokenKind::Keyword)
                .map(|s| span_text(line, s)),
            Some("LDA")
        );
        let register = spans
            .iter()
            .find(|s| s.kind == TokenKind::Register)
            .expect("register span");
        assert_eq!(span_text(line, register), "$255");
    }

    #[test]
    fn char_literal_is_exactly_quote_one_character_quote() {
        // 0.3.13's grammar has no backslash escape: a character constant is
        // always quote, one character, quote -- a bare backslash as the one
        // character forms one, but a four-character sequence like '\n' does
        // not.
        let line = "\tSET\t$2,'\\'";
        let spans = classify(line);
        let char_span = spans
            .iter()
            .find(|s| s.kind == TokenKind::Char)
            .expect("char span");
        assert_eq!(span_text(line, char_span), "'\\'");

        let four_char_line = "\tSET\t$2,'\\n'";
        let spans = classify(four_char_line);
        assert!(
            !spans.iter().any(|s| s.kind == TokenKind::Char),
            "a four-character sequence must not form a char span: {spans:?}"
        );
    }

    #[test]
    fn unterminated_char_literal_emits_no_char_span() {
        // No closing '\'' anywhere on the line: not a valid char_literal
        // per the grammar, so it must not be classified as one, and the
        // spans that are emitted must stay disjoint and in order (the
        // invariant `render_line` depends on). The assembler rejects this
        // line -- Main has no OP directly after it -- so IS reads as part
        // of the trailing remark, not as a keyword.
        let line = "Main' IS 3";
        let spans = classify(line);

        assert!(!spans.iter().any(|s| s.kind == TokenKind::Char));
        assert_disjoint_and_ordered(line, &spans);
        assert_eq!(
            spans
                .iter()
                .map(|s| (s.kind, span_text(line, s)))
                .collect::<Vec<_>>(),
            vec![(TokenKind::Label, "Main"), (TokenKind::Comment, "IS 3")]
        );
    }

    #[test]
    fn jmpb_is_a_recognized_keyword_after_a_label() {
        let line = "Main\tJMPB\tLoop";
        let spans = classify(line);
        assert_eq!(
            spans
                .iter()
                .find(|s| s.kind == TokenKind::Keyword)
                .map(|s| span_text(line, s)),
            Some("JMPB")
        );
        assert!(!spans.iter().any(|s| s.kind == TokenKind::UnknownMnemonic));
    }

    #[test]
    fn unrecognized_mnemonic_right_after_a_label_is_flagged() {
        let line = "Main\tADDD\t$1,$2,$3";
        let spans = classify(line);
        assert_eq!(
            spans
                .iter()
                .find(|s| s.kind == TokenKind::UnknownMnemonic)
                .map(|s| span_text(line, s)),
            Some("ADDD")
        );
    }

    #[test]
    fn unrecognized_word_deep_in_operand_position_is_unstyled() {
        let line = "Main\tSET\t$1,ADDD";
        let spans = classify(line);
        assert!(!spans.iter().any(|s| s.kind == TokenKind::UnknownMnemonic));
        assert!(!spans.iter().any(|s| span_text(line, s) == "ADDD"));
    }

    #[test]
    fn a_string_between_a_label_and_an_unrecognized_word_leaves_it_in_a_remark() {
        // The assembler rejects this line: LABEL, OP, EXPR, remark is a
        // fixed field order, and nothing but a word can fill OP. A string
        // directly after the label leaves OP empty, so EXPR takes over from
        // there and everything past it is a remark.
        let line = r#"Main "foo" ADDD"#;
        let spans = classify(line);
        assert_disjoint_and_ordered(line, &spans);
        assert_eq!(
            spans
                .iter()
                .map(|s| (s.kind, span_text(line, s)))
                .collect::<Vec<_>>(),
            vec![
                (TokenKind::Label, "Main"),
                (TokenKind::String, "\"foo\""),
                (TokenKind::Comment, "ADDD"),
            ]
        );
    }

    #[test]
    fn a_char_literal_between_a_label_and_an_unrecognized_word_leaves_it_in_a_remark() {
        let line = "Main 'a' ADDD";
        let spans = classify(line);
        assert_disjoint_and_ordered(line, &spans);
        assert_eq!(
            spans
                .iter()
                .map(|s| (s.kind, span_text(line, s)))
                .collect::<Vec<_>>(),
            vec![
                (TokenKind::Label, "Main"),
                (TokenKind::Char, "'a'"),
                (TokenKind::Comment, "ADDD"),
            ]
        );
    }

    #[test]
    fn a_register_between_a_label_and_an_unrecognized_word_leaves_it_in_a_remark() {
        let line = "Main $1 ADDD";
        let spans = classify(line);
        assert_disjoint_and_ordered(line, &spans);
        assert_eq!(
            spans
                .iter()
                .map(|s| (s.kind, span_text(line, s)))
                .collect::<Vec<_>>(),
            vec![
                (TokenKind::Label, "Main"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "ADDD"),
            ]
        );
    }

    #[test]
    fn mixs_compare_and_jump_mnemonics_are_neither_keywords_nor_valid_mmixal() {
        // checksmix 0.3.9 dropped `JE`/`JNE`/`JL`/`JG` from the grammar --
        // MIX's compare-and-jump mnemonics, never real MMIXAL, that had
        // entered as aliases of `BZ`/`BNZ`/`BN`/`BP`. KEYWORDS carried all
        // four past that removal, which defeated `UnknownMnemonic` styling
        // for source checksmix now rejects outright. Each case pins both
        // halves: the word is gone from KEYWORDS, and a program that uses
        // it genuinely fails to assemble -- so this fails if either half of
        // the fix is ever undone.
        const CASES: [(&str, &str); 4] = [
            ("JE", "\tLOC\t#100\nMain\tJE\t$1,Main\n"),
            ("JNE", "\tLOC\t#100\nMain\tJNE\t$1,Main\n"),
            ("JL", "\tLOC\t#100\nMain\tJL\t$1,Main\n"),
            ("JG", "\tLOC\t#100\nMain\tJG\t$1,Main\n"),
        ];

        for (word, source) in CASES {
            assert!(
                !KEYWORDS.contains(word),
                "{word} must not be in KEYWORDS -- checksmix 0.3.9 dropped it \
                 from the grammar"
            );
            assert!(
                crate::control::Control::new(source, "drift.mms").is_err(),
                "{word} must fail to assemble -- a program using it is not \
                 valid MMIXAL under checksmix 0.3.9"
            );
        }
    }

    struct HighlightCase {
        line: &'static str,
        spans: &'static [(TokenKind, &'static str)],
        defines_main: bool,
        assembles: bool,
    }

    /// One row per line this module classifies, each measured against
    /// checksmix 1.0.0. `BSPEC` and `ESPEC` are covered by
    /// `bspec_and_espec_are_keywords` below.
    const HIGHLIGHT_CASES: &[HighlightCase] = &[
        // H1
        HighlightCase {
            line: "Main\tSET\t$1,2 set it",
            spans: &[
                (TokenKind::Label, "Main"),
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "set it"),
            ],
            defines_main: true,
            assembles: true,
        },
        // H2
        HighlightCase {
            line: "Main\tSETL\t$1,2 note % x; INCL $1,5",
            spans: &[
                (TokenKind::Label, "Main"),
                (TokenKind::Keyword, "SETL"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "note % x; INCL $1,5"),
            ],
            defines_main: true,
            assembles: true,
        },
        // H3
        HighlightCase {
            line: "Main\tSETL\t$1,2 % x; INCL $1,5",
            spans: &[
                (TokenKind::Label, "Main"),
                (TokenKind::Keyword, "SETL"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "% x; INCL $1,5"),
            ],
            defines_main: true,
            assembles: true,
        },
        // H4
        HighlightCase {
            line: "\tSET\t$1, 5 remark!!!!",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "remark!!!!"),
            ],
            defines_main: false,
            assembles: true,
        },
        // H5
        HighlightCase {
            line: "\tset\t$1,2",
            spans: &[
                (TokenKind::UnknownMnemonic, "set"),
                (TokenKind::Register, "$1"),
            ],
            defines_main: false,
            assembles: false,
        },
        // H6
        HighlightCase {
            line: "Main\tset\t$1,2",
            spans: &[
                (TokenKind::Label, "Main"),
                (TokenKind::UnknownMnemonic, "set"),
                (TokenKind::Register, "$1"),
            ],
            defines_main: true,
            assembles: false,
        },
        // H7
        HighlightCase {
            line: "* note; INCL $1,5",
            spans: &[(TokenKind::Comment, "* note; INCL $1,5")],
            defines_main: false,
            assembles: true,
        },
        // H8
        HighlightCase {
            line: "2H\tSET\t$1,2",
            spans: &[
                (TokenKind::Label, "2H"),
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
            ],
            defines_main: false,
            assembles: true,
        },
        // H9
        HighlightCase {
            line: ":Main\tSET\t$1,2",
            spans: &[
                (TokenKind::Label, ":Main"),
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
            ],
            defines_main: true,
            assembles: true,
        },
        // H10
        HighlightCase {
            line: "Main\tSET\t$1,'''",
            spans: &[
                (TokenKind::Label, "Main"),
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Char, "'''"),
            ],
            defines_main: true,
            assembles: true,
        },
        // H11
        HighlightCase {
            line: "\tSET\t$2,'\\'",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$2"),
                (TokenKind::Char, "'\\'"),
            ],
            defines_main: false,
            assembles: true,
        },
        // H12
        HighlightCase {
            line: "\tLOCAL\t$40",
            spans: &[(TokenKind::Keyword, "LOCAL"), (TokenKind::Register, "$40")],
            defines_main: false,
            assembles: true,
        },
        // H13
        HighlightCase {
            line: "\t.BYTE\t1,2,3",
            spans: &[(TokenKind::Comment, ".BYTE\t1,2,3")],
            defines_main: false,
            assembles: true,
        },
        // H14
        HighlightCase {
            line: "Main\tdebug \"hi\"",
            spans: &[
                (TokenKind::Label, "Main"),
                (TokenKind::UnknownMnemonic, "debug"),
                (TokenKind::String, "\"hi\""),
            ],
            defines_main: true,
            assembles: false,
        },
        // H15
        HighlightCase {
            line: "Main\tDEBUG \"hi\"",
            spans: &[
                (TokenKind::Label, "Main"),
                (TokenKind::UnknownMnemonic, "DEBUG"),
                (TokenKind::String, "\"hi\""),
            ],
            defines_main: true,
            assembles: false,
        },
        // H16
        HighlightCase {
            line: "Main\tSETL\t$1,2;Foo INCL $1,5",
            spans: &[
                (TokenKind::Label, "Main"),
                (TokenKind::Keyword, "SETL"),
                (TokenKind::Register, "$1"),
                (TokenKind::Label, "Foo"),
                (TokenKind::Keyword, "INCL"),
                (TokenKind::Register, "$1"),
            ],
            defines_main: true,
            assembles: true,
        },
        // H17
        HighlightCase {
            line: "\tBYTE\t\";\",1",
            spans: &[(TokenKind::Keyword, "BYTE"), (TokenKind::String, "\";\"")],
            defines_main: false,
            assembles: true,
        },
        // H18
        HighlightCase {
            line: "Main\tSET\t$1,7%4",
            spans: &[
                (TokenKind::Label, "Main"),
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
            ],
            defines_main: true,
            assembles: true,
        },
        // H19
        HighlightCase {
            line: "X\tBYTE\t\"100%\"\t% real comment",
            spans: &[
                (TokenKind::Label, "X"),
                (TokenKind::Keyword, "BYTE"),
                (TokenKind::String, "\"100%\""),
                (TokenKind::Comment, "% real comment"),
            ],
            defines_main: false,
            assembles: true,
        },
        // H20
        HighlightCase {
            line: "Main\tSETL\t$1,2 #zz; INCL $1,5",
            spans: &[
                (TokenKind::Label, "Main"),
                (TokenKind::Keyword, "SETL"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "#zz; INCL $1,5"),
            ],
            defines_main: true,
            assembles: true,
        },
        // H21: a `%` where EXPR would start is an empty EXPR immediately
        // followed by a remark, so the `;` and everything past it are dead
        // text, not a second statement.
        HighlightCase {
            line: "\tSWYM\t% note; INCL $1,5",
            spans: &[
                (TokenKind::Keyword, "SWYM"),
                (TokenKind::Comment, "% note; INCL $1,5"),
            ],
            defines_main: false,
            assembles: true,
        },
        // H22
        HighlightCase {
            line: "Foo\t% entry; INCL $1,5",
            spans: &[
                (TokenKind::Label, "Foo"),
                (TokenKind::Comment, "% entry; INCL $1,5"),
            ],
            defines_main: false,
            assembles: true,
        },
        // H23: LABEL with no OP word at all -- the rest of the line is a
        // remark from the very first character after the label.
        HighlightCase {
            line: "Main\t% entry point",
            spans: &[
                (TokenKind::Label, "Main"),
                (TokenKind::Comment, "% entry point"),
            ],
            defines_main: true,
            assembles: true,
        },
        HighlightCase {
            line: "  ; SET $1,5",
            spans: &[(TokenKind::Comment, "; SET $1,5")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "→x SET $1,5",
            spans: &[(TokenKind::Comment, "→x SET $1,5")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "❤ SET $1,5",
            spans: &[(TokenKind::Comment, "❤ SET $1,5")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "döngü SET $1,5",
            spans: &[
                (TokenKind::Label, "döngü"),
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "循环\tSET\t$1,5",
            spans: &[
                (TokenKind::Label, "循环"),
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "👩\u{200D}💻 SET $1,5",
            spans: &[
                (TokenKind::Label, "👩\u{200D}💻"),
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "❤\u{FE0F} SET $1,5",
            spans: &[
                (TokenKind::Label, "❤\u{FE0F}"),
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,5 load five; SET $2,6",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "load five; SET $2,6"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,5 ;; SET $2,6",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "; SET $2,6"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,5 ; SET $2,6",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$2"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "Loop // top; SET $2,6",
            spans: &[
                (TokenKind::Label, "Loop"),
                (TokenKind::Comment, "// top; SET $2,6"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "Loop # top",
            spans: &[(TokenKind::Label, "Loop"), (TokenKind::Comment, "# top")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "Loop ; SET $1,5",
            spans: &[
                (TokenKind::Label, "Loop"),
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "SETUP - note",
            spans: &[(TokenKind::Label, "SETUP"), (TokenKind::Comment, "- note")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "Loop → top",
            spans: &[(TokenKind::Label, "Loop"), (TokenKind::Comment, "→ top")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tHALT 5 words",
            spans: &[
                (TokenKind::Keyword, "HALT"),
                (TokenKind::Comment, "5 words"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tPOP - 3",
            spans: &[(TokenKind::Keyword, "POP"), (TokenKind::Comment, "- 3")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tTRAP // x",
            spans: &[(TokenKind::Keyword, "TRAP"), (TokenKind::Comment, "// x")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,1 + $2",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Register, "$2"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,2 + 3 % sum",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "% sum"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,5 - done here",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "- done here"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,5 +",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "+"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,(5 & Base) ok",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "ok"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,5 - (see below)",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "- (see below)"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,5 - (3) words",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "words"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tBYTE \"é\" + 1 rest",
            spans: &[
                (TokenKind::Keyword, "BYTE"),
                (TokenKind::String, r#""é""#),
                (TokenKind::Comment, "rest"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tBYTE \"a;b % c // d\" text",
            spans: &[
                (TokenKind::Keyword, "BYTE"),
                (TokenKind::String, r#""a;b % c // d""#),
                (TokenKind::Comment, "text"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,5 - \"see\"",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, r#"- "see""#),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tTRAP 0, Halt, 0 done",
            spans: &[(TokenKind::Keyword, "TRAP"), (TokenKind::Comment, "done")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tBYTE 1 + , 2",
            spans: &[(TokenKind::Keyword, "BYTE"), (TokenKind::Comment, "+ , 2")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,a - b",
            spans: &[(TokenKind::Keyword, "SET"), (TokenKind::Register, "$1")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,a - b then",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "- b then"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tPREFIX Foo: note",
            spans: &[(TokenKind::Keyword, "PREFIX"), (TokenKind::Comment, "note")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tLDA\t6,X(1:3)",
            spans: &[(TokenKind::Keyword, "LDA")],
            defines_main: false,
            assembles: false,
        },
        HighlightCase {
            line: "\tPOP 0 ,; SET $2,6",
            spans: &[
                (TokenKind::Keyword, "POP"),
                (TokenKind::Comment, ",; SET $2,6"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,5%; SET $2,6",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "%; SET $2,6"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tBYTE \"Hello wor",
            spans: &[
                (TokenKind::Keyword, "BYTE"),
                (TokenKind::String, "\"Hello wor"),
            ],
            defines_main: false,
            assembles: false,
        },
        HighlightCase {
            line: "Text\tBYTE 1, \"abc",
            spans: &[
                (TokenKind::Label, "Text"),
                (TokenKind::Keyword, "BYTE"),
                (TokenKind::String, "\"abc"),
            ],
            defines_main: false,
            assembles: false,
        },
        HighlightCase {
            line: "\tLDA $1, (Base + 8",
            spans: &[(TokenKind::Keyword, "LDA"), (TokenKind::Register, "$1")],
            defines_main: false,
            assembles: false,
        },
        HighlightCase {
            line: "\tSET $1, -($2 + 3",
            spans: &[(TokenKind::Keyword, "SET"), (TokenKind::Register, "$1")],
            defines_main: false,
            assembles: false,
        },
        HighlightCase {
            line: "\tBYTE (\")\" + 1",
            spans: &[(TokenKind::Keyword, "BYTE")],
            defines_main: false,
            assembles: false,
        },
        HighlightCase {
            line: "\tSET $1,5 - (see below",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "- (see below"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tBYTE 1 + \"see",
            spans: &[
                (TokenKind::Keyword, "BYTE"),
                (TokenKind::Comment, "+ \"see"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tTRAP \"x",
            spans: &[(TokenKind::Keyword, "TRAP"), (TokenKind::Comment, "\"x")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tPOP (a b)",
            spans: &[(TokenKind::Keyword, "POP"), (TokenKind::Comment, "(a b)")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tLOC @ align",
            spans: &[(TokenKind::Keyword, "LOC"), (TokenKind::Comment, "align")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tTETRA -1 & #ff low",
            spans: &[(TokenKind::Keyword, "TETRA"), (TokenKind::Comment, "low")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tBYTE &$2 number",
            spans: &[
                (TokenKind::Keyword, "BYTE"),
                (TokenKind::Register, "$2"),
                (TokenKind::Comment, "number"),
            ],
            defines_main: false,
            assembles: false,
        },
        HighlightCase {
            line: "\tOCTA ~0 | 1 << 4 ^ 0x2 all",
            spans: &[(TokenKind::Keyword, "OCTA"), (TokenKind::Comment, "all")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tWYDE \"ab\" text",
            spans: &[
                (TokenKind::Keyword, "WYDE"),
                (TokenKind::String, "\"ab\""),
                (TokenKind::Comment, "text"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "2H\tSWYM; JMP 2B + 4 back",
            spans: &[
                (TokenKind::Label, "2H"),
                (TokenKind::Keyword, "SWYM"),
                (TokenKind::Keyword, "JMP"),
                (TokenKind::Comment, "back"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,5 // three",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "// three"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,5 +3",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "+3"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,0x2 + 1 up",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "up"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tPREFIX :",
            spans: &[(TokenKind::Keyword, "PREFIX")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,5; Foo INCL $1,5",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Label, "Foo"),
                (TokenKind::Keyword, "INCL"),
                (TokenKind::Register, "$1"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,5 - see 🎉",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "- see 🎉"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "x1\u{FE0F}\u{20E3} SWYM",
            spans: &[
                (TokenKind::Label, "x1\u{FE0F}\u{20E3}"),
                (TokenKind::Keyword, "SWYM"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "✌🏽 SWYM",
            spans: &[(TokenKind::Label, "✌🏽"), (TokenKind::Keyword, "SWYM")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tHALT% stop",
            spans: &[(TokenKind::Keyword, "HALT"), (TokenKind::Comment, "% stop")],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,(5 + 3 ) ok",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "ok"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,( 5 - $2 ) up",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Register, "$2"),
                (TokenKind::Comment, "up"),
            ],
            defines_main: false,
            assembles: false,
        },
        HighlightCase {
            line: "\tLDA\t6,X(1: 3)",
            spans: &[(TokenKind::Keyword, "LDA")],
            defines_main: false,
            assembles: false,
        },
        HighlightCase {
            line: "\tLDA\t6,X(1:3) , 2",
            spans: &[(TokenKind::Keyword, "LDA")],
            defines_main: false,
            assembles: false,
        },
        HighlightCase {
            line: "\tSET $1,5\"a b\"",
            spans: &[(TokenKind::Keyword, "SET"), (TokenKind::Register, "$1")],
            defines_main: false,
            assembles: false,
        },
        HighlightCase {
            line: "\tSET $1,($2 + 3",
            spans: &[(TokenKind::Keyword, "SET"), (TokenKind::Register, "$1")],
            defines_main: false,
            assembles: false,
        },
        HighlightCase {
            line: "\tSET $1,Foo:Bar + 1",
            spans: &[(TokenKind::Keyword, "SET"), (TokenKind::Register, "$1")],
            defines_main: false,
            assembles: false,
        },
        HighlightCase {
            line: "\tSET $1,5, // x",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "// x"),
            ],
            defines_main: false,
            assembles: false,
        },
        HighlightCase {
            line: "\tSET $1,+$2 one",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Register, "$2"),
                (TokenKind::Comment, "one"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,8 >> 1 * 3 / 2 up",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "up"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,1//2>>60 + 3 up",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "up"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tTETRA \"ab\" text",
            spans: &[
                (TokenKind::Keyword, "TETRA"),
                (TokenKind::String, "\"ab\""),
                (TokenKind::Comment, "text"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tOCTA \"ab\" text",
            spans: &[
                (TokenKind::Keyword, "OCTA"),
                (TokenKind::String, "\"ab\""),
                (TokenKind::Comment, "text"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "👩\u{200D}❤\u{200D}👨 SWYM",
            spans: &[
                (TokenKind::Label, "👩\u{200D}❤\u{200D}👨"),
                (TokenKind::Keyword, "SWYM"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "🏴\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F} SWYM",
            spans: &[
                (
                    TokenKind::Label,
                    "🏴\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}",
                ),
                (TokenKind::Keyword, "SWYM"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1, (5 % 3) ok",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "ok"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,5 - note 2 self",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "- note 2 self"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1, a words",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "words"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "\tSET $1,5x; SWYM",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Keyword, "SWYM"),
            ],
            defines_main: false,
            assembles: false,
        },
        HighlightCase {
            line: "\tSET $1, :a up",
            spans: &[
                (TokenKind::Keyword, "SET"),
                (TokenKind::Register, "$1"),
                (TokenKind::Comment, "up"),
            ],
            defines_main: false,
            assembles: true,
        },
        HighlightCase {
            line: "x:y SWYM",
            spans: &[(TokenKind::Label, "x:y"), (TokenKind::Keyword, "SWYM")],
            defines_main: false,
            assembles: true,
        },
    ];

    /// A program that holds `line`, the symbols the rows name and, unless
    /// `defines_main`, an entry point.
    fn program(line: &str, defines_main: bool) -> String {
        let entry = if defines_main { "" } else { "Main\tSWYM\n" };
        format!("Base\tIS\t3\na\tIS\t9\nb\tIS\t4\n\tLOC\t#100\n{entry}{line}\n\tTRAP\t0,:Halt,0\n")
    }

    fn object_code(source: &str) -> Option<Vec<(u64, u8)>> {
        let control = crate::control::Control::new(source, "highlight.mms").ok()?;
        Some(control.machine().loaded_extent().collect())
    }

    /// Each row asserts its spans, in order, and its Assembles cell through
    /// `Control::new`, wrapping the line in a minimal program so it can
    /// assemble on its own.
    #[test]
    fn highlight_table_matches_checksmix_1_0_0() {
        for case in HIGHLIGHT_CASES {
            let spans = classify(case.line);
            assert_disjoint_and_ordered(case.line, &spans);
            let actual: Vec<(TokenKind, &str)> = spans
                .iter()
                .map(|s| (s.kind, span_text(case.line, s)))
                .collect();
            assert_eq!(actual, case.spans, "line: {:?}", case.line);

            let source = program(case.line, case.defines_main);
            assert_eq!(
                object_code(&source).is_some(),
                case.assembles,
                "assembles mismatch for line {:?}\nsource:\n{source}",
                case.line
            );
        }
    }

    #[test]
    fn the_assembler_ignores_what_a_row_shows_as_comment() {
        const READ_AS_CODE: &str = "\tSET $1,a - b then";

        let commented = HIGHLIGHT_CASES
            .iter()
            .filter(|case| case.assembles && case.line != READ_AS_CODE)
            .filter_map(|case| {
                let comment = classify(case.line)
                    .into_iter()
                    .find(|s| s.kind == TokenKind::Comment)?;
                Some((case, &case.line[..comment.start]))
            });

        for (case, cut) in commented {
            let whole = object_code(&program(case.line, case.defines_main));
            let without = object_code(&program(cut, case.defines_main));
            assert!(whole.is_some(), "line: {:?}", case.line);
            assert_eq!(without, whole, "line: {:?} cut to {cut:?}", case.line);
        }
    }

    #[test]
    fn classify_returns_on_any_depth_of_nesting() {
        const DEPTH: usize = 100_000;
        let open = "(".repeat(DEPTH);
        let close = ")".repeat(DEPTH);
        let operands = [open.clone(), "-".repeat(DEPTH), format!("{open}1{close}")];

        for operand in operands {
            let line = format!("\tSET $1,{operand}");
            let spans = classify(&line);
            let actual: Vec<(TokenKind, &str)> = spans
                .iter()
                .map(|s| (s.kind, span_text(&line, s)))
                .collect();
            assert_eq!(
                actual,
                [(TokenKind::Keyword, "SET"), (TokenKind::Register, "$1")]
            );
        }
    }

    #[test]
    fn bspec_and_espec_are_keywords() {
        let bspec_source = "\tLOC\t#100\nMain\tSWYM\n\tBSPEC\t5\n\tESPEC\n\tTRAP\t0,Halt,0\n";
        assert!(
            crate::control::Control::new(bspec_source, "bspec.mms").is_ok(),
            "BSPEC 5 / ESPEC must assemble"
        );

        let bspec_line = "\tBSPEC\t5";
        let spans = classify(bspec_line);
        assert_eq!(
            spans
                .iter()
                .find(|s| s.kind == TokenKind::Keyword)
                .map(|s| span_text(bspec_line, s)),
            Some("BSPEC")
        );

        // ESPEC takes no EXPR: text after it is a remark. A bare ESPEC
        // needs a matching BSPEC in scope to assemble at all -- an
        // assembler-level check, not a grammar one, so the fixture opens
        // one first.
        let espec_line = "ESPEC close it";
        let espec_source =
            format!("\tLOC\t#100\nMain\tSWYM\n\tBSPEC\t5\n{espec_line}\n\tTRAP\t0,Halt,0\n");
        assert!(
            crate::control::Control::new(&espec_source, "espec.mms").is_ok(),
            "ESPEC close it must assemble after a matching BSPEC"
        );
        let spans = classify(espec_line);
        assert_disjoint_and_ordered(espec_line, &spans);
        assert_eq!(
            spans
                .iter()
                .map(|s| (s.kind, span_text(espec_line, s)))
                .collect::<Vec<_>>(),
            vec![
                (TokenKind::Keyword, "ESPEC"),
                (TokenKind::Comment, "close it"),
            ]
        );
    }
}
