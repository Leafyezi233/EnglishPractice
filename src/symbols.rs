//! English punctuation and symbol catalog.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SymbolEntry {
    pub symbol: &'static str,
    pub canonical_name: &'static str,
}

pub const SYMBOLS: &[SymbolEntry] = &[
    SymbolEntry { symbol: ",", canonical_name: "comma" },
    SymbolEntry { symbol: ".", canonical_name: "period" },
    SymbolEntry { symbol: "?", canonical_name: "question mark" },
    SymbolEntry { symbol: "!", canonical_name: "exclamation point" },
    SymbolEntry { symbol: ";", canonical_name: "semicolon" },
    SymbolEntry { symbol: ":", canonical_name: "colon" },
    SymbolEntry { symbol: "'", canonical_name: "apostrophe" },
    SymbolEntry { symbol: "\"", canonical_name: "quotation mark" },
    SymbolEntry { symbol: "(", canonical_name: "left parenthesis" },
    SymbolEntry { symbol: ")", canonical_name: "right parenthesis" },
    SymbolEntry { symbol: "[", canonical_name: "left bracket" },
    SymbolEntry { symbol: "]", canonical_name: "right bracket" },
    SymbolEntry { symbol: "{", canonical_name: "left brace" },
    SymbolEntry { symbol: "}", canonical_name: "right brace" },
    SymbolEntry { symbol: "<", canonical_name: "less-than sign" },
    SymbolEntry { symbol: ">", canonical_name: "greater-than sign" },
    SymbolEntry { symbol: "_", canonical_name: "underscore" },
    SymbolEntry { symbol: "-", canonical_name: "hyphen" },
    SymbolEntry { symbol: "–", canonical_name: "en dash" },
    SymbolEntry { symbol: "—", canonical_name: "em dash" },
    SymbolEntry { symbol: "=", canonical_name: "equals sign" },
    SymbolEntry { symbol: "+", canonical_name: "plus sign" },
    SymbolEntry { symbol: "\\", canonical_name: "backslash" },
    SymbolEntry { symbol: "|", canonical_name: "vertical bar" },
    SymbolEntry { symbol: "/", canonical_name: "slash" },
    SymbolEntry { symbol: "*", canonical_name: "asterisk" },
    SymbolEntry { symbol: "&", canonical_name: "ampersand" },
    SymbolEntry { symbol: "@", canonical_name: "at sign" },
    SymbolEntry { symbol: "#", canonical_name: "number sign" },
    SymbolEntry { symbol: "$", canonical_name: "dollar sign" },
    SymbolEntry { symbol: "%", canonical_name: "percent sign" },
    SymbolEntry { symbol: "^", canonical_name: "caret" },
    SymbolEntry { symbol: "~", canonical_name: "tilde" },
    SymbolEntry { symbol: "`", canonical_name: "backtick" },
];

pub fn canonical_name_for(symbol: &str) -> Option<&'static str> {
    SYMBOLS
        .iter()
        .find(|entry| entry.symbol == symbol)
        .map(|entry| entry.canonical_name)
}
