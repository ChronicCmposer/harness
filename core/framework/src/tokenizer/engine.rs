use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io::Read;

use flate2::read::DeflateDecoder;
use regex::Regex;
use serde_json::{Map, Value};

const WHITESPACE_LOOKAHEAD_PATTERN: &str = r"\s+(?!\S)";
const WHITESPACE_LOOKAHEAD_REPLACEMENT: &str = r"(?P<ws_lookahead>\s+)(?:\s|\z)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenizerError {
    Decompress { message: String },
    Json { message: String },
    Format { message: String },
}

impl TokenizerError {
    pub fn decompress(message: impl Into<String>) -> Self {
        Self::Decompress {
            message: message.into(),
        }
    }

    pub fn json(message: impl Into<String>) -> Self {
        Self::Json {
            message: message.into(),
        }
    }

    pub fn format(message: impl Into<String>) -> Self {
        Self::Format {
            message: message.into(),
        }
    }

    pub(crate) fn with_context(self, context: &str) -> Self {
        match self {
            Self::Decompress { message } => Self::Decompress {
                message: format!("{context}: {message}"),
            },
            Self::Json { message } => Self::Json {
                message: format!("{context}: {message}"),
            },
            Self::Format { message } => Self::Format {
                message: format!("{context}: {message}"),
            },
        }
    }
}

impl fmt::Display for TokenizerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Decompress { message } => write!(formatter, "tokenizer decompression error: {message}"),
            Self::Json { message } => write!(formatter, "tokenizer JSON error: {message}"),
            Self::Format { message } => write!(formatter, "tokenizer format error: {message}"),
        }
    }
}

impl std::error::Error for TokenizerError {}

#[derive(Default)]
struct TrieNode {
    children: HashMap<char, usize>,
    token_id: Option<u32>,
}

struct AddedTokenTrie {
    nodes: Vec<TrieNode>,
}

impl AddedTokenTrie {
    fn new() -> Self {
        Self {
            nodes: vec![TrieNode::default()],
        }
    }

    fn insert(&mut self, token: &str, token_id: u32) {
        let mut node_index = 0;
        for character in token.chars() {
            let next_index = match self.nodes[node_index].children.get(&character) {
                Some(index) => *index,
                None => {
                    let index = self.nodes.len();
                    self.nodes.push(TrieNode::default());
                    self.nodes[node_index].children.insert(character, index);
                    index
                }
            };
            node_index = next_index;
        }
        self.nodes[node_index].token_id = Some(token_id);
    }

    fn longest_match(&self, text: &str, start: usize) -> Option<(u32, usize)> {
        let mut node_index = 0;
        let mut found = None;
        for (offset, character) in text[start..].char_indices() {
            let Some(&next_index) = self.nodes[node_index].children.get(&character) else {
                break;
            };
            node_index = next_index;
            if let Some(token_id) = self.nodes[node_index].token_id {
                found = Some((token_id, start + offset + character.len_utf8()));
            }
        }
        found
    }
}

enum PreTokenizerStep {
    Split(Regex),
    ByteLevel { add_prefix_space: bool },
}

#[derive(Default)]
struct PostProcessor {
    before: Vec<u32>,
    after: Vec<u32>,
}

pub struct Tokenizer {
    added_trie: AddedTokenTrie,
    added_tokens: HashMap<u32, String>,
    special_token_ids: HashSet<u32>,
    vocab: HashMap<String, u32>,
    id_to_vocab: HashMap<u32, String>,
    merges: HashMap<String, HashMap<String, u32>>,
    pre_tokenizers: Vec<PreTokenizerStep>,
    post_processor: PostProcessor,
    byte_encoder: [char; 256],
    byte_decoder: HashMap<char, u8>,
}

impl Tokenizer {
    pub fn from_json_str(json: &str) -> Result<Self, TokenizerError> {
        let root: Value = serde_json::from_str(json)
            .map_err(|error| TokenizerError::json(format!("invalid tokenizer JSON: {error}")))?;
        Self::from_value(&root)
    }

    pub fn from_compressed_json(compressed: &[u8]) -> Result<Self, TokenizerError> {
        let json = decompress_bytes(compressed)?;
        let json = String::from_utf8(json)
            .map_err(|error| TokenizerError::json(format!("tokenizer JSON is not UTF-8: {error}")))?;
        Self::from_json_str(&json)
    }

    pub fn encode(&self, text: &str, add_special_tokens: bool) -> Vec<u32> {
        let mut ids = Vec::new();
        if add_special_tokens {
            ids.extend_from_slice(&self.post_processor.before);
        }
        for segment in self.split_added_tokens(text) {
            match segment {
                Segment::Added(token_id) => ids.push(token_id),
                Segment::Text(piece) => {
                    for encoded_piece in self.pre_tokenize(piece) {
                        ids.extend(self.encode_piece(&encoded_piece));
                    }
                }
            }
        }
        if add_special_tokens {
            ids.extend_from_slice(&self.post_processor.after);
        }
        ids
    }

    pub fn token_count(&self, text: &str, add_special_tokens: bool) -> usize {
        self.encode(text, add_special_tokens).len()
    }

    pub fn decode(&self, ids: &[u32], skip_special_tokens: bool) -> String {
        let mut bytes = Vec::new();
        for &token_id in ids {
            if skip_special_tokens && self.special_token_ids.contains(&token_id) {
                continue;
            }
            let token = self
                .added_tokens
                .get(&token_id)
                .map(String::as_str)
                .or_else(|| self.id_to_vocab.get(&token_id).map(String::as_str));
            let Some(token) = token else {
                continue;
            };
            let mut token_bytes = Vec::with_capacity(token.len());
            let mut decoded = true;
            for character in token.chars() {
                match self.byte_decoder.get(&character) {
                    Some(byte) => token_bytes.push(*byte),
                    None => {
                        decoded = false;
                        break;
                    }
                }
            }
            if decoded {
                bytes.extend_from_slice(&token_bytes);
            } else {
                bytes.extend_from_slice(token.as_bytes());
            }
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    pub fn vocab_size(&self) -> usize {
        self.vocab.len() + self.added_tokens.len()
    }

    fn from_value(root: &Value) -> Result<Self, TokenizerError> {
        let root_object = require_object(root, "tokenizer root")?;
        validate_normalizer(root_object.get("normalizer"))?;
        validate_decoder(root_object.get("decoder"))?;

        let model = require_object(
            root_object
                .get("model")
                .ok_or_else(|| TokenizerError::format("tokenizer JSON is missing model"))?,
            "model",
        )?;
        if require_string(model.get("type"), "model.type")? != "BPE" {
            return Err(TokenizerError::format("only BPE models are supported"));
        }
        reject_enabled_option(model, "fuse_unk")?;
        reject_enabled_option(model, "byte_fallback")?;
        reject_enabled_option(model, "ignore_merges")?;
        reject_non_null_option(model, "dropout")?;
        reject_non_null_option(model, "continuing_subword_prefix")?;
        reject_non_null_option(model, "end_of_word_suffix")?;

        let vocab_value = model
            .get("vocab")
            .ok_or_else(|| TokenizerError::format("model is missing vocab"))?;
        let vocab_object = require_object(vocab_value, "model.vocab")?;
        let mut vocab = HashMap::with_capacity(vocab_object.len());
        let mut id_to_vocab = HashMap::with_capacity(vocab_object.len());
        for (token, value) in vocab_object {
            if token.is_empty() {
                return Err(TokenizerError::format("model.vocab contains an empty token"));
            }
            let token_id = require_u32_value(value, "model.vocab token id")?;
            if id_to_vocab.insert(token_id, token.clone()).is_some() {
                return Err(TokenizerError::format(format!(
                    "model.vocab contains duplicate id {token_id}"
                )));
            }
            vocab.insert(token.clone(), token_id);
        }

        let merges_value = model
            .get("merges")
            .ok_or_else(|| TokenizerError::format("model is missing merges"))?;
        let merges_array = merges_value
            .as_array()
            .ok_or_else(|| TokenizerError::format("model.merges must be an array"))?;
        let mut merges: HashMap<String, HashMap<String, u32>> = HashMap::new();
        for (rank, merge_value) in merges_array.iter().enumerate() {
            let rank = u32::try_from(rank)
                .map_err(|_| TokenizerError::format("too many BPE merges"))?;
            let (left, right) = parse_merge(merge_value)?;
            if !vocab.contains_key(&format!("{left}{right}")) {
                return Err(TokenizerError::format(format!(
                    "BPE merge result is missing from vocab: {left}{right}"
                )));
            }
            let entry = merges.entry(left.clone()).or_default();
            if entry.insert(right.clone(), rank).is_some() {
                return Err(TokenizerError::format(format!(
                    "duplicate BPE merge: {left} {right}"
                )));
            }
        }

        let mut added_trie = AddedTokenTrie::new();
        let mut added_tokens = HashMap::new();
        let mut added_token_ids = HashMap::new();
        let mut special_token_ids = HashSet::new();
        if let Some(added_value) = root_object.get("added_tokens") {
            let added_array = added_value
                .as_array()
                .ok_or_else(|| TokenizerError::format("added_tokens must be an array"))?;
            for added_value in added_array {
                let added_object = require_object(added_value, "added_tokens entry")?;
                let content = require_string(added_object.get("content"), "added_tokens[].content")?.to_owned();
                if content.is_empty() {
                    return Err(TokenizerError::format("added token content must not be empty"));
                }
                let token_id = require_u32_field(added_object, "id", "added_tokens[].id")?;
                let special = optional_bool(added_object, "special", false)?;
                reject_enabled_option(added_object, "lstrip")?;
                reject_enabled_option(added_object, "rstrip")?;
                reject_enabled_option(added_object, "single_word")?;
                let _ = optional_bool(added_object, "normalized", false)?;
                if added_token_ids.insert(content.clone(), token_id).is_some() {
                    return Err(TokenizerError::format(format!(
                        "duplicate added token content: {content}"
                    )));
                }
                if added_tokens.insert(token_id, content.clone()).is_some() {
                    return Err(TokenizerError::format(format!(
                        "duplicate added token id {token_id}"
                    )));
                }
                if special {
                    special_token_ids.insert(token_id);
                }
                added_trie.insert(&content, token_id);
            }
        }

        let pre_tokenizers = parse_pre_tokenizer(
            root_object
                .get("pre_tokenizer")
                .ok_or_else(|| TokenizerError::format("tokenizer JSON is missing pre_tokenizer"))?,
        )?;
        let post_processor = parse_post_processor(
            root_object.get("post_processor"),
            &special_token_ids,
            &added_token_ids,
        )?;

        let (byte_encoder, byte_decoder) = bytes_to_unicode();
        for byte in 0..=255u8 {
            let token = byte_encoder[byte as usize].to_string();
            if !vocab.contains_key(&token) {
                return Err(TokenizerError::format(format!(
                    "model.vocab is missing byte-level token for byte {byte}"
                )));
            }
        }

        Ok(Self {
            added_trie,
            added_tokens,
            special_token_ids,
            vocab,
            id_to_vocab,
            merges,
            pre_tokenizers,
            post_processor,
            byte_encoder,
            byte_decoder,
        })
    }

    fn split_added_tokens<'a>(&self, text: &'a str) -> Vec<Segment<'a>> {
        if text.is_empty() {
            return Vec::new();
        }
        let mut segments = Vec::new();
        let mut cursor = 0usize;
        let mut text_start = 0usize;
        while cursor < text.len() {
            if let Some((token_id, end)) = self.added_trie.longest_match(text, cursor) {
                if text_start < cursor {
                    segments.push(Segment::Text(&text[text_start..cursor]));
                }
                segments.push(Segment::Added(token_id));
                cursor = end;
                text_start = end;
            } else {
                let Some(character) = text[cursor..].chars().next() else {
                    break;
                };
                cursor += character.len_utf8();
            }
        }
        if text_start < text.len() {
            segments.push(Segment::Text(&text[text_start..]));
        }
        segments
    }

    fn pre_tokenize(&self, text: &str) -> Vec<String> {
        let mut pieces = vec![text.to_owned()];
        for step in &self.pre_tokenizers {
            match step {
                PreTokenizerStep::Split(regex) => {
                    let mut next = Vec::new();
                    for piece in pieces {
                        next.extend(split_isolated(&piece, regex));
                    }
                    pieces = next;
                }
                PreTokenizerStep::ByteLevel { add_prefix_space } => {
                    if *add_prefix_space {
                        if let Some(first) = pieces.first_mut() {
                            if !first.starts_with(' ') {
                                first.insert(0, ' ');
                            }
                        }
                    }
                    pieces = pieces
                        .into_iter()
                        .map(|piece| self.byte_level_encode(&piece))
                        .collect();
                }
            }
        }
        pieces.into_iter().filter(|piece| !piece.is_empty()).collect()
    }

    fn byte_level_encode(&self, text: &str) -> String {
        let mut encoded = String::with_capacity(text.len());
        for byte in text.as_bytes() {
            encoded.push(self.byte_encoder[*byte as usize]);
        }
        encoded
    }

    fn encode_piece(&self, piece: &str) -> Vec<u32> {
        let mut ids = Vec::new();
        for token in self.bpe(piece) {
            let token_id = self
                .vocab
                .get(&token)
                .copied()
                .expect("validated BPE token must exist in vocab");
            ids.push(token_id);
        }
        ids
    }

    fn bpe(&self, piece: &str) -> Vec<String> {
        let mut word: Vec<String> = piece.chars().map(|character| character.to_string()).collect();
        if word.len() <= 1 {
            return word;
        }
        loop {
            let mut best: Option<(u32, usize)> = None;
            for index in 0..word.len() - 1 {
                let Some(rank) = self.merge_rank(&word[index], &word[index + 1]) else {
                    continue;
                };
                if best.is_none_or(|(best_rank, _)| rank < best_rank) {
                    best = Some((rank, index));
                }
            }
            let Some((_, best_index)) = best else {
                break;
            };
            let first = word[best_index].clone();
            let second = word[best_index + 1].clone();
            let combined = format!("{first}{second}");
            let mut merged = Vec::with_capacity(word.len());
            let mut index = 0;
            while index < word.len() {
                if index + 1 < word.len()
                    && word[index] == first
                    && word[index + 1] == second
                {
                    merged.push(combined.clone());
                    index += 2;
                } else {
                    merged.push(word[index].clone());
                    index += 1;
                }
            }
            word = merged;
            if word.len() == 1 {
                break;
            }
        }
        word
    }

    fn merge_rank(&self, left: &str, right: &str) -> Option<u32> {
        self.merges
            .get(left)
            .and_then(|rights| rights.get(right))
            .copied()
    }
}

enum Segment<'a> {
    Added(u32),
    Text(&'a str),
}

pub(crate) fn decompress_bytes(compressed: &[u8]) -> Result<Vec<u8>, TokenizerError> {
    let mut decoder = DeflateDecoder::new(compressed);
    let mut output = Vec::new();
    decoder
        .read_to_end(&mut output)
        .map_err(|error| TokenizerError::decompress(format!("invalid compressed asset: {error}")))?;
    Ok(output)
}

fn split_isolated(text: &str, regex: &Regex) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut pieces = Vec::new();
    let mut search_start = 0usize;
    while search_start < text.len() {
        let Some(captures) = regex.captures_at(text, search_start) else {
            break;
        };
        let Some(matched) = captures.get(0) else {
            break;
        };
        let (match_start, match_end) = match captures.name("ws_lookahead") {
            Some(whitespace) => (whitespace.start(), whitespace.end()),
            None => (matched.start(), matched.end()),
        };
        if match_start > search_start {
            pieces.push(text[search_start..match_start].to_owned());
        }
        if match_end > match_start {
            pieces.push(text[match_start..match_end].to_owned());
        }
        if match_end <= search_start {
            let next = text[search_start..]
                .chars()
                .next()
                .map(char::len_utf8)
                .unwrap_or(1);
            search_start += next;
        } else {
            search_start = match_end;
        }
    }
    if search_start < text.len() {
        pieces.push(text[search_start..].to_owned());
    }
    pieces.into_iter().filter(|piece| !piece.is_empty()).collect()
}

fn bytes_to_unicode() -> ([char; 256], HashMap<char, u8>) {
    let mut bytes: Vec<u8> = (b'!'..=b'~').collect();
    bytes.extend(0xA1..=0xAC);
    bytes.extend(0xAE..=0xFF);
    let mut code_points: Vec<u32> = bytes.iter().map(|byte| u32::from(*byte)).collect();
    let mut next_code_point = 0u32;
    for byte in 0..=255u8 {
        if !bytes.contains(&byte) {
            bytes.push(byte);
            code_points.push(256 + next_code_point);
            next_code_point += 1;
        }
    }
    let mut encoder = ['\u{FFFD}'; 256];
    for (byte, code_point) in bytes.into_iter().zip(code_points) {
        if let Some(character) = char::from_u32(code_point) {
            encoder[byte as usize] = character;
        }
    }
    let mut decoder = HashMap::with_capacity(256);
    for (byte, character) in encoder.iter().enumerate() {
        decoder.insert(*character, byte as u8);
    }
    (encoder, decoder)
}

fn validate_normalizer(value: Option<&Value>) -> Result<(), TokenizerError> {
    match value {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Object(object)) => {
            if require_string(object.get("type"), "normalizer.type")? != "Sequence" {
                return Err(TokenizerError::format("unsupported normalizer"));
            }
            let normalizers = object
                .get("normalizers")
                .and_then(Value::as_array)
                .ok_or_else(|| TokenizerError::format("normalizer Sequence is missing normalizers"))?;
            if normalizers.is_empty() {
                Ok(())
            } else {
                Err(TokenizerError::format(
                    "non-empty normalizer sequences are unsupported",
                ))
            }
        }
        Some(_) => Err(TokenizerError::format("unsupported normalizer")),
    }
}

fn validate_decoder(value: Option<&Value>) -> Result<(), TokenizerError> {
    match value {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Object(object)) => {
            if require_string(object.get("type"), "decoder.type")? == "ByteLevel" {
                Ok(())
            } else {
                Err(TokenizerError::format("only ByteLevel decoders are supported"))
            }
        }
        Some(_) => Err(TokenizerError::format("unsupported decoder")),
    }
}

fn parse_pre_tokenizer(value: &Value) -> Result<Vec<PreTokenizerStep>, TokenizerError> {
    let object = require_object(value, "pre_tokenizer")?;
    if require_string(object.get("type"), "pre_tokenizer.type")? != "Sequence" {
        return Err(TokenizerError::format("pre_tokenizer must be a Sequence"));
    }
    let steps = object
        .get("pretokenizers")
        .and_then(Value::as_array)
        .ok_or_else(|| TokenizerError::format("pre_tokenizer Sequence is missing pretokenizers"))?;
    if steps.is_empty() {
        return Err(TokenizerError::format("pre_tokenizer Sequence must not be empty"));
    }
    let mut parsed = Vec::with_capacity(steps.len());
    let mut has_byte_level = false;
    for step in steps {
        let step_object = require_object(step, "pre_tokenizer step")?;
        match require_string(step_object.get("type"), "pre_tokenizer step type")? {
            "Split" => {
                let pattern_value = step_object
                    .get("pattern")
                    .ok_or_else(|| TokenizerError::format("Split is missing pattern"))?;
                let pattern_object = require_object(pattern_value, "Split pattern")?;
                let pattern = require_string(
                    pattern_object.get("Regex"),
                    "Split pattern Regex",
                )?;
                let behavior = optional_string(step_object, "behavior", "Isolated")?;
                if behavior != "Isolated" {
                    return Err(TokenizerError::format(format!(
                        "unsupported Split behavior: {behavior}"
                    )));
                }
                if optional_bool(step_object, "invert", false)? {
                    return Err(TokenizerError::format("inverted Split is unsupported"));
                }
                let rewritten = pattern.replace(
                    WHITESPACE_LOOKAHEAD_PATTERN,
                    WHITESPACE_LOOKAHEAD_REPLACEMENT,
                );
                let regex = Regex::new(&rewritten).map_err(|error| {
                    TokenizerError::format(format!("invalid Split regex: {error}"))
                })?;
                parsed.push(PreTokenizerStep::Split(regex));
            }
            "ByteLevel" => {
                let use_regex = optional_bool(step_object, "use_regex", true)?;
                if use_regex {
                    return Err(TokenizerError::format(
                        "ByteLevel pre-tokenizer with use_regex=true is unsupported",
                    ));
                }
                let add_prefix_space = optional_bool(step_object, "add_prefix_space", true)?;
                let _ = optional_bool(step_object, "trim_offsets", true)?;
                has_byte_level = true;
                parsed.push(PreTokenizerStep::ByteLevel { add_prefix_space });
            }
            other => {
                return Err(TokenizerError::format(format!(
                    "unsupported pre_tokenizer type: {other}"
                )));
            }
        }
    }
    if !has_byte_level {
        return Err(TokenizerError::format(
            "pre_tokenizer Sequence must contain ByteLevel",
        ));
    }
    Ok(parsed)
}

fn parse_post_processor(
    value: Option<&Value>,
    special_token_ids: &HashSet<u32>,
    added_token_ids: &HashMap<String, u32>,
) -> Result<PostProcessor, TokenizerError> {
    let Some(value) = value else {
        return Ok(PostProcessor::default());
    };
    if value.is_null() {
        return Ok(PostProcessor::default());
    }
    let object = require_object(value, "post_processor")?;
    match require_string(object.get("type"), "post_processor.type")? {
        "ByteLevel" => Ok(PostProcessor::default()),
        "TemplateProcessing" => {
            let single = object
                .get("single")
                .and_then(Value::as_array)
                .ok_or_else(|| TokenizerError::format("TemplateProcessing is missing single"))?;
            let special_tokens = object
                .get("special_tokens")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let mut before = Vec::new();
            let mut after = Vec::new();
            let mut seen_sequence = false;
            for piece in single {
                let piece_object = require_object(piece, "TemplateProcessing single piece")?;
                if let Some(sequence) = piece_object.get("Sequence") {
                    if seen_sequence {
                        return Err(TokenizerError::format(
                            "TemplateProcessing single has multiple sequences",
                        ));
                    }
                    let sequence_object = require_object(sequence, "TemplateProcessing Sequence")?;
                    let sequence_id = require_string(sequence_object.get("id"), "Sequence.id")?;
                    if sequence_id != "A" {
                        return Err(TokenizerError::format(format!(
                            "unsupported TemplateProcessing sequence id: {sequence_id}"
                        )));
                    }
                    seen_sequence = true;
                } else if let Some(special) = piece_object.get("SpecialToken") {
                    let special_object = require_object(special, "TemplateProcessing SpecialToken")?;
                    let special_id =
                        require_string(special_object.get("id"), "SpecialToken.id")?;
                    let resolved =
                        resolve_special_token(special_id, &special_tokens, added_token_ids)?;
                    if seen_sequence {
                        after.extend(resolved);
                    } else {
                        before.extend(resolved);
                    }
                } else {
                    return Err(TokenizerError::format(
                        "unsupported TemplateProcessing piece",
                    ));
                }
            }
            if !seen_sequence {
                return Err(TokenizerError::format(
                    "TemplateProcessing single is missing a sequence",
                ));
            }
            for token_id in before.iter().chain(after.iter()) {
                if !special_token_ids.contains(token_id)
                    && !added_token_ids.values().any(|added_id| added_id == token_id)
                {
                    return Err(TokenizerError::format(format!(
                        "post-processor token {token_id} is not an added token"
                    )));
                }
            }
            Ok(PostProcessor { before, after })
        }
        other => Err(TokenizerError::format(format!(
            "unsupported post_processor type: {other}"
        ))),
    }
}

fn resolve_special_token(
    special_id: &str,
    special_tokens: &Map<String, Value>,
    added_token_ids: &HashMap<String, u32>,
) -> Result<Vec<u32>, TokenizerError> {
    if let Some(entry) = special_tokens.get(special_id) {
        let entry_object = require_object(entry, "post_processor special token")?;
        if let Some(ids) = entry_object.get("ids").and_then(Value::as_array) {
            let mut resolved = Vec::with_capacity(ids.len());
            for id in ids {
                resolved.push(require_u32_value(id, "special token id")?);
            }
            if resolved.is_empty() {
                return Err(TokenizerError::format(
                    "post_processor special token ids must not be empty",
                ));
            }
            return Ok(resolved);
        }
        if let Some(id) = entry_object.get("id") {
            if let Some(id) = id.as_u64() {
                return Ok(vec![u32::try_from(id).map_err(|_| {
                    TokenizerError::format("post_processor special token id out of range")
                })?]);
            }
        }
    }
    if let Some(token_id) = added_token_ids.get(special_id) {
        return Ok(vec![*token_id]);
    }
    Err(TokenizerError::format(format!(
        "unresolved post_processor special token: {special_id}"
    )))
}

fn parse_merge(value: &Value) -> Result<(String, String), TokenizerError> {
    match value {
        Value::String(merge) => {
            let parts: Vec<&str> = merge.split_whitespace().collect();
            if parts.len() != 2 {
                return Err(TokenizerError::format(format!(
                    "invalid BPE merge entry: {merge:?}"
                )));
            }
            Ok((parts[0].to_owned(), parts[1].to_owned()))
        }
        Value::Array(parts) => {
            if parts.len() != 2 {
                return Err(TokenizerError::format(
                    "BPE merge array must have two entries",
                ));
            }
            let left = parts[0]
                .as_str()
                .ok_or_else(|| TokenizerError::format("BPE merge array entry must be a string"))?;
            let right = parts[1]
                .as_str()
                .ok_or_else(|| TokenizerError::format("BPE merge array entry must be a string"))?;
            Ok((left.to_owned(), right.to_owned()))
        }
        _ => Err(TokenizerError::format(
            "BPE merge entry must be a string or array",
        )),
    }
}

fn require_object<'a>(
    value: &'a Value,
    description: &str,
) -> Result<&'a Map<String, Value>, TokenizerError> {
    value
        .as_object()
        .ok_or_else(|| TokenizerError::format(format!("{description} must be an object")))
}

fn require_string<'a>(
    value: Option<&'a Value>,
    description: &str,
) -> Result<&'a str, TokenizerError> {
    match value {
        Some(Value::String(text)) => Ok(text.as_str()),
        Some(_) => Err(TokenizerError::format(format!(
            "{description} must be a string"
        ))),
        None => Err(TokenizerError::format(format!("{description} is missing"))),
    }
}

fn require_u32_field(
    object: &Map<String, Value>,
    field: &str,
    description: &str,
) -> Result<u32, TokenizerError> {
    let value = object
        .get(field)
        .ok_or_else(|| TokenizerError::format(format!("{description} is missing")))?;
    require_u32_value(value, description)
}

fn require_u32_value(value: &Value, description: &str) -> Result<u32, TokenizerError> {
    let number = value
        .as_u64()
        .ok_or_else(|| TokenizerError::format(format!("{description} must be an unsigned integer")))?;
    u32::try_from(number)
        .map_err(|_| TokenizerError::format(format!("{description} is out of range")))
}

fn optional_bool(
    object: &Map<String, Value>,
    field: &str,
    default: bool,
) -> Result<bool, TokenizerError> {
    match object.get(field) {
        None => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(TokenizerError::format(format!(
            "field {field} must be a boolean"
        ))),
    }
}

fn optional_string(
    object: &Map<String, Value>,
    field: &str,
    default: &str,
) -> Result<String, TokenizerError> {
    match object.get(field) {
        None => Ok(default.to_owned()),
        Some(Value::String(value)) => Ok(value.clone()),
        Some(_) => Err(TokenizerError::format(format!(
            "pre_tokenizer field {field} must be a string"
        ))),
    }
}

fn reject_enabled_option(
    object: &Map<String, Value>,
    field: &str,
) -> Result<(), TokenizerError> {
    if optional_bool(object, field, false)? {
        return Err(TokenizerError::format(format!(
            "unsupported enabled option: {field}"
        )));
    }
    Ok(())
}

fn reject_non_null_option(
    object: &Map<String, Value>,
    field: &str,
) -> Result<(), TokenizerError> {
    if let Some(value) = object.get(field) {
        if !value.is_null() {
            return Err(TokenizerError::format(format!(
                "unsupported option: {field}"
            )));
        }
    }
    Ok(())
}
