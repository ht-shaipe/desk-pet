//! BERT WordPiece 分词器（bge-small-zh 中文 BERT 词表，vocab.txt 每行一个 token）。
//! 手写实现避免引入 HuggingFace tokenizers crate 的原生构建依赖。
//!
//! 规则（BERT basic + WordPiece）：
//! 1. 空白分词、CJK 表意字符逐字成词、标点/符号独立成词；
//! 2. 全词小写（bge-small-zh 为 uncased 词表）；
//! 3. WordPiece 贪婪最长匹配，续接片段加 `##` 前缀，整词无任何匹配时输出一个 `[UNK]`。

use std::collections::HashMap;
use std::path::Path;

use crate::{EmbedError, Result};

const CLS: &str = "[CLS]";
const SEP: &str = "[SEP]";
const UNK: &str = "[UNK]";
const PAD: &str = "[PAD]";

/// WordPiece 分词器。
pub struct WordPieceTokenizer {
    vocab: HashMap<String, u32>,
    unk: u32,
    cls: u32,
    sep: u32,
    pad: u32,
    /// 单条序列最大 token 数（含 [CLS]/[SEP]）
    pub max_len: usize,
}

impl WordPieceTokenizer {
    /// 从 vocab.txt 构建。max_len 含 [CLS]/[SEP]（截断时保留结尾 [SEP]）。
    pub fn from_vocab_file(path: &Path, max_len: usize) -> Result<Self> {
        let raw = std::fs::read_to_string(path)?;
        let mut vocab: HashMap<String, u32> = HashMap::new();
        for (i, line) in raw.lines().enumerate() {
            if !line.is_empty() {
                vocab.insert(line.to_string(), i as u32);
            }
        }
        let req = |t: &str| {
            vocab
                .get(t)
                .copied()
                .ok_or_else(|| EmbedError::Model(format!("词表缺少特殊符号 {t}")))
        };
        Ok(Self {
            unk: req(UNK)?,
            cls: req(CLS)?,
            sep: req(SEP)?,
            pad: req(PAD)?,
            vocab,
            max_len: max_len.max(3),
        })
    }

    /// 分词为 token id 列表（不含特殊符号）。
    pub fn tokenize(&self, text: &str) -> Vec<u32> {
        let mut out = Vec::new();
        for word in basic_split(text) {
            let word = word.to_lowercase();
            if word.is_empty() {
                continue;
            }
            self.word_piece(&word, &mut out);
        }
        out
    }

    /// 编码为完整输入序列：`[CLS] …tokens… [SEP]`，超长截断。
    pub fn encode(&self, text: &str) -> Vec<u32> {
        let mut ids = Vec::with_capacity(self.max_len.min(64));
        ids.push(self.cls);
        for id in self.tokenize(text) {
            // 预留结尾 [SEP] 位置
            if ids.len() + 1 >= self.max_len {
                break;
            }
            ids.push(id);
        }
        ids.push(self.sep);
        ids
    }

    /// 批量编码并对齐填充到批内最长：返回 (ids, attention_mask)。
    pub fn encode_batch_padded(&self, texts: &[String]) -> (Vec<Vec<u32>>, Vec<Vec<u32>>) {
        let enc: Vec<Vec<u32>> = texts.iter().map(|t| self.encode(t)).collect();
        let width = enc.iter().map(|v| v.len()).max().unwrap_or(2).max(2);
        let mut ids = Vec::with_capacity(enc.len());
        let mut mask = Vec::with_capacity(enc.len());
        for row in enc {
            let mut m = vec![1u32; row.len()];
            m.resize(width, 0);
            let mut r = row;
            r.resize(width, self.pad);
            ids.push(r);
            mask.push(m);
        }
        (ids, mask)
    }

    /// WordPiece 贪婪最长匹配；整词无任何匹配时输出单个 [UNK]。
    fn word_piece(&self, word: &str, out: &mut Vec<u32>) {
        let chars: Vec<char> = word.chars().collect();
        let mut start = 0usize;
        let mut pieces: Vec<u32> = Vec::new();
        while start < chars.len() {
            let mut end = chars.len();
            let mut found: Option<(usize, u32)> = None;
            while end > start {
                let mut piece: String = chars[start..end].iter().collect();
                if start > 0 {
                    piece.insert_str(0, "##");
                }
                if let Some(&id) = self.vocab.get(&piece) {
                    found = Some((end, id));
                    break;
                }
                end -= 1;
            }
            match found {
                Some((e, id)) => {
                    pieces.push(id);
                    start = e;
                }
                None => {
                    // 从 start 起再无任何片段可匹配：整词 [UNK]
                    pieces.clear();
                    pieces.push(self.unk);
                    break;
                }
            }
        }
        out.extend(pieces);
    }
}

/// BERT basic 分词：空白切分；CJK 表意字符逐字；其余字母数字连续累积；标点独立。
fn basic_split(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<String>| {
        if !cur.is_empty() {
            out.push(std::mem::take(cur));
        }
    };
    for ch in text.chars() {
        if ch.is_whitespace() {
            flush(&mut cur, &mut out);
        } else if is_cjk_ideograph(ch) {
            flush(&mut cur, &mut out);
            out.push(ch.to_string());
        } else if ch.is_alphanumeric() {
            cur.push(ch);
        } else {
            flush(&mut cur, &mut out);
            out.push(ch.to_string());
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// CJK 表意文字（常用区 + 扩展 A + 兼容区）。
fn is_cjk_ideograph(ch: char) -> bool {
    matches!(ch as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2A6DF)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokenizer(vocab_lines: &[&str], max_len: usize) -> WordPieceTokenizer {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocab.txt");
        let mut all: Vec<&str> = vec!["[PAD]", "[UNK]", "[CLS]", "[SEP]"];
        all.extend_from_slice(vocab_lines);
        std::fs::write(&path, all.join("\n")).unwrap();
        WordPieceTokenizer::from_vocab_file(&path, max_len).unwrap()
    }

    fn tokens(t: &WordPieceTokenizer, text: &str) -> Vec<String> {
        t.tokenize(text)
            .into_iter()
            .map(|id| {
                t.vocab
                    .iter()
                    .find(|(_, v)| **v == id)
                    .map(|(k, _)| k.clone())
                    .unwrap_or_default()
            })
            .collect()
    }

    #[test]
    fn lowercases_and_matches_full_words() {
        let t = tokenizer(&["hello", "world", "pdf"], 64);
        assert_eq!(tokens(&t, "Hello PDF"), ["hello", "pdf"]);
    }

    #[test]
    fn wordpiece_continuation_prefix() {
        let t = tokenizer(&["hel", "##lo", "##o"], 64);
        assert_eq!(tokens(&t, "hello"), ["hel", "##lo"]);
        assert_eq!(tokens(&t, "helo"), ["hel", "##o"]);
    }

    #[test]
    fn unknown_word_yields_single_unk() {
        let t = tokenizer(&["hello"], 64);
        assert_eq!(tokens(&t, "zzz"), ["[UNK]"]);
        // 部分匹配失败：整词一个 [UNK]，不输出半个词
        assert_eq!(tokens(&t, "helxyz"), ["[UNK]"]);
    }

    #[test]
    fn cjk_chars_split_individually() {
        // BERT 中文按单字切分：每个 CJK 表意字符独立成词后再 WordPiece
        let t = tokenizer(&["你", "世", "界"], 64);
        assert_eq!(tokens(&t, "你世界"), ["你", "世", "界"]);
        let t2 = tokenizer(&["你"], 64);
        assert_eq!(tokens(&t2, "你好"), ["你", "[UNK]"]);
    }

    #[test]
    fn punctuation_is_separate_token() {
        let t = tokenizer(&["a", "b", "c", ".", "-"], 64);
        assert_eq!(tokens(&t, "a.b-c"), ["a", ".", "b", "-", "c"]);
    }

    #[test]
    fn encode_wraps_cls_sep_and_truncates() {
        let t = tokenizer(&["a", "b", "c", "d", "e"], 5);
        let ids = t.encode("a b c d e");
        assert_eq!(ids.len(), 5, "max_len 含 CLS/SEP");
        assert_eq!(ids[0], t.cls);
        assert_eq!(*ids.last().unwrap(), t.sep, "截断保留结尾 SEP");
    }

    #[test]
    fn encode_batch_padded_shapes() {
        let t = tokenizer(&["aa", "bb"], 64);
        let (ids, mask) = t.encode_batch_padded(&["aa".into(), "aa bb".into()]);
        assert_eq!(ids.len(), 2);
        assert_eq!(ids[0].len(), ids[1].len(), "对齐到批内最长");
        // 短句 [CLS] aa [SEP]（3）补到 4；mask 含 CLS/SEP 位
        assert_eq!(mask[0], vec![1, 1, 1, 0], "短句 mask 补 0");
        assert_eq!(ids[0][3], t.pad, "短句 pad 填充");
    }

    #[test]
    fn missing_special_token_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vocab.txt");
        std::fs::write(&path, "hello\n").unwrap();
        assert!(WordPieceTokenizer::from_vocab_file(&path, 64).is_err());
    }
}
