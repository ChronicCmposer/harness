use std::io::Write;
use std::sync::Arc;

use flate2::Compression;
use flate2::write::DeflateEncoder;
use framework::{
    ConservativeCounter, DEEPSEEK_V41_FLASH_ALIASES, MINICPM5_2B_ALIASES, ModelFamily, TokenCounter,
    TokenCounterConfig, Tokenizer, TokenizerError, deepseek_chat_template, deepseek_tokenizer,
    infer_model_family, minicpm_chat_template, minicpm_tokenizer, normalize_model_name,
    token_counter_for_family, token_counter_for_model,
};
use serde_json::{Value, json};

fn compress_bytes(data: &[u8]) -> Vec<u8> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(data).expect("write deflate");
    encoder.finish().expect("finish deflate")
}

fn byte_encoder_table() -> [char; 256] {
    let mut bytes: Vec<u8> = (b'!'..=b'~').collect();
    bytes.extend(0xA1..=0xAC);
    bytes.extend(0xAE..=0xFF);
    let mut code_points: Vec<u32> = bytes.iter().map(|byte| u32::from(*byte)).collect();
    let mut next = 0u32;
    for byte in 0..=255u8 {
        if !bytes.contains(&byte) {
            bytes.push(byte);
            code_points.push(256 + next);
            next += 1;
        }
    }
    let mut encoder = ['\u{FFFD}'; 256];
    for (byte, code_point) in bytes.into_iter().zip(code_points) {
        encoder[byte as usize] = char::from_u32(code_point).expect("valid byte-level code point");
    }
    encoder
}

fn minimal_tokenizer_value() -> Value {
    let encoder = byte_encoder_table();
    let mut vocab = serde_json::Map::new();
    for byte in 0..=255u8 {
        vocab.insert(encoder[byte as usize].to_string(), json!(u32::from(byte)));
    }
    json!({
        "version": "1.0",
        "added_tokens": [],
        "normalizer": null,
        "pre_tokenizer": {
            "type": "Sequence",
            "pretokenizers": [
                {
                    "type": "ByteLevel",
                    "add_prefix_space": false,
                    "trim_offsets": true,
                    "use_regex": false
                }
            ]
        },
        "post_processor": {"type": "ByteLevel"},
        "decoder": {"type": "ByteLevel"},
        "model": {
            "type": "BPE",
            "vocab": Value::Object(vocab),
            "merges": []
        }
    })
}

fn assert_golden(tokenizer: &Tokenizer, post_processor_adds_prefix: bool, cases: &[(&str, &[u32])]) {
    for (text, expected) in cases {
        assert_eq!(
            tokenizer.encode(text, false),
            *expected,
            "unexpected encoding for {text:?}"
        );
        assert_eq!(
            tokenizer.token_count(text, false),
            expected.len(),
            "unexpected token count for {text:?}"
        );
        assert_eq!(
            tokenizer.decode(expected, false),
            *text,
            "unexpected decode for {text:?}"
        );
        let with_specials = tokenizer.encode(text, true);
        if post_processor_adds_prefix {
            let mut expected_with_specials = vec![0];
            expected_with_specials.extend_from_slice(expected);
            assert_eq!(with_specials, expected_with_specials, "unexpected special tokens for {text:?}");
        } else {
            assert_eq!(with_specials, *expected, "unexpected special tokens for {text:?}");
        }
    }
}

#[test]
fn deepseek_matches_reference_token_ids() {
    let tokenizer = deepseek_tokenizer().expect("load deepseek tokenizer");
    let cases: &[(&str, &[u32])] = &[
        (
            "Hello! 毕老师！1 + 1 = 2 ĠÑĤÐ²ÑĬÑĢ",
            &[
                19923, 3, 223, 5464, 5008, 1175, 19, 940, 223, 19, 438, 223, 20, 6113, 257,
                76589, 131, 100, 76032, 1628, 76589, 131, 108, 76589, 131, 98,
            ],
        ),
        ("Hello, world!\n", &[19923, 14, 2058, 8567]),
        (
            "{\"key\":\"value\",\"n\":123}",
            &[24313, 4989, 16562, 5197, 10177, 80, 3362, 6895, 95],
        ),
        (
            "fn main() { let x = 1; }",
            &[28952, 1840, 1393, 680, 2513, 1527, 438, 223, 19, 29, 837],
        ),
        ("你好，世界！", &[30594, 303, 3427, 1175]),
        ("こんにちは世界", &[4549, 7245, 2298, 12457, 2841, 3427]),
        ("emoji 😀 test", &[18872, 7063, 53769, 225, 1950]),
        (" leading", &[6646]),
        ("trailing  ", &[19660, 7400, 262]),
        ("", &[]),
        (
            "<｜User｜>你好<｜Assistant｜><think>推理</think>答案<｜end▁of▁sentence｜>",
            &[128803, 30594, 128804, 128821, 36101, 128822, 7624, 1],
        ),
        ("x<think>y</think>z", &[90, 128821, 91, 128822, 92]),
    ];
    assert_golden(&tokenizer, false, cases);
}

#[test]
fn minicpm_matches_reference_token_ids() {
    let tokenizer = minicpm_tokenizer().expect("load minicpm tokenizer");
    let cases: &[(&str, &[u32])] = &[
        (
            "Hello! 毕老师！1 + 1 = 2 ĠÑĤÐ²ÑĬÑĢ",
            &[
                36417, 22, 242, 8192, 11525, 1398, 38, 663, 242, 38, 483, 242, 39, 242, 17565,
                124784, 14034, 26403, 127, 73041,
            ],
        ),
        ("Hello, world!\n", &[36417, 33, 1782, 2741]),
        (
            "{\"key\":\"value\",\"n\":123}",
            &[4945, 4604, 4441, 3971, 2131, 99, 977, 5645, 114],
        ),
        (
            "fn main() { let x = 1; }",
            &[18367, 1903, 3079, 319, 1805, 769, 483, 242, 38, 48, 324],
        ),
        ("你好，世界！", &[75828, 68572, 1398]),
        ("こんにちは世界", &[128287, 5366]),
        ("emoji 😀 test", &[62473, 12062, 78566, 244, 1812]),
        (" leading", &[5855]),
        ("trailing  ", &[20218, 5502, 282]),
        ("", &[]),
        (
            "<|im_start|>user\nhi<|im_end|>\n",
            &[130072, 8448, 220, 7466, 130073, 220],
        ),
        (
            "<s><tool_call><think>x</think></tool_call>",
            &[0, 2, 8, 109, 9, 3],
        ),
    ];
    assert_golden(&tokenizer, true, cases);
}

#[test]
fn split_regex_preserves_lookahead_whitespace_behavior() {
    let deepseek = deepseek_tokenizer().expect("load deepseek tokenizer");
    let minicpm = minicpm_tokenizer().expect("load minicpm tokenizer");
    assert_eq!(deepseek.encode("   foo", false), vec![262, 52735]);
    assert_eq!(minicpm.encode("   foo", false), vec![282, 101601]);
}

#[test]
fn embedded_assets_decompress_lazily_to_pinned_contents() {
    let deepseek_first = deepseek_tokenizer().expect("load deepseek tokenizer");
    let deepseek_second = deepseek_tokenizer().expect("load deepseek tokenizer");
    assert!(Arc::ptr_eq(&deepseek_first, &deepseek_second));
    assert_eq!(deepseek_first.vocab_size(), 129283);

    let minicpm_first = minicpm_tokenizer().expect("load minicpm tokenizer");
    let minicpm_second = minicpm_tokenizer().expect("load minicpm tokenizer");
    assert!(Arc::ptr_eq(&minicpm_first, &minicpm_second));
    assert_eq!(minicpm_first.vocab_size(), 130582);

    let deepseek_template = deepseek_chat_template().expect("load deepseek template");
    assert_eq!(deepseek_template.len(), 15348);
    let deepseek_template_text =
        std::str::from_utf8(deepseek_template).expect("deepseek template is UTF-8");
    assert!(deepseek_template_text.contains("DeepSeek-V4.1 chat template"));
    assert_eq!(
        deepseek_chat_template().expect("reload deepseek template").as_ptr(),
        deepseek_template.as_ptr()
    );

    let minicpm_template = minicpm_chat_template().expect("load minicpm template");
    assert_eq!(minicpm_template.len(), 5435);
    let minicpm_template_text =
        std::str::from_utf8(minicpm_template).expect("minicpm template is UTF-8");
    assert!(minicpm_template_text.starts_with("{{- bos_token }}"));
    assert_eq!(
        minicpm_chat_template().expect("reload minicpm template").as_ptr(),
        minicpm_template.as_ptr()
    );
}

#[test]
fn compressed_tokenizer_round_trips() {
    let value = minimal_tokenizer_value();
    let json = serde_json::to_vec(&value).expect("serialize minimal tokenizer");
    let compressed = compress_bytes(&json);
    let tokenizer = Tokenizer::from_compressed_json(&compressed).expect("load compressed tokenizer");
    assert_eq!(tokenizer.vocab_size(), 256);
    assert_eq!(tokenizer.encode("Hi", false), vec![72, 105]);
    assert_eq!(tokenizer.encode("", false), Vec::<u32>::new());
}

#[test]
fn malformed_assets_return_structured_errors() {
    assert!(matches!(
        Tokenizer::from_compressed_json(b"not-deflate"),
        Err(TokenizerError::Decompress { .. })
    ));
    assert!(matches!(
        Tokenizer::from_compressed_json(&compress_bytes(b"{")),
        Err(TokenizerError::Json { .. })
    ));
    assert!(matches!(
        Tokenizer::from_compressed_json(&compress_bytes(&[0xff])),
        Err(TokenizerError::Json { .. })
    ));
    assert!(matches!(
        Tokenizer::from_json_str("{"),
        Err(TokenizerError::Json { .. })
    ));
    assert!(matches!(
        Tokenizer::from_json_str("{}"),
        Err(TokenizerError::Format { .. })
    ));

    let mut wrong_model = minimal_tokenizer_value();
    wrong_model["model"]["type"] = json!("WordPiece");
    assert!(matches!(
        Tokenizer::from_json_str(&wrong_model.to_string()),
        Err(TokenizerError::Format { .. })
    ));

    let mut missing_vocab = minimal_tokenizer_value();
    missing_vocab["model"]
        .as_object_mut()
        .expect("model object")
        .remove("vocab");
    assert!(matches!(
        Tokenizer::from_json_str(&missing_vocab.to_string()),
        Err(TokenizerError::Format { .. })
    ));

    let mut invalid_merge = minimal_tokenizer_value();
    invalid_merge["model"]["merges"] = json!(["single"]);
    assert!(matches!(
        Tokenizer::from_json_str(&invalid_merge.to_string()),
        Err(TokenizerError::Format { .. })
    ));

    let mut missing_merge_result = minimal_tokenizer_value();
    missing_merge_result["model"]["merges"] = json!(["H i"]);
    assert!(matches!(
        Tokenizer::from_json_str(&missing_merge_result.to_string()),
        Err(TokenizerError::Format { .. })
    ));

    let mut unsupported_pre_tokenizer = minimal_tokenizer_value();
    unsupported_pre_tokenizer["pre_tokenizer"]["pretokenizers"][0]["type"] = json!("Whitespace");
    assert!(matches!(
        Tokenizer::from_json_str(&unsupported_pre_tokenizer.to_string()),
        Err(TokenizerError::Format { .. })
    ));

    let mut unsupported_byte_level_regex = minimal_tokenizer_value();
    unsupported_byte_level_regex["pre_tokenizer"]["pretokenizers"][0]["use_regex"] = json!(true);
    assert!(matches!(
        Tokenizer::from_json_str(&unsupported_byte_level_regex.to_string()),
        Err(TokenizerError::Format { .. })
    ));

    let mut unsupported_normalizer = minimal_tokenizer_value();
    unsupported_normalizer["normalizer"] = json!({"type": "NFC"});
    assert!(matches!(
        Tokenizer::from_json_str(&unsupported_normalizer.to_string()),
        Err(TokenizerError::Format { .. })
    ));

    let mut unsupported_added_token_option = minimal_tokenizer_value();
    unsupported_added_token_option["added_tokens"] = json!([
        {"id": 256, "content": "<s>", "special": true, "lstrip": true}
    ]);
    assert!(matches!(
        Tokenizer::from_json_str(&unsupported_added_token_option.to_string()),
        Err(TokenizerError::Format { .. })
    ));

    let mut missing_byte_token = minimal_tokenizer_value();
    missing_byte_token["model"]["vocab"]
        .as_object_mut()
        .expect("vocab object")
        .remove("H");
    assert!(matches!(
        Tokenizer::from_json_str(&missing_byte_token.to_string()),
        Err(TokenizerError::Format { .. })
    ));

    let mut unresolved_special = minimal_tokenizer_value();
    unresolved_special["post_processor"] = json!({
        "type": "TemplateProcessing",
        "single": [
            {"SpecialToken": {"id": "<x>", "type_id": 0}},
            {"Sequence": {"id": "A", "type_id": 0}}
        ],
        "special_tokens": {}
    });
    assert!(matches!(
        Tokenizer::from_json_str(&unresolved_special.to_string()),
        Err(TokenizerError::Format { .. })
    ));
}

#[test]
fn model_name_inference_handles_aliases_and_prefixes() {
    assert_eq!(normalize_model_name("  DeepSeek-V4.1-Flash  "), "deepseek-v4.1-flash");
    assert_eq!(
        normalize_model_name("deepseek-ai/DeepSeek-V4.1-Flash"),
        "deepseek-v4.1-flash"
    );
    assert_eq!(
        normalize_model_name("openrouter/deepseek/deepseek-v4.1-flash"),
        "deepseek-v4.1-flash"
    );
    assert_eq!(normalize_model_name("MiniCPM5_2B"), "minicpm5-2b");
    assert_eq!(
        normalize_model_name("provider:minicpm5-2b"),
        "minicpm5-2b"
    );
    assert!(DEEPSEEK_V41_FLASH_ALIASES.contains(&"deepseek-v4.1-flash"));
    assert!(MINICPM5_2B_ALIASES.contains(&"minicpm5-2b"));
    for alias in DEEPSEEK_V41_FLASH_ALIASES {
        assert_eq!(
            infer_model_family(alias),
            Some(ModelFamily::DeepSeekV41Flash),
            "deepseek alias {alias}"
        );
    }
    for alias in MINICPM5_2B_ALIASES {
        assert_eq!(
            infer_model_family(alias),
            Some(ModelFamily::MiniCPM5_2B),
            "minicpm alias {alias}"
        );
    }

    assert_eq!(
        infer_model_family("DeepSeek-V4.1-Flash"),
        Some(ModelFamily::DeepSeekV41Flash)
    );
    assert_eq!(
        infer_model_family("  openai/deepseek-v4.1-flash-fast "),
        Some(ModelFamily::DeepSeekV41Flash)
    );
    assert_eq!(
        infer_model_family("DeepSeek_V4.1"),
        Some(ModelFamily::DeepSeekV41Flash)
    );
    assert_eq!(
        infer_model_family("openbmb/MiniCPM5-2B"),
        Some(ModelFamily::MiniCPM5_2B)
    );
    assert_eq!(
        infer_model_family("MiniCPM5_2B"),
        Some(ModelFamily::MiniCPM5_2B)
    );
    assert_eq!(
        infer_model_family("provider:minicpm-5"),
        Some(ModelFamily::MiniCPM5_2B)
    );
    assert_eq!(infer_model_family("gpt-4o"), None);
    assert_eq!(infer_model_family("deepseek"), None);
    assert_eq!(infer_model_family("deepseek-v5"), None);
    assert_eq!(infer_model_family(""), None);
}

#[test]
fn token_counter_selection_falls_back_and_supports_override() {
    let conservative = ConservativeCounter::new();
    assert_eq!(conservative.count_tokens(""), 0);
    assert_eq!(conservative.count_tokens("hello"), 5);
    assert_eq!(conservative.count_tokens("你好"), 6);

    let unknown = token_counter_for_model("gpt-4o").expect("fallback counter");
    assert_eq!(unknown.count_tokens("hello"), 5);
    assert_eq!(unknown.count_tokens("你好"), 6);

    let deepseek = token_counter_for_model("deepseek-ai/DeepSeek-V4.1-Flash")
        .expect("deepseek counter");
    assert_eq!(deepseek.count_tokens("Hello, world!\n"), 4);
    let deepseek_tokens = deepseek_tokenizer().expect("load deepseek tokenizer");
    assert_eq!(
        deepseek.count_tokens("Hello, world!\n"),
        deepseek_tokens.token_count("Hello, world!\n", false)
    );

    let minicpm = token_counter_for_model("openbmb/MiniCPM5-2B").expect("minicpm counter");
    let rendered = "<s><|im_start|>user\nhi<|im_end|>\n";
    let minicpm_tokens = minicpm_tokenizer().expect("load minicpm tokenizer");
    assert_eq!(
        minicpm.count_tokens(rendered),
        minicpm_tokens.token_count(rendered, false)
    );
    assert_eq!(minicpm.count_tokens(rendered), 7);
    assert_eq!(minicpm_tokens.encode(rendered, false)[0], 0);
    assert_ne!(
        minicpm_tokens.encode(rendered, false),
        minicpm_tokens.encode(rendered, true)
    );

    let family_counter = token_counter_for_family(ModelFamily::DeepSeekV41Flash)
        .expect("family counter");
    assert_eq!(family_counter.count_tokens("Hello, world!\n"), 4);

    struct FixedCounter {
        count: usize,
    }

    impl TokenCounter for FixedCounter {
        fn count_tokens(&self, _text: &str) -> usize {
            self.count
        }
    }

    let config = TokenCounterConfig::with_custom_override(Arc::new(FixedCounter { count: 7 }));
    assert_eq!(
        config
            .resolve("gpt-4o")
            .expect("override for unknown")
            .count_tokens("anything"),
        7
    );
    assert_eq!(
        config
            .resolve("DeepSeek-V4.1-Flash")
            .expect("override for known")
            .count_tokens("anything"),
        7
    );
    let default_config = TokenCounterConfig::default();
    assert_eq!(
        default_config
            .resolve("unknown")
            .expect("default unknown")
            .count_tokens("hello"),
        5
    );
    assert_eq!(
        default_config
            .resolve("DeepSeek-V4.1-Flash")
            .expect("default known")
            .count_tokens("Hello, world!\n"),
        4
    );

    for text in ["Hello, world!\n", "你好，世界！", "emoji 😀 test", ""] {
        assert!(conservative.count_tokens(text) >= deepseek.count_tokens(text));
        assert!(conservative.count_tokens(text) >= minicpm.count_tokens(text));
    }
}
