//! LaTeX to Unicode text, for terminals that cannot show the rendered bitmaps.
//!
//! `to_inline` produces one line suitable for flowing inside prose; `to_block`
//! produces a multi-row layout (stacked fractions, limits above and below big
//! operators, radical bars, tall delimiters, aligned grids). Neither function
//! can panic or loop on malformed input: nesting depth, macro expansions and
//! rendering recursion are all bounded, and unknown commands degrade to their
//! name without the backslash.

use std::collections::HashMap;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const MAX_DEPTH: usize = 48;
const MAX_MACRO_EXPANSIONS: usize = 400;

pub fn to_inline(source: &str) -> String {
    let node = Parser::parse(source);
    let renderer = Renderer;
    let bx = renderer.render(&node, Cx { block: false, compact: false }, 0);
    bx.rows.join(" ")
}

pub fn to_block(source: &str) -> Vec<String> {
    let node = Parser::parse(source);
    let renderer = Renderer;
    let bx = renderer.render(&node, Cx { block: true, compact: false }, 0);
    let mut rows = bx.rows;
    while rows.last().is_some_and(|row| row.trim().is_empty()) && rows.len() > 1 {
        rows.pop();
    }
    while rows.first().is_some_and(|row| row.trim().is_empty()) && rows.len() > 1 {
        rows.remove(0);
    }
    if rows.is_empty() {
        rows.push(String::new());
    }
    rows
}

/// Greedy word wrap by terminal cell width; over-long words are split.
pub fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut rows = Vec::new();
    let mut current = String::new();
    let mut current_width = 0usize;
    for word in text.split_whitespace() {
        let word_width = word.width();
        if current_width > 0 && current_width + 1 + word_width <= width {
            current.push(' ');
            current.push_str(word);
            current_width += 1 + word_width;
            continue;
        }
        if current_width > 0 {
            rows.push(std::mem::take(&mut current));
            current_width = 0;
        }
        if word_width <= width {
            current.push_str(word);
            current_width = word_width;
            continue;
        }
        for character in word.chars() {
            let character_width = character.width().unwrap_or(0);
            if current_width + character_width > width && current_width > 0 {
                rows.push(std::mem::take(&mut current));
                current_width = 0;
            }
            current.push(character);
            current_width += character_width;
        }
    }
    if !current.is_empty() || rows.is_empty() {
        rows.push(current);
    }
    rows
}

pub fn display_width(text: &str) -> usize {
    text.width()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Ord,
    Bin,
    Rel,
    Punct,
    Open,
    Close,
    Op,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum GridKind {
    Matrix,
    Cases,
    Align,
    Gathered,
}

#[derive(Clone, Debug)]
struct Grid {
    rows: Vec<Vec<Node>>,
    left: String,
    right: String,
    kind: GridKind,
}

#[derive(Clone, Debug)]
enum Node {
    Atom(String, Kind),
    Raw(String),
    Space(usize),
    Seq(Vec<Node>),
    Script { base: Box<Node>, sub: Option<Box<Node>>, sup: Option<Box<Node>> },
    Frac(Box<Node>, Box<Node>),
    Binom(Box<Node>, Box<Node>),
    Sqrt { index: Option<Box<Node>>, body: Box<Node> },
    BigOp { text: String, limits: bool },
    Accent { body: Box<Node>, mark: char, all: bool },
    Delimited { left: String, body: Box<Node>, right: String },
    Grid(Grid),
    Break,
    Amp,
}

// ---------------------------------------------------------------------------
// Symbol tables
// ---------------------------------------------------------------------------

fn symbol(name: &str) -> Option<(&'static str, Kind)> {
    use Kind::*;
    Some(match name {
        "alpha" => ("α", Ord),
        "beta" => ("β", Ord),
        "gamma" => ("γ", Ord),
        "delta" => ("δ", Ord),
        "epsilon" => ("ϵ", Ord),
        "varepsilon" => ("ε", Ord),
        "zeta" => ("ζ", Ord),
        "eta" => ("η", Ord),
        "theta" => ("θ", Ord),
        "vartheta" => ("ϑ", Ord),
        "iota" => ("ι", Ord),
        "kappa" => ("κ", Ord),
        "varkappa" => ("ϰ", Ord),
        "lambda" => ("λ", Ord),
        "mu" => ("μ", Ord),
        "nu" => ("ν", Ord),
        "xi" => ("ξ", Ord),
        "omicron" => ("ο", Ord),
        "pi" => ("π", Ord),
        "varpi" => ("ϖ", Ord),
        "rho" => ("ρ", Ord),
        "varrho" => ("ϱ", Ord),
        "sigma" => ("σ", Ord),
        "varsigma" => ("ς", Ord),
        "tau" => ("τ", Ord),
        "upsilon" => ("υ", Ord),
        "phi" => ("φ", Ord),
        "varphi" => ("ϕ", Ord),
        "chi" => ("χ", Ord),
        "psi" => ("ψ", Ord),
        "omega" => ("ω", Ord),
        "Gamma" => ("Γ", Ord),
        "Delta" => ("Δ", Ord),
        "Theta" => ("Θ", Ord),
        "Lambda" => ("Λ", Ord),
        "Xi" => ("Ξ", Ord),
        "Pi" => ("Π", Ord),
        "Sigma" => ("Σ", Ord),
        "Upsilon" => ("Υ", Ord),
        "Phi" => ("Φ", Ord),
        "Psi" => ("Ψ", Ord),
        "Omega" => ("Ω", Ord),
        "infty" => ("∞", Ord),
        "partial" => ("∂", Ord),
        "nabla" => ("∇", Ord),
        "forall" => ("∀", Ord),
        "exists" => ("∃", Ord),
        "nexists" => ("∄", Ord),
        "emptyset" | "varnothing" => ("∅", Ord),
        "neg" | "lnot" => ("¬", Ord),
        "top" => ("⊤", Ord),
        "bot" => ("⊥", Ord),
        "angle" => ("∠", Ord),
        "measuredangle" => ("∡", Ord),
        "triangle" => ("△", Ord),
        "square" | "Box" => ("□", Ord),
        "blacksquare" => ("■", Ord),
        "checkmark" => ("✓", Ord),
        "prime" => ("′", Ord),
        "hbar" | "hslash" => ("ℏ", Ord),
        "ell" => ("ℓ", Ord),
        "Re" => ("ℜ", Ord),
        "Im" => ("ℑ", Ord),
        "aleph" => ("ℵ", Ord),
        "beth" => ("ℶ", Ord),
        "wp" => ("℘", Ord),
        "imath" => ("ı", Ord),
        "jmath" => ("ȷ", Ord),
        "degree" => ("°", Ord),
        "cdots" | "dotsb" | "dotsc" => ("⋯", Ord),
        "ldots" | "dots" | "dotsm" | "dotso" | "mathellipsis" => ("…", Ord),
        "vdots" => ("⋮", Ord),
        "ddots" => ("⋱", Ord),
        "therefore" => ("∴", Ord),
        "because" => ("∵", Ord),
        "S" => ("§", Ord),
        "P" => ("¶", Ord),
        "copyright" => ("©", Ord),
        "dag" | "dagger" => ("†", Bin),
        "ddag" | "ddagger" => ("‡", Bin),
        "pounds" => ("£", Ord),
        "backslash" => ("\\", Ord),
        "%" => ("%", Ord),
        "&" => ("&", Ord),
        "$" => ("$", Ord),
        "#" => ("#", Ord),
        "_" => ("_", Ord),
        "{" | "lbrace" => ("{", Open),
        "}" | "rbrace" => ("}", Close),
        "lbrack" => ("[", Open),
        "rbrack" => ("]", Close),
        "|" | "Vert" | "lVert" | "rVert" => ("‖", Ord),
        "vert" | "lvert" | "rvert" => ("|", Ord),
        "langle" => ("⟨", Open),
        "rangle" => ("⟩", Close),
        "lceil" => ("⌈", Open),
        "rceil" => ("⌉", Close),
        "lfloor" => ("⌊", Open),
        "rfloor" => ("⌋", Close),
        "lt" => ("<", Rel),
        "gt" => (">", Rel),
        "colon" => (":", Punct),
        "pm" => ("±", Bin),
        "mp" => ("∓", Bin),
        "times" => ("×", Bin),
        "div" => ("÷", Bin),
        "cdot" | "centerdot" => ("·", Bin),
        "ast" => ("∗", Bin),
        "star" => ("⋆", Bin),
        "circ" => ("∘", Bin),
        "bullet" => ("∙", Bin),
        "oplus" => ("⊕", Bin),
        "ominus" => ("⊖", Bin),
        "otimes" => ("⊗", Bin),
        "oslash" => ("⊘", Bin),
        "odot" => ("⊙", Bin),
        "cup" => ("∪", Bin),
        "cap" => ("∩", Bin),
        "setminus" | "smallsetminus" => ("∖", Bin),
        "wedge" | "land" => ("∧", Bin),
        "vee" | "lor" => ("∨", Bin),
        "uplus" => ("⊎", Bin),
        "sqcup" => ("⊔", Bin),
        "sqcap" => ("⊓", Bin),
        "wr" => ("≀", Bin),
        "amalg" => ("⨿", Bin),
        "bmod" => ("mod", Rel),
        "leq" | "le" | "leqslant" => ("≤", Rel),
        "geq" | "ge" | "geqslant" => ("≥", Rel),
        "neq" | "ne" => ("≠", Rel),
        "approx" => ("≈", Rel),
        "equiv" => ("≡", Rel),
        "sim" => ("∼", Rel),
        "simeq" => ("≃", Rel),
        "cong" => ("≅", Rel),
        "propto" | "varpropto" => ("∝", Rel),
        "ll" => ("≪", Rel),
        "gg" => ("≫", Rel),
        "prec" => ("≺", Rel),
        "succ" => ("≻", Rel),
        "preceq" => ("⪯", Rel),
        "succeq" => ("⪰", Rel),
        "subset" => ("⊂", Rel),
        "supset" => ("⊃", Rel),
        "subseteq" => ("⊆", Rel),
        "supseteq" => ("⊇", Rel),
        "subsetneq" => ("⊊", Rel),
        "supsetneq" => ("⊋", Rel),
        "nsubseteq" => ("⊈", Rel),
        "sqsubseteq" => ("⊑", Rel),
        "sqsupseteq" => ("⊒", Rel),
        "in" => ("∈", Rel),
        "ni" | "owns" => ("∋", Rel),
        "notin" => ("∉", Rel),
        "perp" => ("⊥", Rel),
        "parallel" => ("∥", Rel),
        "nparallel" => ("∦", Rel),
        "mid" => ("∣", Rel),
        "nmid" => ("∤", Rel),
        "vdash" => ("⊢", Rel),
        "dashv" => ("⊣", Rel),
        "models" => ("⊨", Rel),
        "asymp" => ("≍", Rel),
        "doteq" => ("≐", Rel),
        "coloneqq" | "coloneq" => ("≔", Rel),
        "lesssim" => ("≲", Rel),
        "gtrsim" => ("≳", Rel),
        "ncong" => ("≇", Rel),
        "nsim" => ("≁", Rel),
        "nleq" => ("≰", Rel),
        "ngeq" => ("≱", Rel),
        "to" | "rightarrow" => ("→", Rel),
        "leftarrow" | "gets" => ("←", Rel),
        "leftrightarrow" => ("↔", Rel),
        "Rightarrow" => ("⇒", Rel),
        "Leftarrow" => ("⇐", Rel),
        "Leftrightarrow" | "iff" => ("⇔", Rel),
        "implies" | "Longrightarrow" => ("⟹", Rel),
        "impliedby" | "Longleftarrow" => ("⟸", Rel),
        "mapsto" => ("↦", Rel),
        "longmapsto" => ("⟼", Rel),
        "longrightarrow" => ("⟶", Rel),
        "longleftarrow" => ("⟵", Rel),
        "longleftrightarrow" => ("⟷", Rel),
        "uparrow" => ("↑", Rel),
        "downarrow" => ("↓", Rel),
        "updownarrow" => ("↕", Rel),
        "Uparrow" => ("⇑", Rel),
        "Downarrow" => ("⇓", Rel),
        "nearrow" => ("↗", Rel),
        "searrow" => ("↘", Rel),
        "swarrow" => ("↙", Rel),
        "nwarrow" => ("↖", Rel),
        "hookrightarrow" => ("↪", Rel),
        "hookleftarrow" => ("↩", Rel),
        "rightharpoonup" => ("⇀", Rel),
        "leftharpoonup" => ("↼", Rel),
        "rightleftharpoons" => ("⇌", Rel),
        "leadsto" => ("⇝", Rel),
        _ => return None,
    })
}

fn big_operator(name: &str) -> Option<(&'static str, bool)> {
    Some(match name {
        "sum" => ("∑", true),
        "prod" => ("∏", true),
        "coprod" => ("∐", true),
        "bigcup" => ("⋃", true),
        "bigcap" => ("⋂", true),
        "bigvee" => ("⋁", true),
        "bigwedge" => ("⋀", true),
        "bigoplus" => ("⨁", true),
        "bigotimes" => ("⨂", true),
        "biguplus" => ("⨄", true),
        "int" => ("∫", false),
        "iint" => ("∬", false),
        "iiint" => ("∭", false),
        "oint" => ("∮", false),
        "oiint" => ("∯", false),
        _ => return None,
    })
}

fn named_operator(name: &str) -> Option<bool> {
    Some(match name {
        "lim" | "limsup" | "liminf" | "max" | "min" | "sup" | "inf" | "det" | "gcd" | "Pr" | "argmax" | "argmin" | "injlim" | "projlim" => true,
        "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "arcsin" | "arccos" | "arctan" | "sinh" | "cosh" | "tanh" | "coth" | "log" | "ln" | "lg" | "exp" | "deg" | "dim" | "hom" | "ker" | "arg" | "mod" | "Tr" | "tr" | "rank" | "sgn" | "diag" => false,
        _ => return None,
    })
}

fn accent_mark(name: &str) -> Option<(char, bool)> {
    Some(match name {
        "hat" | "widehat" => ('\u{0302}', false),
        "check" | "widecheck" => ('\u{030C}', false),
        "tilde" | "widetilde" => ('\u{0303}', false),
        "acute" => ('\u{0301}', false),
        "grave" => ('\u{0300}', false),
        "dot" => ('\u{0307}', false),
        "ddot" => ('\u{0308}', false),
        "dddot" => ('\u{20DB}', false),
        "breve" => ('\u{0306}', false),
        "bar" => ('\u{0304}', false),
        "mathring" => ('\u{030A}', false),
        "vec" | "overrightarrow" => ('\u{20D7}', false),
        "overleftarrow" => ('\u{20D6}', false),
        "overline" => ('\u{0305}', true),
        "underline" => ('\u{0332}', true),
        "not" => ('\u{0338}', false),
        _ => return None,
    })
}

/// Commands whose braced argument is kept as-is (font / style wrappers).
fn is_passthrough(name: &str) -> bool {
    matches!(
        name,
        "mathbf" | "mathrm" | "mathit" | "mathsf" | "mathtt" | "mathcal" | "mathscr" | "mathfrak" | "mathnormal" | "boldsymbol" | "bm" | "pmb" | "textbf" | "textit" | "textrm" | "textsf" | "texttt" | "textnormal" | "emph" | "mbox" | "hbox" | "mathop" | "mathrel" | "mathbin" | "mathord" | "mathpunct" | "mathopen" | "mathclose" | "mathinner" | "operatorfont" | "boxed" | "fbox" | "text" | "cancel" | "bcancel" | "xcancel" | "sout" | "ensuremath" | "lefteqn" | "smash" | "rlap" | "llap" | "clap" | "mathclap"
    )
}

/// Commands that take no argument and produce nothing.
fn is_ignored(name: &str) -> bool {
    matches!(
        name,
        "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle" | "limits" | "nolimits" | "nonumber" | "notag" | "hline" | "hdashline" | "toprule" | "midrule" | "bottomrule" | "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" | "bigm" | "Bigl" | "Bigr" | "Bigm" | "biggl" | "biggr" | "biggm" | "Biggl" | "Biggr" | "Biggm" | "middle" | "tiny" | "scriptsize" | "footnotesize" | "small" | "normalsize" | "large" | "Large" | "LARGE" | "huge" | "Huge" | "bf" | "it" | "rm" | "sf" | "tt" | "cal" | "boldmath" | "unboldmath" | "relax" | "protect" | "allowbreak" | "strut"
    )
}

/// Commands that swallow one braced argument and produce nothing.
fn swallows_argument(name: &str) -> bool {
    matches!(name, "label" | "vspace" | "hspace" | "kern" | "mkern" | "mskip" | "hskip" | "vskip" | "color" | "pagecolor" | "require" | "ref" | "eqref" | "rule" | "let" | "setlength" | "usepackage" | "numberwithin" | "href" | "url" | "includegraphics")
}

fn double_struck(character: char) -> Option<char> {
    let mapped = match character {
        'C' => 'ℂ',
        'H' => 'ℍ',
        'N' => 'ℕ',
        'P' => 'ℙ',
        'Q' => 'ℚ',
        'R' => 'ℝ',
        'Z' => 'ℤ',
        'A'..='Z' => char::from_u32(0x1D538 + (character as u32 - 'A' as u32))?,
        'a'..='z' => char::from_u32(0x1D552 + (character as u32 - 'a' as u32))?,
        '0'..='9' => char::from_u32(0x1D7D8 + (character as u32 - '0' as u32))?,
        _ => return None,
    };
    Some(mapped)
}

fn superscript(character: char) -> Option<char> {
    Some(match character {
        '0' => '⁰',
        '1' => '¹',
        '2' => '²',
        '3' => '³',
        '4' => '⁴',
        '5' => '⁵',
        '6' => '⁶',
        '7' => '⁷',
        '8' => '⁸',
        '9' => '⁹',
        '+' => '⁺',
        '-' | '−' => '⁻',
        '=' => '⁼',
        '(' => '⁽',
        ')' => '⁾',
        'a' => 'ᵃ',
        'b' => 'ᵇ',
        'c' => 'ᶜ',
        'd' => 'ᵈ',
        'e' => 'ᵉ',
        'f' => 'ᶠ',
        'g' => 'ᵍ',
        'h' => 'ʰ',
        'i' => 'ⁱ',
        'j' => 'ʲ',
        'k' => 'ᵏ',
        'l' => 'ˡ',
        'm' => 'ᵐ',
        'n' => 'ⁿ',
        'o' => 'ᵒ',
        'p' => 'ᵖ',
        'r' => 'ʳ',
        's' => 'ˢ',
        't' => 'ᵗ',
        'u' => 'ᵘ',
        'v' => 'ᵛ',
        'w' => 'ʷ',
        'x' => 'ˣ',
        'y' => 'ʸ',
        'z' => 'ᶻ',
        'A' => 'ᴬ',
        'B' => 'ᴮ',
        'D' => 'ᴰ',
        'E' => 'ᴱ',
        'G' => 'ᴳ',
        'H' => 'ᴴ',
        'I' => 'ᴵ',
        'J' => 'ᴶ',
        'K' => 'ᴷ',
        'L' => 'ᴸ',
        'M' => 'ᴹ',
        'N' => 'ᴺ',
        'O' => 'ᴼ',
        'P' => 'ᴾ',
        'R' => 'ᴿ',
        'T' => 'ᵀ',
        'U' => 'ᵁ',
        'V' => 'ⱽ',
        'W' => 'ᵂ',
        'β' => 'ᵝ',
        'γ' => 'ᵞ',
        'δ' => 'ᵟ',
        'θ' => 'ᶿ',
        'φ' | 'ϕ' => 'ᵠ',
        'χ' => 'ᵡ',
        '′' => '′',
        already if "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ⁿⁱ".contains(already) => already,
        _ => return None,
    })
}

fn subscript(character: char) -> Option<char> {
    Some(match character {
        '0' => '₀',
        '1' => '₁',
        '2' => '₂',
        '3' => '₃',
        '4' => '₄',
        '5' => '₅',
        '6' => '₆',
        '7' => '₇',
        '8' => '₈',
        '9' => '₉',
        '+' => '₊',
        '-' | '−' => '₋',
        '=' => '₌',
        '(' => '₍',
        ')' => '₎',
        'a' => 'ₐ',
        'e' => 'ₑ',
        'h' => 'ₕ',
        'i' => 'ᵢ',
        'j' => 'ⱼ',
        'k' => 'ₖ',
        'l' => 'ₗ',
        'm' => 'ₘ',
        'n' => 'ₙ',
        'o' => 'ₒ',
        'p' => 'ₚ',
        'r' => 'ᵣ',
        's' => 'ₛ',
        't' => 'ₜ',
        'u' => 'ᵤ',
        'v' => 'ᵥ',
        'x' => 'ₓ',
        'β' => 'ᵦ',
        'γ' => 'ᵧ',
        'ρ' => 'ᵨ',
        'φ' | 'ϕ' => 'ᵩ',
        'χ' => 'ᵪ',
        already if "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓ".contains(already) => already,
        _ => return None,
    })
}

fn map_script(text: &str, sup: bool) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    text.chars().map(|character| if sup { superscript(character) } else { subscript(character) }).collect()
}

fn is_combining(character: char) -> bool {
    matches!(character, '\u{0300}'..='\u{036F}' | '\u{20D0}'..='\u{20FF}')
}

fn is_script_char(character: char) -> bool {
    "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎".contains(character)
}

fn is_run(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|character| character.is_alphanumeric() || is_script_char(character) || is_combining(character) || matches!(character, '.' | '′' | '∞' | '√' | '∛' | '∜'))
}

fn simple_numerator(text: &str) -> bool {
    is_run(text.strip_prefix(['-', '−']).unwrap_or(text))
}

fn simple_denominator(text: &str) -> bool {
    is_run(text) && !(text.starts_with(|character: char| character.is_ascii_digit()) && text.chars().any(|character| !(character.is_ascii_digit() || character == '.' || is_script_char(character) || is_combining(character))))
}

fn apply_accent(text: &str, mark: char, all: bool) -> String {
    if text.is_empty() {
        return mark.to_string();
    }
    if all {
        let mut result = String::new();
        for character in text.chars() {
            result.push(character);
            if !character.is_whitespace() && !is_combining(character) {
                result.push(mark);
            }
        }
        return result;
    }
    let mut result = text.to_string();
    result.push(mark);
    result
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    Eof,
    Brace,
    Bracket,
    Right,
    End,
}

struct MacroDef {
    args: usize,
    body: String,
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    macros: HashMap<String, MacroDef>,
    depth: usize,
    budget: usize,
}

impl Parser {
    fn parse(source: &str) -> Node {
        let mut parser = Parser { chars: source.chars().collect(), pos: 0, macros: HashMap::new(), depth: 0, budget: MAX_MACRO_EXPANSIONS };
        let node = parser.parse_seq(Stop::Eof);
        top_level(node)
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    fn word_at(&self, start: usize) -> String {
        self.chars[start.min(self.chars.len())..].iter().take_while(|character| character.is_ascii_alphabetic()).collect()
    }

    /// Reads the command name after a backslash at `self.pos`, consuming both.
    fn read_command_name(&mut self) -> String {
        self.pos += 1;
        let word = self.word_at(self.pos);
        if !word.is_empty() {
            self.pos += word.len();
            return word;
        }
        match self.peek() {
            Some(character) => {
                self.pos += 1;
                character.to_string()
            }
            None => String::new(),
        }
    }

    fn read_raw_group(&mut self) -> String {
        if self.peek() != Some('{') {
            return String::new();
        }
        self.pos += 1;
        let start = self.pos;
        let mut depth = 1usize;
        while let Some(character) = self.peek() {
            match character {
                '\\' => self.pos += 1,
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        let inner: String = self.chars[start..self.pos].iter().collect();
                        self.pos += 1;
                        return inner;
                    }
                }
                _ => {}
            }
            self.pos += 1;
        }
        let end = self.chars.len().min(self.pos);
        self.pos = self.chars.len();
        self.chars[start.min(end)..end].iter().collect()
    }

    fn read_raw_optional(&mut self) -> Option<String> {
        self.skip_ws();
        if self.peek() != Some('[') {
            return None;
        }
        self.pos += 1;
        let start = self.pos;
        while let Some(character) = self.peek() {
            if character == ']' {
                let inner = self.chars[start..self.pos].iter().collect();
                self.pos += 1;
                return Some(inner);
            }
            self.pos += 1;
        }
        Some(self.chars[start.min(self.chars.len())..].iter().collect())
    }

    /// A raw macro argument: a braced group's interior, a command, or one character.
    fn read_raw_arg(&mut self) -> String {
        self.skip_ws();
        match self.peek() {
            Some('{') => self.read_raw_group(),
            Some('\\') => {
                let start = self.pos;
                self.read_command_name();
                self.chars[start..self.pos.min(self.chars.len())].iter().collect()
            }
            Some(character) => {
                self.pos += 1;
                character.to_string()
            }
            None => String::new(),
        }
    }

    fn sub_parse(&mut self, source: &str) -> Node {
        if self.depth >= MAX_DEPTH {
            return Node::Raw(source.to_string());
        }
        let saved_chars = std::mem::replace(&mut self.chars, source.chars().collect());
        let saved_pos = std::mem::replace(&mut self.pos, 0);
        self.depth += 1;
        let node = self.parse_seq(Stop::Eof);
        self.depth -= 1;
        self.chars = saved_chars;
        self.pos = saved_pos;
        node
    }

    fn parse_group(&mut self) -> Node {
        // `{` already consumed.
        let node = self.parse_seq(Stop::Brace);
        if self.peek() == Some('}') {
            self.pos += 1;
        }
        node
    }

    fn parse_arg(&mut self) -> Node {
        self.skip_ws();
        match self.peek() {
            None => Node::Seq(Vec::new()),
            Some('{') => {
                self.pos += 1;
                self.parse_group()
            }
            Some('\\') => self.parse_command(Stop::Eof).unwrap_or(Node::Seq(Vec::new())),
            Some(character) => {
                self.pos += 1;
                char_atom(character)
            }
        }
    }

    fn parse_seq(&mut self, stop: Stop) -> Node {
        if self.depth >= MAX_DEPTH {
            let rest: String = self.chars[self.pos.min(self.chars.len())..].iter().collect();
            self.pos = self.chars.len();
            return Node::Raw(rest);
        }
        self.depth += 1;
        let mut nodes: Vec<Node> = Vec::new();
        while let Some(character) = self.peek() {
            match character {
                '}' => {
                    if stop == Stop::Brace {
                        break;
                    }
                    self.pos += 1;
                }
                ']' if stop == Stop::Bracket => break,
                '{' => {
                    self.pos += 1;
                    let group = self.parse_group();
                    let node = self.attach_scripts(group);
                    nodes.push(node);
                }
                '^' | '_' => {
                    let node = self.attach_scripts(Node::Atom(String::new(), Kind::Ord));
                    nodes.push(node);
                }
                '&' => {
                    self.pos += 1;
                    nodes.push(Node::Amp);
                }
                '%' => {
                    while self.peek().is_some_and(|next| next != '\n') {
                        self.pos += 1;
                    }
                }
                '~' => {
                    self.pos += 1;
                    nodes.push(Node::Space(1));
                }
                '$' => self.pos += 1,
                '\\' => {
                    let name = self.word_at(self.pos + 1);
                    if (stop == Stop::Right && name == "right") || (stop == Stop::End && name == "end") {
                        break;
                    }
                    if name == "over" || name == "choose" || name == "atop" {
                        self.pos += 1 + name.len();
                        let rest = self.parse_seq(stop);
                        let numerator = Node::Seq(std::mem::take(&mut nodes));
                        nodes.push(match name.as_str() {
                            "over" => Node::Frac(Box::new(numerator), Box::new(rest)),
                            _ => Node::Binom(Box::new(numerator), Box::new(rest)),
                        });
                        break;
                    }
                    if let Some(node) = self.parse_command(stop) {
                        let node = if matches!(node, Node::Space(_) | Node::Break | Node::Amp) { node } else { self.attach_scripts(node) };
                        nodes.push(node);
                    }
                }
                character if character.is_whitespace() => self.pos += 1,
                character => {
                    self.pos += 1;
                    let node = self.attach_scripts(char_atom(character));
                    nodes.push(node);
                }
            }
        }
        self.depth -= 1;
        Node::Seq(nodes)
    }

    fn attach_scripts(&mut self, base: Node) -> Node {
        let mut sub = None;
        let mut sup = None;
        loop {
            self.skip_ws();
            match self.peek() {
                Some('^') if sup.is_none() => {
                    self.pos += 1;
                    sup = Some(Box::new(self.parse_arg()));
                }
                Some('_') if sub.is_none() => {
                    self.pos += 1;
                    sub = Some(Box::new(self.parse_arg()));
                }
                _ => break,
            }
        }
        if sub.is_none() && sup.is_none() {
            base
        } else {
            Node::Script { base: Box::new(base), sub, sup }
        }
    }

    fn define_macro(&mut self, name: &str, args: usize, body: String, only_if_missing: bool) {
        let name = name.trim_start_matches('\\').to_string();
        if name.is_empty() || (only_if_missing && self.macros.contains_key(&name)) {
            return;
        }
        self.macros.insert(name, MacroDef { args, body });
    }

    fn parse_definition(&mut self, name: &str) {
        match name {
            "newcommand" | "renewcommand" | "providecommand" => {
                self.skip_ws();
                let defined = if self.peek() == Some('{') { self.read_raw_group().trim().to_string() } else { self.read_raw_arg() };
                let args = self.read_raw_optional().and_then(|count| count.trim().parse::<usize>().ok()).unwrap_or(0).min(9);
                let _default = self.read_raw_optional();
                self.skip_ws();
                let body = self.read_raw_group();
                self.define_macro(&defined, args, body, name == "providecommand");
            }
            "def" | "gdef" | "edef" | "xdef" => {
                self.skip_ws();
                let defined = self.read_raw_arg();
                let mut args = 0usize;
                while let Some(character) = self.peek() {
                    if character == '{' {
                        break;
                    }
                    if character == '#' {
                        args += 1;
                    }
                    self.pos += 1;
                }
                let body = self.read_raw_group();
                self.define_macro(&defined, args.min(9), body, false);
            }
            _ => {
                // DeclareMathOperator, optionally starred.
                let starred = self.peek() == Some('*');
                if starred {
                    self.pos += 1;
                }
                self.skip_ws();
                let defined = if self.peek() == Some('{') { self.read_raw_group().trim().to_string() } else { self.read_raw_arg() };
                self.skip_ws();
                let text = self.read_raw_group();
                let command = if starred { "operatorname*" } else { "operatorname" };
                self.define_macro(&defined, 0, format!("\\{command}{{{text}}}"), false);
            }
        }
    }

    fn expand_macro(&mut self, name: &str) -> Option<Node> {
        let args = self.macros.get(name)?.args;
        let collected: Vec<String> = (0..args).map(|_| self.read_raw_arg()).collect();
        if self.budget == 0 {
            return Some(Node::Atom(name.to_string(), Kind::Op));
        }
        self.budget -= 1;
        let body = &self.macros.get(name)?.body;
        let mut expanded = String::with_capacity(body.len() + 8);
        let mut chars = body.chars().peekable();
        while let Some(character) = chars.next() {
            if character == '#' {
                if let Some(index) = chars.peek().and_then(|next| next.to_digit(10)) {
                    chars.next();
                    if let Some(argument) = collected.get((index as usize).wrapping_sub(1)) {
                        expanded.push('{');
                        expanded.push_str(argument);
                        expanded.push('}');
                    }
                    continue;
                }
            }
            expanded.push(character);
        }
        Some(Node::Seq(vec![self.sub_parse(&expanded)]))
    }

    fn parse_text_arg(&mut self) -> Node {
        self.skip_ws();
        if self.peek() != Some('{') {
            return self.parse_arg();
        }
        let start = self.pos;
        let raw = self.read_raw_group();
        if raw.contains(['\\', '$']) {
            self.pos = start + 1;
            return self.parse_group();
        }
        let cleaned: String = raw.chars().filter(|character| !matches!(character, '{' | '}')).collect();
        Node::Raw(cleaned)
    }

    fn parse_delimiter(&mut self) -> String {
        self.skip_ws();
        match self.peek() {
            None => String::new(),
            Some('.') => {
                self.pos += 1;
                String::new()
            }
            Some('\\') => {
                let name = self.read_command_name();
                if let Some((text, _)) = symbol(&name) {
                    text.to_string()
                } else {
                    match name.as_str() {
                        "." => String::new(),
                        "backslash" => "\\".to_string(),
                        _ => name,
                    }
                }
            }
            Some(character) => {
                self.pos += 1;
                character.to_string()
            }
        }
    }

    fn parse_environment(&mut self) -> Node {
        let name = self.read_raw_group();
        let name = name.trim().to_string();
        let (kind, left, right) = match name.trim_end_matches('*') {
            "matrix" | "smallmatrix" | "array" | "subarray" => (GridKind::Matrix, "", ""),
            "pmatrix" => (GridKind::Matrix, "(", ")"),
            "bmatrix" => (GridKind::Matrix, "[", "]"),
            "Bmatrix" => (GridKind::Matrix, "{", "}"),
            "vmatrix" => (GridKind::Matrix, "|", "|"),
            "Vmatrix" => (GridKind::Matrix, "‖", "‖"),
            "cases" | "dcases" => (GridKind::Cases, "{", ""),
            "rcases" => (GridKind::Cases, "", "}"),
            "align" | "aligned" | "alignat" | "alignedat" | "flalign" | "split" | "eqnarray" => (GridKind::Align, "", ""),
            _ => (GridKind::Gathered, "", ""),
        };
        if matches!(name.trim_end_matches('*'), "array" | "subarray" | "alignat" | "alignedat") {
            self.skip_ws();
            if self.peek() == Some('{') {
                self.read_raw_group();
            }
        }
        let body = self.parse_seq(Stop::End);
        if self.peek() == Some('\\') {
            self.read_command_name();
            self.read_raw_group();
        }
        let nodes = match body {
            Node::Seq(nodes) => nodes,
            other => vec![other],
        };
        Node::Grid(Grid { rows: split_rows(nodes), left: left.to_string(), right: right.to_string(), kind })
    }

    fn parse_command(&mut self, stop: Stop) -> Option<Node> {
        let name = self.read_command_name();
        if name.is_empty() {
            return None;
        }
        let is_word = name.chars().all(|character| character.is_ascii_alphabetic());
        if is_word {
            self.skip_ws();
        }
        if self.macros.contains_key(&name) {
            return self.expand_macro(&name);
        }
        let atom = |text: &str, kind: Kind| Some(Node::Atom(text.to_string(), kind));
        match name.as_str() {
            "newcommand" | "renewcommand" | "providecommand" | "def" | "gdef" | "edef" | "xdef" | "DeclareMathOperator" => {
                self.parse_definition(&name);
                None
            }
            "\\" | "cr" | "newline" => Some(Node::Break),
            "," | ":" | ";" | ">" | " " | "enspace" | "thinspace" | "medspace" | "thickspace" => Some(Node::Space(1)),
            "!" | "negthinspace" => None,
            "quad" => Some(Node::Space(2)),
            "qquad" => Some(Node::Space(4)),
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let numerator = self.parse_arg();
                let denominator = self.parse_arg();
                Some(Node::Frac(Box::new(numerator), Box::new(denominator)))
            }
            "binom" | "dbinom" | "tbinom" => {
                let top = self.parse_arg();
                let bottom = self.parse_arg();
                Some(Node::Binom(Box::new(top), Box::new(bottom)))
            }
            "sqrt" => {
                let index = match self.read_raw_optional() {
                    Some(raw) => Some(Box::new(self.sub_parse(&raw))),
                    None => None,
                };
                let body = self.parse_arg();
                Some(Node::Sqrt { index, body: Box::new(body) })
            }
            "left" => {
                let left = self.parse_delimiter();
                let body = self.parse_seq(Stop::Right);
                let mut right = String::new();
                if self.peek() == Some('\\') && self.word_at(self.pos + 1) == "right" {
                    self.read_command_name();
                    right = self.parse_delimiter();
                }
                Some(Node::Delimited { left, body: Box::new(body), right })
            }
            "right" if stop != Stop::Right => {
                self.parse_delimiter();
                None
            }
            "begin" => Some(self.parse_environment()),
            "end" => {
                self.read_raw_group();
                None
            }
            "operatorname" => {
                let starred = self.peek() == Some('*');
                if starred {
                    self.pos += 1;
                }
                let text = self.parse_text_arg();
                let text = linear_text(&text);
                Some(Node::BigOp { text, limits: starred })
            }
            "mathbb" | "mathds" | "Bbb" => {
                self.skip_ws();
                let start = self.pos;
                let raw = self.read_raw_arg();
                let mapped: Option<String> = raw.chars().map(double_struck).collect();
                match mapped {
                    Some(text) if !text.is_empty() => Some(Node::Atom(text, Kind::Ord)),
                    _ => {
                        self.pos = start;
                        Some(self.parse_arg())
                    }
                }
            }
            "stackrel" | "overset" | "underset" => {
                let first = self.parse_arg();
                let second = self.parse_arg();
                let script = Some(Box::new(first));
                let (sub, sup) = if name == "underset" { (script, None) } else { (None, script) };
                Some(Node::Script { base: Box::new(second), sub, sup })
            }
            "xrightarrow" | "xleftarrow" | "xRightarrow" | "xLeftarrow" | "xmapsto" | "xleftrightarrow" => {
                let below = self.read_raw_optional().map(|raw| Box::new(self.sub_parse(&raw)));
                let above = self.parse_arg();
                let arrow = match name.as_str() {
                    "xrightarrow" => "→",
                    "xleftarrow" => "←",
                    "xRightarrow" => "⇒",
                    "xLeftarrow" => "⇐",
                    "xmapsto" => "↦",
                    _ => "↔",
                };
                Some(Node::Script { base: Box::new(Node::Atom(arrow.to_string(), Kind::Rel)), sub: below, sup: Some(Box::new(above)) })
            }
            "substack" | "shortstack" => {
                let raw = self.parse_arg();
                let nodes = match raw {
                    Node::Seq(nodes) => nodes,
                    other => vec![other],
                };
                Some(Node::Grid(Grid { rows: split_rows(nodes), left: String::new(), right: String::new(), kind: GridKind::Gathered }))
            }
            "pmod" | "pod" => {
                let argument = self.parse_arg();
                Some(Node::Seq(vec![Node::Space(1), Node::Atom("(".into(), Kind::Open), Node::Atom("mod".into(), Kind::Op), argument, Node::Atom(")".into(), Kind::Close)]))
            }
            "tag" => {
                let argument = self.parse_arg();
                Some(Node::Seq(vec![Node::Space(2), Node::Atom("(".into(), Kind::Open), argument, Node::Atom(")".into(), Kind::Close)]))
            }
            "textcolor" | "colorbox" => {
                self.read_raw_group();
                Some(self.parse_arg())
            }
            "color" | "pagecolor" => {
                self.read_raw_arg();
                None
            }
            "hspace" | "hspace*" | "kern" | "mkern" => {
                self.read_raw_arg();
                Some(Node::Space(1))
            }
            "not" if self.peek() == Some('\\') || self.peek().is_some_and(|character| !character.is_whitespace()) => {
                // `\not\in` style negation: prefer a dedicated glyph when one exists.
                let target = self.parse_arg();
                let dedicated = match &target {
                    Node::Atom(text, _) => match text.as_str() {
                        "=" => Some("≠"),
                        "∈" => Some("∉"),
                        "⊂" => Some("⊄"),
                        "⊃" => Some("⊅"),
                        "⊆" => Some("⊈"),
                        "⊇" => Some("⊉"),
                        "≡" => Some("≢"),
                        "∃" => Some("∄"),
                        "<" => Some("≮"),
                        ">" => Some("≯"),
                        "≤" => Some("≰"),
                        "≥" => Some("≱"),
                        "∣" => Some("∤"),
                        "∥" => Some("∦"),
                        "≈" => Some("≉"),
                        "∼" => Some("≁"),
                        _ => None,
                    },
                    _ => None,
                };
                Some(match dedicated {
                    Some(text) => Node::Atom(text.to_string(), Kind::Rel),
                    None => Node::Accent { body: Box::new(target), mark: '\u{0338}', all: false },
                })
            }
            _ if accent_mark(&name).is_some() => {
                let (mark, all) = accent_mark(&name)?;
                let body = self.parse_arg();
                Some(Node::Accent { body: Box::new(body), mark, all })
            }
            "phantom" | "vphantom" | "hphantom" => {
                self.parse_arg();
                None
            }
            _ if is_passthrough(&name) => {
                if name == "text" || name == "textrm" || name == "textbf" || name == "textit" || name == "textnormal" || name == "mbox" || name == "hbox" || name == "textsf" || name == "texttt" || name == "emph" {
                    Some(self.parse_text_arg())
                } else {
                    Some(self.parse_arg())
                }
            }
            _ if is_ignored(&name) => None,
            _ if swallows_argument(&name) => {
                self.read_raw_arg();
                None
            }
            _ => {
                if let Some((text, limits)) = big_operator(&name) {
                    return Some(Node::BigOp { text: text.to_string(), limits });
                }
                if let Some(limits) = named_operator(&name) {
                    return Some(Node::BigOp { text: name.clone(), limits });
                }
                if let Some((text, kind)) = symbol(&name) {
                    return atom(text, kind);
                }
                if !is_word {
                    // Unknown escaped punctuation: show the character itself.
                    return atom(&name, Kind::Ord);
                }
                atom(&name, Kind::Op)
            }
        }
    }

}

fn char_atom(character: char) -> Node {
    let kind = match character {
        '+' | '-' | '*' => Kind::Bin,
        '=' | '<' | '>' | ':' => Kind::Rel,
        ',' | ';' => Kind::Punct,
        '(' | '[' => Kind::Open,
        ')' | ']' => Kind::Close,
        _ => Kind::Ord,
    };
    let text = match character {
        '\'' => "′".to_string(),
        '-' => "−".to_string(),
        other => other.to_string(),
    };
    Node::Atom(text, kind)
}

fn split_rows(nodes: Vec<Node>) -> Vec<Vec<Node>> {
    let mut rows: Vec<Vec<Node>> = Vec::new();
    let mut row: Vec<Node> = Vec::new();
    let mut cell: Vec<Node> = Vec::new();
    for node in nodes {
        match node {
            Node::Amp => row.push(Node::Seq(std::mem::take(&mut cell))),
            Node::Break => {
                row.push(Node::Seq(std::mem::take(&mut cell)));
                rows.push(std::mem::take(&mut row));
            }
            other => cell.push(other),
        }
    }
    row.push(Node::Seq(cell));
    let blank = |row: &[Node]| row.iter().all(|cell| matches!(cell, Node::Seq(nodes) if nodes.is_empty()));
    if !blank(&row) || rows.is_empty() {
        rows.push(row);
    }
    rows
}

/// Top-level `\\` (outside any environment) stacks the pieces as rows.
fn top_level(node: Node) -> Node {
    match node {
        Node::Seq(nodes) if nodes.iter().any(|node| matches!(node, Node::Break)) => {
            let aligned = nodes.iter().any(|node| matches!(node, Node::Amp));
            Node::Grid(Grid { rows: split_rows(nodes), left: String::new(), right: String::new(), kind: if aligned { GridKind::Align } else { GridKind::Gathered } })
        }
        other => other,
    }
}

fn linear_text(node: &Node) -> String {
    let renderer = Renderer;
    renderer.render(node, Cx { block: false, compact: true }, 0).rows.join(" ")
}

// ---------------------------------------------------------------------------
// Layout boxes
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Bx {
    rows: Vec<String>,
    width: usize,
    base: usize,
}

impl Bx {
    fn text(text: &str) -> Bx {
        Bx { rows: vec![text.to_string()], width: text.width(), base: 0 }
    }

    fn height(&self) -> usize {
        self.rows.len()
    }

    fn below(&self) -> usize {
        self.rows.len().saturating_sub(self.base + 1)
    }

    fn padded(&self, width: usize, align: Align) -> Bx {
        let extra = width.saturating_sub(self.width);
        let (left, right) = match align {
            Align::Left => (0, extra),
            Align::Right => (extra, 0),
            Align::Center => (extra / 2, extra - extra / 2),
        };
        Bx { rows: self.rows.iter().map(|row| format!("{}{}{}", " ".repeat(left), pad_row(row, self.width), " ".repeat(right))).collect(), width: self.width + extra, base: self.base }
    }
}

#[derive(Clone, Copy)]
enum Align {
    Left,
    Right,
    Center,
}

fn pad_row(row: &str, width: usize) -> String {
    let current = row.width();
    if current >= width {
        row.to_string()
    } else {
        format!("{row}{}", " ".repeat(width - current))
    }
}

fn hcat(parts: Vec<Bx>) -> Bx {
    let parts: Vec<Bx> = parts.into_iter().filter(|part| part.width > 0 || part.height() > 1).collect();
    if parts.is_empty() {
        return Bx::text("");
    }
    if parts.len() == 1 {
        return parts.into_iter().next().unwrap_or_else(|| Bx::text(""));
    }
    let above = parts.iter().map(|part| part.base).max().unwrap_or(0);
    let below = parts.iter().map(Bx::below).max().unwrap_or(0);
    let height = above + below + 1;
    let mut rows = vec![String::new(); height];
    for part in &parts {
        let top = above - part.base;
        for (index, row) in rows.iter_mut().enumerate() {
            match index.checked_sub(top).and_then(|local| part.rows.get(local)) {
                Some(text) => row.push_str(&pad_row(text, part.width)),
                None => row.push_str(&" ".repeat(part.width)),
            }
        }
    }
    let width = parts.iter().map(|part| part.width).sum();
    Bx { rows, width, base: above }
}

fn vcat_centered(parts: Vec<Bx>, base_part: usize) -> Bx {
    let width = parts.iter().map(|part| part.width).max().unwrap_or(0);
    let mut rows = Vec::new();
    let mut base = 0;
    for (index, part) in parts.iter().enumerate() {
        if index == base_part {
            base = rows.len() + part.base;
        }
        rows.extend(part.padded(width, Align::Center).rows);
    }
    Bx { rows, width, base }
}

fn frac_box(numerator: Bx, denominator: Bx) -> Bx {
    let width = numerator.width.max(denominator.width) + 2;
    let bar = Bx { rows: vec!["─".repeat(width)], width, base: 0 };
    let numerator_height = numerator.height();
    let mut stacked = vcat_centered(vec![numerator, bar, denominator], 1);
    stacked.base = numerator_height;
    stacked
}

fn tall_delimiter(delimiter: &str, height: usize, base: usize) -> Bx {
    let height = height.max(1);
    if delimiter.is_empty() {
        return Bx { rows: vec![String::new(); height], width: 0, base };
    }
    let pieces = |top: &'static str, middle: &'static str, bottom: &'static str, centre: Option<&'static str>| -> Vec<String> {
        (0..height)
            .map(|row| {
                if row == 0 {
                    top
                } else if row + 1 == height {
                    bottom
                } else if height >= 3 && row == height / 2 && centre.is_some() {
                    centre.unwrap_or(middle)
                } else {
                    middle
                }
                .to_string()
            })
            .collect()
    };
    let rows: Vec<String> = if height == 1 {
        vec![delimiter.to_string()]
    } else {
        match delimiter {
            "(" => pieces("⎛", "⎜", "⎝", None),
            ")" => pieces("⎞", "⎟", "⎠", None),
            "[" => pieces("⎡", "⎢", "⎣", None),
            "]" => pieces("⎤", "⎥", "⎦", None),
            "⌈" => pieces("⎡", "⎢", "⎢", None),
            "⌉" => pieces("⎤", "⎥", "⎥", None),
            "⌊" => pieces("⎢", "⎢", "⎣", None),
            "⌋" => pieces("⎥", "⎥", "⎦", None),
            "{" => pieces("⎧", "⎪", "⎩", Some("⎨")),
            "}" => pieces("⎫", "⎪", "⎭", Some("⎬")),
            "|" | "∣" => vec!["│".to_string(); height],
            "‖" => vec!["║".to_string(); height],
            "⟨" => (0..height).map(|row| if row * 2 < height { "╱" } else { "╲" }.to_string()).collect(),
            "⟩" => (0..height).map(|row| if row * 2 < height { "╲" } else { "╱" }.to_string()).collect(),
            other => (0..height).map(|row| if row == base { other.to_string() } else { " ".repeat(other.width()) }).collect(),
        }
    };
    let width = rows.iter().map(|row| row.width()).max().unwrap_or(1);
    Bx { rows: rows.iter().map(|row| pad_row(row, width)).collect(), width, base }
}

enum Piece {
    Text(String),
    Boxed(Bx),
}

struct Out {
    pieces: Vec<Piece>,
    soft: bool,
    compact: bool,
}

impl Out {
    fn new(compact: bool) -> Self {
        Out { pieces: Vec::new(), soft: false, compact }
    }

    fn trailing_spaces(&self) -> usize {
        match self.pieces.last() {
            Some(Piece::Text(text)) => text.chars().rev().take_while(|character| *character == ' ').count(),
            _ => 0,
        }
    }

    fn at_start(&self) -> bool {
        self.pieces.is_empty()
    }

    fn push_text(&mut self, text: &str) {
        match self.pieces.last_mut() {
            Some(Piece::Text(existing)) => existing.push_str(text),
            _ => self.pieces.push(Piece::Text(text.to_string())),
        }
    }

    fn flush_soft(&mut self) {
        if self.soft {
            self.soft = false;
            if !self.at_start() && self.trailing_spaces() == 0 {
                self.push_text(" ");
            }
        }
    }

    fn text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.flush_soft();
        self.push_text(text);
    }

    fn soft(&mut self) {
        if !self.compact {
            self.soft = true;
        }
    }

    fn hard(&mut self, count: usize) {
        self.soft = false;
        if self.at_start() {
            return;
        }
        for _ in self.trailing_spaces()..count {
            self.push_text(" ");
        }
    }

    fn boxed(&mut self, bx: Bx) {
        self.flush_soft();
        self.pieces.push(Piece::Boxed(bx));
    }

    fn finish(self) -> Bx {
        let mut parts: Vec<Bx> = Vec::new();
        let count = self.pieces.len();
        for (index, piece) in self.pieces.into_iter().enumerate() {
            match piece {
                Piece::Text(mut text) => {
                    if index == 0 {
                        text = text.trim_start().to_string();
                    }
                    if index + 1 == count {
                        text = text.trim_end().to_string();
                    }
                    parts.push(Bx::text(&text));
                }
                Piece::Boxed(bx) => parts.push(bx),
            }
        }
        hcat(parts)
    }
}

#[derive(Clone, Copy)]
struct Cx {
    block: bool,
    compact: bool,
}

struct Renderer;

impl Renderer {
    fn render(&self, node: &Node, cx: Cx, depth: usize) -> Bx {
        let mut out = Out::new(cx.compact);
        self.emit_node(node, cx, &mut out, None, depth);
        out.finish()
    }

    fn linear(&self, node: &Node, cx: Cx, depth: usize) -> String {
        self.render(node, Cx { block: false, ..cx }, depth).rows.join(" ")
    }

    fn emit_seq(&self, nodes: &[Node], cx: Cx, out: &mut Out, depth: usize) -> Option<Kind> {
        let mut previous: Option<Kind> = None;
        for (index, node) in nodes.iter().enumerate() {
            let kind = self.emit_node(node, cx, out, previous, depth);
            if kind == Some(Kind::Op) {
                let glue = match nodes.get(index + 1) {
                    None | Some(Node::Space(_) | Node::Delimited { .. }) => true,
                    Some(Node::Atom(_, next)) => matches!(next, Kind::Bin | Kind::Rel | Kind::Punct | Kind::Close | Kind::Open),
                    _ => false,
                };
                if !glue {
                    out.soft();
                }
            }
            if let Some(kind) = kind {
                previous = Some(kind);
            }
        }
        previous
    }

    /// Returns the node's spacing class, or `None` when it should not change it.
    fn emit_node(&self, node: &Node, cx: Cx, out: &mut Out, previous: Option<Kind>, depth: usize) -> Option<Kind> {
        if depth > MAX_DEPTH * 3 {
            return Some(Kind::Ord);
        }
        let depth = depth + 1;
        match node {
            Node::Atom(text, kind) => {
                match kind {
                    Kind::Bin => {
                        if matches!(previous, None | Some(Kind::Bin | Kind::Rel | Kind::Open | Kind::Punct)) {
                            out.text(text);
                        } else {
                            out.soft();
                            out.text(text);
                            out.soft();
                        }
                    }
                    Kind::Rel => {
                        out.soft();
                        out.text(text);
                        out.soft();
                    }
                    Kind::Punct => {
                        out.text(text);
                        out.soft();
                    }
                    _ => out.text(text),
                }
                if text.is_empty() {
                    None
                } else {
                    Some(*kind)
                }
            }
            Node::Raw(text) => {
                let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if text.starts_with(char::is_whitespace) {
                    out.hard(1);
                }
                out.text(&collapsed);
                if text.ends_with(char::is_whitespace) && !collapsed.is_empty() {
                    out.hard(1);
                }
                Some(Kind::Ord)
            }
            Node::Space(count) => {
                out.hard(*count);
                None
            }
            Node::Seq(nodes) => {
                Some(self.emit_seq(nodes, cx, out, depth).unwrap_or(Kind::Ord))
            }
            Node::BigOp { text, .. } => {
                out.text(text);
                Some(Kind::Op)
            }
            Node::Script { base, sub, sup } => self.emit_script(base, sub.as_deref(), sup.as_deref(), cx, out, depth),
            Node::Frac(numerator, denominator) => {
                if cx.block {
                    let top = self.render(numerator, Cx { block: true, compact: false }, depth);
                    let bottom = self.render(denominator, Cx { block: true, compact: false }, depth);
                    out.boxed(frac_box(top, bottom));
                } else {
                    let top = self.linear(numerator, cx, depth);
                    let bottom = self.linear(denominator, cx, depth);
                    let top = if simple_numerator(&top) { top } else { format!("({top})") };
                    let bottom = if simple_denominator(&bottom) { bottom } else { format!("({bottom})") };
                    out.text(&format!("{top}/{bottom}"));
                }
                Some(Kind::Ord)
            }
            Node::Binom(top, bottom) => {
                if cx.block {
                    let stacked = vcat_centered(vec![self.render(top, Cx { block: true, compact: false }, depth), self.render(bottom, Cx { block: true, compact: false }, depth)], 0);
                    let height = stacked.height();
                    let base = stacked.base;
                    out.boxed(hcat(vec![tall_delimiter("(", height, base), stacked, tall_delimiter(")", height, base)]));
                } else {
                    out.text(&format!("C({},{})", self.linear(top, Cx { compact: true, ..cx }, depth), self.linear(bottom, Cx { compact: true, ..cx }, depth)));
                }
                Some(Kind::Ord)
            }
            Node::Sqrt { index, body } => {
                self.emit_sqrt(index.as_deref(), body, cx, out, depth);
                Some(Kind::Ord)
            }
            Node::Accent { body, mark, all } => {
                let text = self.linear(body, cx, depth);
                out.text(&apply_accent(&text, *mark, *all));
                Some(Kind::Ord)
            }
            Node::Delimited { left, body, right } => {
                if cx.block {
                    let inner = self.render(body, Cx { block: true, compact: false }, depth);
                    if inner.height() == 1 {
                        out.text(left);
                        out.text(inner.rows[0].trim());
                        out.text(right);
                    } else {
                        let (height, base) = (inner.height(), inner.base);
                        out.boxed(hcat(vec![tall_delimiter(left, height, base), inner, tall_delimiter(right, height, base)]));
                    }
                } else {
                    out.text(left);
                    let mut inner = Out::new(cx.compact);
                    self.emit_node(body, cx, &mut inner, None, depth);
                    out.text(&inner.finish().rows.join(" "));
                    out.text(right);
                }
                Some(Kind::Ord)
            }
            Node::Grid(grid) => {
                self.emit_grid(grid, cx, out, depth);
                Some(Kind::Ord)
            }
            Node::Break | Node::Amp => {
                out.hard(1);
                None
            }
        }
    }

    fn script_text(&self, node: &Node, sup: bool, cx: Cx, depth: usize) -> String {
        let text = self.linear(node, Cx { block: false, compact: true }, depth).trim().to_string();
        if text.is_empty() {
            return String::new();
        }
        if let Some(mapped) = map_script(&text, sup) {
            return mapped;
        }
        let _ = cx;
        let marker = if sup { '^' } else { '_' };
        if text.chars().count() == 1 {
            format!("{marker}{text}")
        } else {
            format!("{marker}({text})")
        }
    }

    fn emit_script(&self, base: &Node, sub: Option<&Node>, sup: Option<&Node>, cx: Cx, out: &mut Out, depth: usize) -> Option<Kind> {
        if let Node::BigOp { text, limits } = base {
            if cx.block && (sub.is_some() || sup.is_some()) {
                let limit_cx = Cx { block: true, compact: true };
                let upper = sup.map(|node| self.render(node, limit_cx, depth));
                let lower = sub.map(|node| self.render(node, limit_cx, depth));
                if *limits {
                    let mut parts = Vec::new();
                    let mut base_part = 0;
                    if let Some(upper) = upper {
                        parts.push(upper);
                        base_part = 1;
                    }
                    parts.push(Bx::text(text));
                    if let Some(lower) = lower {
                        parts.push(lower);
                    }
                    out.boxed(vcat_centered(parts, base_part));
                    return Some(Kind::Op);
                }
                let mappable = sup.is_none_or(|node| map_script(&self.linear(node, Cx { block: false, compact: true }, depth), true).is_some()) && sub.is_none_or(|node| map_script(&self.linear(node, Cx { block: false, compact: true }, depth), false).is_some());
                if !mappable {
                    let script_width = upper.as_ref().map_or(0, |bx| bx.width).max(lower.as_ref().map_or(0, |bx| bx.width));
                    let operator_width = text.width();
                    let indent = " ".repeat(operator_width);
                    let mut rows = Vec::new();
                    let mut base = 0;
                    if let Some(upper) = &upper {
                        rows.extend(upper.rows.iter().map(|row| format!("{indent}{}", pad_row(row, script_width))));
                        base = upper.height();
                    }
                    rows.push(format!("{text}{}", " ".repeat(script_width)));
                    if let Some(lower) = &lower {
                        rows.extend(lower.rows.iter().map(|row| format!("{indent}{}", pad_row(row, script_width))));
                    }
                    out.boxed(Bx { rows, width: operator_width + script_width, base });
                    return Some(Kind::Op);
                }
            }
        }
        let kind = self.emit_node(base, cx, out, None, depth);
        if let Some(node) = sub {
            let text = self.script_text(node, false, cx, depth);
            out.text(&text);
        }
        if let Some(node) = sup {
            let text = self.script_text(node, true, cx, depth);
            out.text(&text);
        }
        if kind == Some(Kind::Op) {
            Some(Kind::Op)
        } else {
            Some(Kind::Ord)
        }
    }

    fn emit_sqrt(&self, index: Option<&Node>, body: &Node, cx: Cx, out: &mut Out, depth: usize) {
        let prefix = match index {
            None => "√".to_string(),
            Some(node) => {
                let text = self.linear(node, Cx { block: false, compact: true }, depth);
                match text.trim() {
                    "3" => "∛".to_string(),
                    "4" => "∜".to_string(),
                    other => match map_script(other, true) {
                        Some(mapped) => format!("{mapped}√"),
                        None => format!("({other})√"),
                    },
                }
            }
        };
        // One row in inline and display alike: a radical overbar on its own row reads as detached.
        let linear = self.linear(body, cx, depth);
        if is_run(&linear) {
            out.text(&format!("{prefix}{linear}"));
        } else {
            out.text(&format!("{prefix}({linear})"));
        }
    }

    fn emit_grid(&self, grid: &Grid, cx: Cx, out: &mut Out, depth: usize) {
        if !cx.block {
            let separator = match grid.kind {
                GridKind::Matrix => ", ",
                _ => " ",
            };
            let rows: Vec<String> = grid.rows.iter().map(|row| row.iter().map(|cell| self.linear(cell, cx, depth)).filter(|text| !text.is_empty()).collect::<Vec<_>>().join(separator)).collect();
            out.text(&grid.left);
            out.text(&rows.join("; "));
            out.text(&grid.right);
            return;
        }
        let cells: Vec<Vec<Bx>> = grid.rows.iter().map(|row| row.iter().map(|cell| self.render(cell, Cx { block: true, compact: false }, depth)).collect()).collect();
        let columns = cells.iter().map(Vec::len).max().unwrap_or(0);
        let mut widths = vec![0usize; columns];
        for row in &cells {
            for (column, cell) in row.iter().enumerate() {
                widths[column] = widths[column].max(cell.width);
            }
        }
        let align = |column: usize| match grid.kind {
            GridKind::Cases => Align::Left,
            GridKind::Align if column % 2 == 0 => Align::Right,
            GridKind::Align => Align::Left,
            _ => Align::Center,
        };
        let gap = if grid.kind == GridKind::Align { 1 } else { 2 };
        let tall = cells.iter().any(|row| row.iter().any(|cell| cell.height() > 1));
        let total_width: usize = widths.iter().sum::<usize>() + gap * columns.saturating_sub(1);
        let mut rows: Vec<String> = Vec::new();
        for (row_index, row) in cells.iter().enumerate() {
            let mut parts = Vec::new();
            for column in 0..columns {
                if column > 0 {
                    parts.push(Bx::text(&" ".repeat(gap)));
                }
                let cell = row.get(column).cloned().unwrap_or_else(|| Bx::text(""));
                parts.push(cell.padded(widths[column], align(column)));
            }
            let joined = hcat(parts);
            if row_index > 0 && tall {
                rows.push(" ".repeat(total_width));
            }
            rows.extend(joined.rows.iter().map(|text| pad_row(text, total_width)));
        }
        if rows.is_empty() {
            return;
        }
        let height = rows.len();
        let base = (height - 1) / 2;
        let body = Bx { rows, width: total_width, base };
        if grid.left.is_empty() && grid.right.is_empty() {
            out.boxed(body);
        } else {
            out.boxed(hcat(vec![tall_delimiter(&grid.left, height, base), body, tall_delimiter(&grid.right, height, base)]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inline(source: &str) -> String {
        to_inline(source)
    }

    #[test]
    fn greek_operators_and_relations_become_unicode() {
        assert_eq!(inline(r"\alpha + \beta"), "α + β");
        assert_eq!(inline(r"\Gamma \Omega"), "ΓΩ");
        assert_eq!(inline(r"a \leq b \neq c"), "a ≤ b ≠ c");
        assert_eq!(inline(r"x \to \infty"), "x → ∞");
        assert_eq!(inline(r"A \Rightarrow B"), "A ⇒ B");
        assert_eq!(inline(r"\forall x \in \mathbb{R}"), "∀x ∈ ℝ");
        assert_eq!(inline(r"\partial f \cdot \nabla g \times h"), "∂f · ∇g × h");
        assert_eq!(inline(r"a \pm b"), "a ± b");
        assert_eq!(inline(r"x \approx y"), "x ≈ y");
        assert_eq!(inline(r"\exists! x"), "∃!x");
    }

    #[test]
    fn font_commands_strip_to_their_content() {
        assert_eq!(inline(r"\mathbf{v} = \mathrm{d}x"), "v = dx");
        assert_eq!(inline(r"\text{if } x > 0"), "if x > 0");
        assert_eq!(inline(r"\operatorname{rank} A"), "rank A");
        assert_eq!(inline(r"\left( x \right)"), "(x)");
        assert_eq!(inline(r"\left\{ x \right\}"), "{x}");
        assert_eq!(inline(r"\left. x \right|"), "x|");
        assert_eq!(inline(r"\displaystyle x"), "x");
    }

    #[test]
    fn spacing_commands_become_spaces() {
        assert_eq!(inline(r"a\,b"), "a b");
        assert_eq!(inline(r"a\;b"), "a b");
        assert_eq!(inline(r"a\quad b"), "a  b");
        assert_eq!(inline(r"a\qquad b"), "a    b");
        assert_eq!(inline(r"a\!b"), "ab");
    }

    #[test]
    fn scripts_use_unicode_when_every_character_has_one() {
        assert_eq!(inline("x^2"), "x²");
        assert_eq!(inline("a_1"), "a₁");
        assert_eq!(inline("x^{n+1}"), "xⁿ⁺¹");
        assert_eq!(inline("x_{i}^{2}"), "xᵢ²");
        assert_eq!(inline("E = mc^2"), "E = mc²");
        assert_eq!(inline("x_{i=1}"), "xᵢ₌₁");
        assert_eq!(inline("e^{-x}"), "e⁻ˣ");
        assert_eq!(inline("e^{-x^2}"), "e⁻ˣ²");
    }

    #[test]
    fn scripts_fall_back_to_parenthesised_text() {
        assert_eq!(inline("x^{a+q}"), "x^(a+q)");
        assert_eq!(inline("x_{ab}"), "x_(ab)");
        assert_eq!(inline("x^q"), "x^q");
        assert_eq!(inline("a_{\\gamma\\delta}"), "a_(γδ)");
        assert_eq!(inline("x^{\\frac{1}{2}}"), "x^(1/2)");
    }

    #[test]
    fn fractions_flatten_with_parentheses_for_compound_operands() {
        assert_eq!(inline(r"\frac{a}{b}"), "a/b");
        assert_eq!(inline(r"\frac{1}{2}"), "1/2");
        assert_eq!(inline(r"\frac{a+b}{c}"), "(a + b)/c");
        assert_eq!(inline(r"\frac{a}{b+c}"), "a/(b + c)");
        assert_eq!(inline(r"\frac{dy}{dx}"), "dy/dx");
        assert_eq!(inline(r"\frac{x}{2a}"), "x/(2a)");
        assert_eq!(inline(r"\frac12"), "1/2");
        assert_eq!(inline(r"{a \over b}"), "a/b");
    }

    #[test]
    fn roots_use_the_radical_sign() {
        assert_eq!(inline(r"\sqrt{x}"), "√x");
        assert_eq!(inline(r"\sqrt{x+1}"), "√(x + 1)");
        assert_eq!(inline(r"\sqrt[3]{x}"), "∛x");
        assert_eq!(inline(r"\sqrt[n]{x}"), "ⁿ√x");
        assert_eq!(inline(r"\sqrt[k+1]{x}"), "ᵏ⁺¹√x");
        assert_eq!(inline(r"\sqrt2"), "√2");
    }

    #[test]
    fn nested_braces_and_big_operators_convert() {
        assert_eq!(inline(r"\sum_{i=1}^n i"), "∑ᵢ₌₁ⁿ i");
        assert_eq!(inline(r"\displaystyle \sum_{i=1}^n i"), "∑ᵢ₌₁ⁿ i");
        assert_eq!(inline(r"\int_0^1 f(x)\,dx"), "∫₀¹ f(x) dx");
        assert_eq!(inline(r"\prod_{k=1}^{n} a_k"), "∏ₖ₌₁ⁿ aₖ");
        assert_eq!(inline(r"{{{a}}}"), "a");
        assert_eq!(inline(r"\frac{\sqrt{a}}{\frac{b}{c}}"), "√a/(b/c)");
        assert_eq!(inline(r"\lim_{x \to 0} \frac{\sin x}{x}"), "lim_(x→0) (sin x)/x");
        assert_eq!(inline(r"\sin(x) + \cos x"), "sin(x) + cos x");
    }

    #[test]
    fn accents_environments_and_blackboard_bold() {
        assert_eq!(inline(r"\hat{x}"), "x\u{302}");
        assert_eq!(inline(r"\vec{v}"), "v\u{20D7}");
        assert_eq!(inline(r"\mathbb{N} \subset \mathbb{Z}"), "ℕ ⊂ ℤ");
        assert_eq!(inline(r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}"), "(a, b; c, d)");
        assert_eq!(inline(r"\binom{n}{k}"), "C(n,k)");
    }

    #[test]
    fn user_macros_are_expanded_and_definitions_vanish() {
        assert_eq!(inline(r"\newcommand{\R}{\mathbb{R}} x \in \R"), "x ∈ ℝ");
        assert_eq!(inline(r"\newcommand{\norm}[1]{\lVert #1 \rVert} \norm{x}"), "‖x‖");
        assert_eq!(inline(r"\def\half{\frac12} \half"), "1/2");
        assert_eq!(inline(r"\DeclareMathOperator{\Tr}{Tr} \Tr A"), "Tr A");
        assert!(!inline(r"\newcommand{\a}{\a\a} \a").is_empty());
        assert_eq!(inline(r"\newcommand{\R}{\mathbb{R}}"), "");
    }

    #[test]
    fn unknown_commands_stay_readable() {
        assert_eq!(inline(r"\foo x"), "foo x");
        assert_eq!(inline(r"\unknowncmd{a}"), "unknowncmd a");
    }

    #[test]
    fn malformed_input_never_panics_and_stays_bounded() {
        let inputs = [
            "{", "}", "}}}{{", r"\frac{a", r"\frac", r"\frac{}{", r"\sqrt[", r"\sqrt[3", r"\left(", r"\right)", r"\left", r"\begin{pmatrix} a", r"\begin{", r"\end{x}", r"\begin{cases} a & b \\", "^", "_", "x^", "x_", "x^^2", r"\", r"\\", "&&", "%", "% comment", r"\newcommand", r"\newcommand{\a", r"\def", r"\def\a#1", r"\text{", r"\text{unclosed", r"\mathbb{", r"\operatorname*", "$", r"\over", r"a \over", r"\not", r"\hat", r"\xrightarrow[", "日本語 \\alpha ü", "\u{0}\u{1}\u{7f}",
        ];
        for input in inputs {
            let _ = to_inline(input);
            let _ = to_block(input);
        }
        let deep = "{".repeat(5000) + &"}".repeat(5000);
        let _ = to_inline(&deep);
        let _ = to_block(&deep);
        let frac = r"\frac{".repeat(2000);
        let _ = to_inline(&frac);
        let _ = to_block(&frac);
        let scripts = "x^".repeat(3000);
        let _ = to_block(&scripts);
        let explosive = r"\def\a{\b\b}\def\b{\c\c}\def\c{\d\d}\def\d{\e\e}\def\e{\f\f}\def\f{x}\a\a\a\a\a\a";
        let _ = to_block(explosive);
        let _ = to_inline(&r"\def\a{\a\a}\a".repeat(50));
    }

    #[test]
    fn pseudo_random_latex_soup_never_panics() {
        let pieces = ["\\frac", "\\sqrt", "{", "}", "^", "_", "\\left(", "\\right)", "\\begin{pmatrix}", "\\end{pmatrix}", "&", "\\\\", "x", "1", "+", "\\sum", "\\int", "[", "]", "\\over", " ", "\\alpha", "\\text{", "\\mathbb{R}", "\\hat", "\\not", "\\def\\a#1{#1#1}", "\\a", "\\begin{cases}", "\\end{cases}", "\\lim", "%", "$", "é", "\\"];
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..4000 {
            let mut source = String::new();
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let length = 1 + (state >> 60) as usize * 3;
            for _ in 0..length {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                source.push_str(pieces[(state >> 33) as usize % pieces.len()]);
            }
            let _ = to_inline(&source);
            let rows = to_block(&source);
            assert!(!rows.is_empty());
        }
    }

    #[test]
    fn block_fractions_stack_with_a_bar() {
        let rows = to_block(r"\frac{a}{b}");
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert!(rows[1].contains('─'));
        assert_eq!(rows[0].trim(), "a");
        assert_eq!(rows[2].trim(), "b");
        let widths: Vec<usize> = rows.iter().map(|row| row.width()).collect();
        assert!(widths.iter().all(|width| *width == widths[0]), "{rows:?}");
    }

    #[test]
    fn block_quadratic_formula_keeps_the_radical_on_the_numerator_row() {
        let rows = to_block(r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}");
        let text = rows.join("\n");
        assert_eq!(rows.len(), 3, "numerator, bar and denominator on consecutive rows\n{text}");
        assert!(rows[0].contains("−b ± √(b² − 4ac)"), "{text}");
        assert!(rows[1].contains("x =") && rows[1].contains("────"), "{text}");
        assert!(rows[2].contains("2a"), "{text}");
        assert!(!text.contains('\u{0305}') && rows.iter().all(|row| !row.trim().is_empty()), "no detached overbar row and no blank row\n{text}");
        let bare = to_block(r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}");
        assert_eq!(bare.len(), 3, "{bare:?}");
        assert!(bare[0].contains("−b ± √(b² − 4ac)") && bare[2].contains("2a"), "{bare:?}");
    }

    #[test]
    fn radicals_are_single_row_in_inline_and_display() {
        assert_eq!(to_inline(r"\sqrt{x}"), "√x");
        assert_eq!(to_inline(r"\sqrt{b^2 - 4ac}"), "√(b² − 4ac)");
        assert_eq!(to_block(r"\sqrt{x}"), vec!["√x".to_string()]);
        assert_eq!(to_block(r"\sqrt{b^2 - 4ac}"), vec!["√(b² − 4ac)".to_string()]);
        assert_eq!(to_block(r"\sqrt[3]{x+1}"), vec!["∛(x + 1)".to_string()]);
    }

    #[test]
    fn stacked_fractions_have_no_blank_row_and_use_the_proper_minus() {
        for source in [r"\frac{a-b}{c-d}", r"\frac{\frac{1}{2}}{3}", r"\frac{\sqrt{x}}{\sqrt{y+1}}", r"\frac{a}{b} - \frac{c}{d}"] {
            let rows = to_block(source);
            assert!(rows.iter().all(|row| !row.trim().is_empty()), "blank row inside {source}: {rows:?}");
        }
        assert_eq!(to_inline("a - b"), "a − b");
        assert_eq!(to_inline("-1"), "−1");
        assert!(!to_block(r"\frac{a-b}{c-d}").join("").contains('-'), "ASCII hyphen-minus must not appear");
    }

    #[test]
    fn block_sums_put_limits_above_and_below() {
        let rows = to_block(r"\sum_{i=1}^{n} i^2");
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert!(rows[0].contains('n') && !rows[0].contains('∑'));
        assert!(rows[1].contains("∑") && rows[1].contains("i²"));
        assert!(rows[2].contains("i=1"));
        let sum_column = rows[1].chars().position(|character| character == '∑').unwrap();
        assert_eq!(rows[0].chars().position(|character| character == 'n').unwrap(), sum_column, "{rows:?}");
    }

    #[test]
    fn block_integrals_keep_simple_limits_inline_and_stack_large_ones() {
        assert_eq!(to_block(r"\int_0^1 x\,dx"), vec!["∫₀¹ x dx".to_string()]);
        let rows = to_block(r"\int_{-\infty}^{\infty} f");
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert!(rows[0].contains('∞') && rows[1].contains('∫') && rows[2].contains("−∞"), "{rows:?}");
    }

    #[test]
    fn block_matrices_get_tall_brackets() {
        let rows = to_block(r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}");
        assert_eq!(rows, vec!["⎛1  2⎞".to_string(), "⎝3  4⎠".to_string()]);
        let cases = to_block(r"f(x) = \begin{cases} 0 & x < 0 \\ 1 & x \geq 0 \end{cases}");
        assert_eq!(cases.len(), 2, "{cases:?}");
        assert!(cases[0].contains('⎧') && cases[1].contains('⎩'), "{cases:?}");
    }

    #[test]
    fn block_align_lines_up_on_the_ampersand() {
        let rows = to_block(r"a &= b + c \\ dd &= e");
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(rows[0].find('='), rows[1].find('='), "{rows:?}");
    }

    #[test]
    fn block_without_two_dimensional_parts_is_a_single_row() {
        assert_eq!(to_block("E = mc^2"), vec!["E = mc²".to_string()]);
        assert_eq!(to_block(""), vec![String::new()]);
    }

    #[test]
    fn wrap_text_splits_on_words_and_long_words() {
        assert_eq!(wrap_text("aa bb cc dd", 5), vec!["aa bb", "cc dd"]);
        assert_eq!(wrap_text("abcdefgh", 3), vec!["abc", "def", "gh"]);
        assert_eq!(wrap_text("", 3), vec![String::new()]);
    }
}
