//! How close two short texts are in meaning, worked out on this computer.
//!
//! `assets/meaning` holds potion-base-8M (MIT, github.com/MinishLab/model2vec), a table
//! with one vector for each piece of a word, stored in 8 bits. A text is the average of
//! its pieces, so there is no model to run and nothing to keep between notes.
use std::{collections::HashMap, sync::LazyLock};

const SIZE: usize = 256;
/// Stands for anything the table doesn't know, and is left out.
const UNKNOWN: usize = 1;
const LONGEST_WORD: usize = 100;

static WORDS: LazyLock<HashMap<&str, usize>> = LazyLock::new(|| {
    let words = include_str!("../assets/meaning/words.txt").split('\n');
    words.enumerate().map(|(i, w)| (w, i)).collect()
});
/// A scale for each row, then the rows.
static VECTORS: &[u8] = include_bytes!("../assets/meaning/vectors.bin");

/// The direction a text points in, or `None` when no word in it is known.
pub fn vector(text: &str) -> Option<Vec<f32>> {
    let mut sum = vec![0.0; SIZE];
    for id in pieces(text).into_iter().filter(|id| *id != UNKNOWN) {
        let scale = VECTORS[id * 4..][..4].try_into().map(f32::from_le_bytes);
        let row = &VECTORS[WORDS.len() * 4 + id * SIZE..][..SIZE];
        for (total, value) in sum.iter_mut().zip(row) {
            *total += *value as i8 as f32 * scale.unwrap_or_default();
        }
    }
    let length = sum.iter().map(|v| v * v).sum::<f32>().sqrt();
    (length > 0.0).then(|| sum.into_iter().map(|v| v / length).collect())
}

/// From -1 to 1; higher is closer.
pub fn closeness(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// The rows a text is made of: whole words where the table has them, else the longest
/// pieces that make them up.
fn pieces(text: &str) -> Vec<usize> {
    let mut out = vec![];
    for word in split(text) {
        let ends: Vec<_> = word.char_indices().map(|(i, _)| i).skip(1).collect();
        let ends: Vec<_> = ends.into_iter().chain([word.len()]).collect();
        let (mut start, mut found) = (0, vec![]);
        while start < word.len() && ends.len() <= LONGEST_WORD {
            let part = |end: usize| match start {
                0 => WORDS.get(&word[..end]),
                _ => WORDS.get(format!("##{}", &word[start..end]).as_str()),
            };
            let ends = ends.iter().rev().take_while(|end| **end > start);
            let Some((end, id)) = ends.filter_map(|end| Some((*end, *part(*end)?))).next() else {
                break;
            };
            found.push(id);
            start = end;
        }
        match start == word.len() {
            true => out.extend(found),
            false => out.push(UNKNOWN),
        }
    }
    out
}

/// Lower-case words, with each punctuation mark on its own.
fn split(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut inside = false;
    for c in text.chars().flat_map(char::to_lowercase).map(plain_letter) {
        if c.is_whitespace() || c.is_control() {
            inside = false;
        } else if !c.is_alphanumeric() {
            out.push(c.into());
            inside = false;
        } else if inside && let Some(word) = out.last_mut() {
            word.push(c);
        } else {
            out.push(c.into());
            inside = true;
        }
    }
    out
}

fn plain_letter(c: char) -> char {
    match c {
        'à'..='å' => 'a',
        'ç' => 'c',
        'è'..='ë' => 'e',
        'ì'..='ï' => 'i',
        'ñ' => 'n',
        'ò'..='ö' => 'o',
        'ù'..='ü' => 'u',
        'ý' | 'ÿ' => 'y',
        c => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_read_as_the_original_reads_them() {
        // From the tokenizers and model2vec libraries.
        let same = |text, ids: &[usize]| assert_eq!(pieces(text), ids, "{text}");
        same(
            "My computer dies without the charger!",
            &[1032, 2280, 7295, 1308, 1002, 2721, 1105, 5],
        );
        same(
            "Café près d’Orléans, GTFS xv6",
            &[
                6674, 2659, 1021, 46, 527, 4985, 16, 13187, 9349, 14572, 1581,
            ],
        );
        let a = vector("My computer dies without the charger!").unwrap();
        for (text, expected) in [
            ("Laptop replacement: Battery lasts forty minutes", 0.3144),
            ("Guitar lessons", 0.0204),
        ] {
            let got = closeness(&a, &vector(text).unwrap());
            assert!((got - expected).abs() < 0.005, "{text}: {got}");
        }
        assert_eq!(vector(" "), None);
        assert_eq!(VECTORS.len(), WORDS.len() * (4 + SIZE));
    }
}
