//! Que no se cuele un texto sin traducir (D147): recorre el código de la app
//! y falla si encuentra un literal con letras propias del español fuera de
//! `t!`, `tf!` y `Text::new`, de los comentarios y de los tests.

use std::path::{Path, PathBuf};

/// Literales que no son texto de la interfaz: palabras que se buscan en lo
/// que da Windows, no que se enseñan.
const ALLOWED: &[(&str, &str)] = &[("services/bluetooth.rs", "ratón")];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// El código sin los tests: lo que hay antes del primer `#[cfg(test)]`.
fn without_tests(src: &str) -> &str {
    src.find("#[cfg(test)]").map_or(src, |i| &src[..i])
}

/// Los literales de texto que quedan fuera de comentarios y de las llamadas
/// que traducen, con su línea.
fn bare_literals(src: &str) -> Vec<(usize, String)> {
    let b: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut line = 1;
    let mut i = 0;
    // Profundidad de paréntesis dentro de una llamada que traduce (0: fuera).
    let mut inside = 0usize;
    let starts_call = |i: usize| -> Option<usize> {
        for pat in ["t!(", "tf!(", "Text::new("] {
            let p: Vec<char> = pat.chars().collect();
            if b[i..].starts_with(&p) {
                let before = if i == 0 { ' ' } else { b[i - 1] };
                if !before.is_alphanumeric() && before != '_' {
                    return Some(p.len());
                }
            }
        }
        None
    };
    while i < b.len() {
        let c = b[i];
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && b.get(i + 1) == Some(&'*') {
            while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                if b[i] == '\n' {
                    line += 1;
                }
                i += 1;
            }
            i += 2;
        } else if c == '\'' && b.get(i + 2) == Some(&'\'') {
            // Un carácter suelto como '(' o '"'.
            i += 3;
        } else if c == '\'' && b.get(i + 1) == Some(&'\\') {
            while i < b.len() && !(b[i] == '\'' && i > 0 && b[i - 1] != '\\') {
                i += 1;
            }
            i += 1;
        } else if c == 'r' && (b.get(i + 1) == Some(&'"') || b.get(i + 1) == Some(&'#')) && (i == 0 || !b[i - 1].is_alphanumeric()) {
            // r"..." o r#"..."#.
            let mut j = i + 1;
            let mut hashes = 0;
            while b.get(j) == Some(&'#') {
                hashes += 1;
                j += 1;
            }
            if b.get(j) != Some(&'"') {
                i += 1;
                continue;
            }
            let start = j + 1;
            let mut k = start;
            loop {
                if k >= b.len() {
                    break;
                }
                if b[k] == '"' && (0..hashes).all(|h| b.get(k + 1 + h) == Some(&'#')) {
                    break;
                }
                k += 1;
            }
            let s: String = b[start..k.min(b.len())].iter().collect();
            if inside == 0 {
                out.push((line, s.clone()));
            }
            line += s.matches('\n').count();
            i = k + 1 + hashes;
        } else if c == '"' {
            let mut k = i + 1;
            while k < b.len() && b[k] != '"' {
                if b[k] == '\\' {
                    k += 1;
                }
                k += 1;
            }
            let s: String = b[i + 1..k.min(b.len())].iter().collect();
            if inside == 0 {
                out.push((line, s.clone()));
            }
            line += s.matches('\n').count();
            i = k + 1;
        } else if inside == 0 {
            if let Some(n) = starts_call(i) {
                inside = 1;
                i += n;
            } else {
                i += 1;
            }
        } else {
            if c == '(' {
                inside += 1;
            } else if c == ')' {
                inside -= 1;
            }
            i += 1;
        }
    }
    out
}

fn looks_spanish(s: &str) -> bool {
    s.chars().any(|c| "áéíóúñÁÉÍÓÚÑ¿¡".contains(c))
}

#[test]
fn every_spanish_text_has_its_english() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&root, &mut files);
    let mut bad = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        if rel == "i18n_guard.rs" {
            continue;
        }
        let src = std::fs::read_to_string(f).unwrap();
        for (line, s) in bare_literals(without_tests(&src)) {
            let allowed = ALLOWED.iter().any(|(file, word)| rel == *file && s == *word);
            if looks_spanish(&s) && !allowed {
                bad.push(format!("{rel}:{line}: \"{s}\""));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "textos sin su inglés (use t!, tf! o Text::new):\n{}",
        bad.join("\n")
    );
}

#[test]
fn the_guard_sees_through_comments_and_calls() {
    let src = "// \"comentario\"\nlet a = t!(\"Sí\", \"Yes\");\nlet b = Text::new(\n    \"Atrás\",\n    \"Back\",\n);\nlet c = tf!(\"{n} más\", \"{n} more\", n = f(1));\nlet d = \"sólo\";\nlet e = '(';\nlet f = \"ok\";";
    let found: Vec<(usize, String)> = bare_literals(src).into_iter().filter(|(_, s)| looks_spanish(s)).collect();
    assert_eq!(found, vec![(8, "sólo".to_string())]);
}
