//! English punctuation and symbol catalog.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SymbolEntry {
    pub symbol: &'static str,
    pub canonical_name: &'static str,
    pub aliases: &'static [&'static str],
}

const fn symbol(
    symbol: &'static str,
    canonical_name: &'static str,
    aliases: &'static [&'static str],
) -> SymbolEntry {
    SymbolEntry {
        symbol,
        canonical_name,
        aliases,
    }
}

pub const SYMBOLS: &[SymbolEntry] = &[
    symbol(",", "comma", &[]),
    symbol(".", "period", &["full stop", "dot", "point"]),
    symbol(
        "?",
        "question mark",
        &["interrogation mark", "interrogation point"],
    ),
    symbol("!", "exclamation point", &["exclamation mark", "bang"]),
    symbol(";", "semicolon", &["semi colon"]),
    symbol(":", "colon", &[]),
    symbol(
        "'",
        "apostrophe",
        &["single quote", "single quotation mark"],
    ),
    symbol(
        "\"",
        "quotation mark",
        &[
            "double quote",
            "double quotation mark",
            "quote",
            "quotes",
            "speech mark",
        ],
    ),
    symbol(
        "(",
        "left parenthesis",
        &[
            "open parenthesis",
            "opening parenthesis",
            "left paren",
            "open paren",
            "left round bracket",
            "open round bracket",
        ],
    ),
    symbol(
        ")",
        "right parenthesis",
        &[
            "close parenthesis",
            "closing parenthesis",
            "right paren",
            "close paren",
            "right round bracket",
            "close round bracket",
        ],
    ),
    symbol(
        "[",
        "left bracket",
        &[
            "left square bracket",
            "open bracket",
            "opening bracket",
            "open square bracket",
            "opening square bracket",
        ],
    ),
    symbol(
        "]",
        "right bracket",
        &[
            "right square bracket",
            "close bracket",
            "closing bracket",
            "close square bracket",
            "closing square bracket",
        ],
    ),
    symbol(
        "{",
        "left brace",
        &[
            "left curly brace",
            "left curly bracket",
            "open brace",
            "opening brace",
            "open curly brace",
            "open curly bracket",
        ],
    ),
    symbol(
        "}",
        "right brace",
        &[
            "right curly brace",
            "right curly bracket",
            "close brace",
            "closing brace",
            "close curly brace",
            "close curly bracket",
        ],
    ),
    symbol(
        "<",
        "less-than sign",
        &["less than", "left angle bracket", "open angle bracket"],
    ),
    symbol(
        ">",
        "greater-than sign",
        &["greater than", "right angle bracket", "close angle bracket"],
    ),
    symbol("_", "underscore", &["low line", "underbar"]),
    // Do not accept bare "dash" locally: it doesn't distinguish the three lengths.
    symbol("-", "hyphen", &["minus", "minus sign", "hyphen-minus"]),
    symbol("–", "en dash", &["endash", "n dash"]),
    symbol("—", "em dash", &["emdash", "m dash"]),
    symbol("=", "equals sign", &["equal sign", "equals", "equal"]),
    symbol("+", "plus sign", &["plus", "addition sign"]),
    symbol("\\", "backslash", &["back slash", "reverse solidus"]),
    symbol(
        "|",
        "vertical bar",
        &["pipe", "pipe symbol", "vertical line"],
    ),
    symbol(
        "/",
        "slash",
        &["forward slash", "solidus", "virgule", "stroke"],
    ),
    symbol("*", "asterisk", &["star", "multiplication sign"]),
    symbol("&", "ampersand", &["and sign"]),
    symbol("@", "at sign", &["at symbol", "commercial at"]),
    symbol(
        "#",
        "number sign",
        &[
            "hash",
            "hash sign",
            "hashtag",
            "pound",
            "pound sign",
            "octothorpe",
        ],
    ),
    symbol("$", "dollar sign", &["dollar"]),
    symbol(
        "%",
        "percent sign",
        &["percent", "percentage sign", "percentage"],
    ),
    symbol("^", "caret", &["circumflex", "circumflex accent", "hat"]),
    symbol("~", "tilde", &["swung dash", "squiggle"]),
    symbol(
        "`",
        "backtick",
        &["grave accent", "backquote", "back quote", "grave"],
    ),
];

pub(crate) fn symbol_entry_for(symbol: &str) -> Option<&'static SymbolEntry> {
    SYMBOLS.iter().find(|entry| entry.symbol == symbol)
}

pub fn canonical_name_for(symbol: &str) -> Option<&'static str> {
    symbol_entry_for(symbol).map(|entry| entry.canonical_name)
}
