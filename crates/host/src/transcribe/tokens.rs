//! Whisper's tokenizer, enough of it to read the model's output: GPT-2's
//! byte-level pieces back into text, plus the special tokens (start, end,
//! "transcribe", "no timestamps", "no speech") and the language tokens.
//! Turning text into tokens, for timing words of a given text, uses the
//! `tokenizers` crate.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, anyhow};
use candle_transformers::models::whisper as m;

use super::Word;

/// The tokenizer, enough of it to read Whisper's output: GPT-2's byte-level
/// pieces, plus the special tokens.
pub(super) struct Tokens {
    pub(super) pieces: Vec<Vec<u8>>,
    pub(super) encoder: tokenizers::Tokenizer,
    pub(super) sot: u32,
    pub(super) eot: u32,
    pub(super) transcribe: u32,
    pub(super) no_timestamps: u32,
    pub(super) no_speech: u32,
    pub(super) languages: Vec<(String, u32)>,
}

impl Tokens {
    pub(super) fn load(path: &Path) -> Result<Self> {
        #[derive(serde::Deserialize)]
        struct File {
            model: Model,
            added_tokens: Vec<Added>,
        }
        #[derive(serde::Deserialize)]
        struct Model {
            vocab: HashMap<String, u32>,
        }
        #[derive(serde::Deserialize)]
        struct Added {
            id: u32,
            content: String,
        }
        let file: File = serde_json::from_slice(&std::fs::read(path)?).context("read the speech model's words")?;
        let bytes = byte_decoder();
        let size = file.model.vocab.values().chain(file.added_tokens.iter().map(|a| &a.id)).max().map_or(0, |m| m + 1);
        let mut pieces = vec![Vec::new(); size as usize];
        for (piece, id) in &file.model.vocab {
            pieces[*id as usize] = piece.chars().filter_map(|c| bytes.get(&c).copied()).collect();
        }
        let special: HashMap<&str, u32> = file.added_tokens.iter().map(|a| (a.content.as_str(), a.id)).collect();
        let find = |name: &str| special.get(name).copied().ok_or_else(|| anyhow!("the speech model has no {name}"));
        let languages = LANGUAGES
            .iter()
            .filter_map(|code| special.get(format!("<|{code}|>").as_str()).map(|id| (code.to_string(), *id)))
            .collect();
        let encoder =
            tokenizers::Tokenizer::from_file(path).map_err(|e| anyhow!("read the speech model's words: {e}"))?;
        Ok(Self {
            encoder,
            sot: find(m::SOT_TOKEN)?,
            eot: find(m::EOT_TOKEN)?,
            transcribe: find(m::TRANSCRIBE_TOKEN)?,
            no_timestamps: find(m::NO_TIMESTAMPS_TOKEN)?,
            no_speech: m::NO_SPEECH_TOKENS
                .iter()
                .find_map(|t| special.get(t).copied())
                .ok_or_else(|| anyhow!("no-speech"))?,
            pieces,
            languages,
        })
    }

    /// Groups tokens into words with the times of their tokens. A word starts
    /// at a token that begins with a space, or at one of `breaks`; the rest of
    /// a word and its punctuation belong to it, and a "word" of punctuation
    /// alone (a dash, a quote) joins the next. Returns each word and the index
    /// of its first token.
    pub(super) fn group(&self, tokens: &[u32], times: &[(f64, f64)], breaks: &[usize]) -> Vec<(Word, usize)> {
        let mut words: Vec<(Vec<u32>, usize, usize)> = Vec::new(); // tokens, first, last index
        for (i, &t) in tokens.iter().enumerate() {
            let piece = self.pieces.get(t as usize).map_or(&[][..], Vec::as_slice);
            match words.last_mut() {
                Some((toks, _, last)) if piece.first() != Some(&b' ') && !breaks.contains(&i) => {
                    toks.push(t);
                    *last = i;
                }
                _ => words.push((vec![t], i, i)),
            }
        }
        let mut out: Vec<(Word, usize)> = Vec::new();
        let mut carry: Option<(String, usize)> = None;
        for (toks, first, last) in words {
            let text = self.decode(&toks).trim().to_string();
            if !text.chars().any(char::is_alphanumeric) {
                match &mut carry {
                    Some((c, _)) => *c = format!("{c} {text}"),
                    None => carry = Some((text, first)),
                }
                continue;
            }
            let (text, first) = match carry.take() {
                Some((c, f)) => (format!("{c} {text}"), f),
                None => (text, first),
            };
            out.push((Word { text, start: times[first].0, end: times[last].1 }, first));
        }
        if let Some((c, first)) = carry {
            match out.last_mut() {
                Some((w, _)) => w.text = format!("{} {c}", w.text),
                None => out.push((Word { text: c, start: times[first].0, end: times[tokens.len() - 1].1 }, first)),
            }
        }
        out
    }

    pub(super) fn decode(&self, tokens: &[u32]) -> String {
        let bytes: Vec<u8> = tokens
            .iter()
            .filter(|t| **t < self.eot)
            .flat_map(|t| self.pieces.get(*t as usize).into_iter().flatten().copied())
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

/// GPT-2 writes each byte as a printable character; this undoes that.
pub(super) fn byte_decoder() -> HashMap<char, u8> {
    let printable = |b: u8| (b'!'..=b'~').contains(&b) || (0xA1..=0xAC).contains(&b) || (0xAE..=0xFF).contains(&b);
    let mut map = HashMap::new();
    let mut extra = 0u32;
    for b in 0..=255u8 {
        let c = if printable(b) {
            char::from(b)
        } else {
            extra += 1;
            char::from_u32(255 + extra).unwrap()
        };
        map.insert(c, b);
    }
    map
}


const LANGUAGES: [&str; 99] = [
    "en", "zh", "de", "es", "ru", "ko", "fr", "ja", "pt", "tr", "pl", "ca", "nl", "ar", "sv", "it", "id", "hi", "fi",
    "vi", "he", "uk", "el", "ms", "cs", "ro", "da", "hu", "ta", "no", "th", "ur", "hr", "bg", "lt", "la", "mi", "ml",
    "cy", "sk", "te", "fa", "lv", "bn", "sr", "az", "sl", "kn", "et", "mk", "br", "eu", "is", "hy", "ne", "mn", "bs",
    "kk", "sq", "sw", "gl", "mr", "pa", "si", "km", "sn", "yo", "so", "af", "oc", "ka", "be", "tg", "sd", "gu", "am",
    "yi", "lo", "uz", "fo", "ht", "ps", "tk", "nn", "mt", "sa", "lb", "my", "bo", "tl", "mg", "as", "tt", "haw", "ln",
    "ha", "ba", "jw", "su",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_decoder_covers_every_byte() {
        let map = byte_decoder();
        assert_eq!(map.len(), 256);
        assert_eq!(map[&'Ġ'], b' ');
        assert_eq!(map[&'a'], b'a');
    }
}
