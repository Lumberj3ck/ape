//! Formulas as plain characters, for the native reading view. The plugin window sets them
//! properly.

const NAMES: &[(&str, &str)] = &[
    ("alpha", "α"), ("beta", "β"), ("gamma", "γ"), ("delta", "δ"), ("epsilon", "ε"), ("varepsilon", "ε"), ("zeta", "ζ"), ("eta", "η"),
    ("theta", "θ"), ("iota", "ι"), ("kappa", "κ"), ("lambda", "λ"), ("mu", "μ"), ("nu", "ν"), ("xi", "ξ"), ("pi", "π"), ("rho", "ρ"),
    ("sigma", "σ"), ("tau", "τ"), ("phi", "φ"), ("varphi", "φ"), ("chi", "χ"), ("psi", "ψ"), ("omega", "ω"), ("Gamma", "Γ"),
    ("Delta", "Δ"), ("Theta", "Θ"), ("Lambda", "Λ"), ("Xi", "Ξ"), ("Pi", "Π"), ("Sigma", "Σ"), ("Phi", "Φ"), ("Psi", "Ψ"), ("Omega", "Ω"),
    ("sum", "∑"), ("prod", "∏"), ("int", "∫"), ("partial", "∂"), ("nabla", "∇"), ("infty", "∞"), ("pm", "±"), ("mp", "∓"), ("times", "×"),
    ("cdot", "·"), ("div", "÷"), ("leq", "≤"), ("le", "≤"), ("geq", "≥"), ("ge", "≥"), ("neq", "≠"), ("ne", "≠"), ("approx", "≈"),
    ("equiv", "≡"), ("sim", "∼"), ("propto", "∝"), ("in", "∈"), ("notin", "∉"), ("subset", "⊂"), ("subseteq", "⊆"), ("cup", "∪"),
    ("cap", "∩"), ("emptyset", "∅"), ("forall", "∀"), ("exists", "∃"), ("neg", "¬"), ("land", "∧"), ("lor", "∨"), ("to", "→"),
    ("rightarrow", "→"), ("leftarrow", "←"), ("Rightarrow", "⇒"), ("Leftarrow", "⇐"), ("Leftrightarrow", "⇔"), ("iff", "⇔"), ("mapsto", "↦"),
    ("ldots", "…"), ("cdots", "⋯"), ("dots", "…"), ("angle", "∠"), ("circ", "∘"), ("ell", "ℓ"), ("hbar", "ℏ"), ("quad", "  "), ("qquad", "    "),
    ("left", ""), ("right", ""), ("displaystyle", ""), ("limits", ""), ("text", ""), ("mathrm", ""), ("mathbf", ""), ("mathit", ""), ("mathcal", ""),
    ("operatorname", ""), ("big", ""), ("Big", ""),
];
const RAISED: (&str, &str) = ("0123456789+-=()nixyabcdekmpt", "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ⁿⁱˣʸᵃᵇᶜᵈᵉᵏᵐᵖᵗ");
const LOWERED: (&str, &str) = ("0123456789+-=()aeoxijknmpt", "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₐₑₒₓᵢⱼₖₙₘₚₜ");

pub fn plain(tex: &str) -> String {
    let mut rest = tex.trim();
    let mut out = String::new();
    while !rest.is_empty() {
        let (text, after) = piece(rest, 0);
        out.push_str(&text);
        rest = after;
    }
    out
}

/// Reads one letter, command or `{group}`.
fn piece(tex: &str, depth: usize) -> (String, &str) {
    let Some(first) = tex.chars().next() else { return (String::new(), "") };
    let after = &tex[first.len_utf8()..];
    // Deeper than any real formula.
    if depth > 40 {
        return (first.to_string(), after);
    }
    match first {
        '{' => {
            let (mut out, mut rest) = (String::new(), after);
            while !rest.is_empty() {
                if let Some(end) = rest.strip_prefix('}') {
                    return (out, end);
                }
                let (text, next) = piece(rest, depth + 1);
                out.push_str(&text);
                rest = next;
            }
            (out, rest)
        }
        '^' | '_' => {
            let (text, rest) = piece(after.trim_start(), depth + 1);
            if text.is_empty() {
                return (first.to_string(), rest);
            }
            let (from, to) = if first == '^' { RAISED } else { LOWERED };
            let small: Option<String> = text.chars().map(|c| from.chars().position(|f| f == c).and_then(|i| to.chars().nth(i))).collect();
            let text = small.unwrap_or_else(|| if text.chars().count() == 1 { format!("{first}{text}") } else { format!("{first}({text})") });
            (text, rest)
        }
        '\\' => {
            let len = after.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(after.len());
            if len == 0 {
                let symbol = after.chars().next().unwrap_or(' ');
                let rest = &after[symbol.len_utf8().min(after.len())..];
                let text = match symbol {
                    '\\' => "\n".into(),
                    ',' | ';' | ':' | ' ' => " ".into(),
                    '!' => String::new(),
                    c => c.to_string(),
                };
                return (text, rest);
            }
            let (name, rest) = after.split_at(len);
            let argument = |rest: &'_ str| -> (String, usize) {
                let (text, end) = piece(rest.trim_start(), depth + 1);
                (text, rest.len() - end.len())
            };
            let group = |t: String| if t.chars().count() > 1 { format!("({t})") } else { t };
            match name {
                "frac" | "dfrac" | "tfrac" => {
                    let (top, used) = argument(rest);
                    let (bottom, more) = argument(&rest[used..]);
                    (format!("{}/{}", group(top), group(bottom)), &rest[used + more..])
                }
                "sqrt" => {
                    let (inner, used) = argument(rest);
                    (format!("√{}", group(inner)), &rest[used..])
                }
                "begin" | "end" => (String::new(), &rest[argument(rest).1..]),
                _ => match NAMES.iter().find(|n| n.0 == name) {
                    Some((_, text)) => (text.to_string(), rest),
                    None => (name.to_owned(), rest),
                },
            }
        }
        '&' => (" ".into(), after),
        c => (c.to_string(), after),
    }
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn formulas() {
        for (tex, want) in [
            ("E = mc^2", "E = mc²"),
            (r"\frac{a+b}{2} \leq \sqrt{x_i}", "(a+b)/2 ≤ √(xᵢ)"),
            (r"\sum_{i=0}^{n} \alpha^{Q}", "∑ᵢ₌₀ⁿ α^Q"),
            (r"\begin{matrix} a & b \\ c \end{matrix}", " a   b \n c "),
            (r"\sin x \{ 1 \}", "sin x { 1 }"),
            ("{", ""), ("^", "^"), (r"\", " "), (r"\frac", "/"), ("é^é", "é^é"),
        ] {
            assert_eq!(plain(tex), want, "{tex}");
        }
        plain(&"{".repeat(100_000));
        plain(&"^".repeat(100_000));
    }
}
