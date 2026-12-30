use std::io::{self, Write};

use framework_session::render::{PromptMode, Renderer, reverse_video};
use framework_session::theme::{Color, Theme};
use serde_json::json;

fn plain_theme() -> Theme {
    Theme::from_colors(
        Color::parse("#ffffff").unwrap(),
        Color::parse("#b0b0b0").unwrap(),
        Color::parse("#ffffff").unwrap(),
        Color::parse("#ffffff").unwrap(),
        Color::parse("#ffffff").unwrap(),
        false,
    )
}

fn colored_theme() -> Theme {
    Theme::from_colors(
        Color::parse("#000000").unwrap(),
        Color::parse("#ff0000").unwrap(),
        Color::parse("#0000ff").unwrap(),
        Color::parse("#00ff00").unwrap(),
        Color::parse("#ff00ff").unwrap(),
        true,
    )
}

struct CountingWriter {
    bytes: Vec<u8>,
    flushes: usize,
}

impl CountingWriter {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            flushes: 0,
        }
    }

    fn text(&self) -> String {
        String::from_utf8(self.bytes.clone()).expect("utf8")
    }
}

impl Write for CountingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flushes += 1;
        Ok(())
    }
}

#[test]
fn layout_without_ansi_matches_exact_bytes() {
    let writer = CountingWriter::new();
    let mut renderer = Renderer::new(writer, plain_theme());
    renderer.prompt(PromptMode::Insert).unwrap();
    renderer.thinking("a").unwrap();
    renderer.thinking("b").unwrap();
    renderer.agent_response("hi").unwrap();
    renderer.tool_call("ls", &json!({"path": "x"})).unwrap();
    renderer.tool_result("line1\nline2").unwrap();
    renderer.blank_line().unwrap();

    let expected = concat!(
        "[I]> \n\n",
        "ab",
        "\n\nhi",
        "\n\n[ls] {\"path\":\"x\"}\n",
        "  line1\n",
        "  line2\n",
        "\n",
    );
    assert_eq!(renderer.into_inner().text(), expected);
}

#[test]
fn mode_prompt_prefixes_match_settled_indicators() {
    for (mode, expected) in [
        (PromptMode::Insert, "[I]> "),
        (PromptMode::Normal, "[N]> "),
        (PromptMode::Visual, "[V]> "),
    ] {
        let mut renderer = Renderer::new(Vec::new(), plain_theme());
        renderer.prompt(mode).unwrap();
        assert_eq!(
            String::from_utf8(renderer.into_inner()).unwrap(),
            expected
        );
    }
    for mode in PromptMode::ALL {
        assert_eq!(mode.prompt_prefix(), format!("{}> ", mode.indicator()));
    }
}

#[test]
fn tool_call_empty_args_omits_arguments() {
    let mut renderer = Renderer::new(Vec::new(), plain_theme());
    renderer.tool_call("ping", &json!({})).unwrap();
    renderer.tool_call("nil", &json!(null)).unwrap();
    renderer.tool_call("args", &json!({"a": 1})).unwrap();
    assert_eq!(
        String::from_utf8(renderer.into_inner()).unwrap(),
        "[ping]\n[nil]\n[args] {\"a\":1}\n"
    );
}

#[test]
fn tool_result_follows_tool_call_without_blank_line() {
    let mut renderer = Renderer::new(Vec::new(), plain_theme());
    renderer.tool_call("read", &json!({"path": "f"})).unwrap();
    renderer.tool_result("ok").unwrap();
    renderer.tool_result("second\nthird\n").unwrap();
    assert_eq!(
        String::from_utf8(renderer.into_inner()).unwrap(),
        "[read] {\"path\":\"f\"}\n  ok\n  second\n  third\n"
    );
}

#[test]
fn layout_with_ansi_wraps_each_streamed_token() {
    let mut renderer = Renderer::new(Vec::new(), colored_theme());
    renderer.prompt(PromptMode::Insert).unwrap();
    renderer.thinking("a").unwrap();
    renderer.agent_response("hi").unwrap();
    renderer.tool_call("ls", &json!({})).unwrap();
    renderer.tool_result("ok").unwrap();

    let expected = concat!(
        "\x1b[38;5;16m[I]> \x1b[0m",
        "\n\n",
        "\x1b[38;5;196ma\x1b[0m",
        "\n\n",
        "\x1b[38;5;46mhi\x1b[0m",
        "\n\n",
        "\x1b[38;5;21m[ls]\x1b[0m",
        "\n",
        "\x1b[38;5;16m  ok\x1b[0m",
        "\n",
    );
    assert_eq!(
        String::from_utf8(renderer.into_inner()).unwrap(),
        expected
    );
}

#[test]
fn off_tty_output_contains_no_escape_codes() {
    let mut renderer = Renderer::new(Vec::new(), plain_theme());
    renderer.prompt(PromptMode::Normal).unwrap();
    renderer.thinking("think").unwrap();
    renderer.agent_response("answer").unwrap();
    renderer.tool_call("act", &json!({"k": "v"})).unwrap();
    renderer.tool_result("body").unwrap();
    renderer.error("bad").unwrap();
    renderer.stats("stats").unwrap();
    renderer
        .notification("update ready", "2026-12-29T06:58:54Z", "{\"id\":\"n1\"}")
        .unwrap();
    let output = String::from_utf8(renderer.into_inner()).unwrap();
    assert!(!output.contains('\x1b'));
}

#[test]
fn notification_block_renders_banner_and_compact_frame_as_one_section() {
    let mut renderer = Renderer::new(Vec::new(), plain_theme());
    renderer.agent_response("before").unwrap();
    renderer
        .notification("lights updated", "2026-12-29T06:58:54Z", "{\"id\":\"n1\"}")
        .unwrap();
    renderer
        .notification("second notice", "2026-12-29T06:59:00Z", "{\"id\":\"n2\"}")
        .unwrap();
    renderer.agent_response("after").unwrap();
    assert_eq!(
        String::from_utf8(renderer.into_inner()).unwrap(),
        concat!(
            "before\n\n",
            "[notification] lights updated · 2026-12-29T06:58:54Z\n",
            "{\"id\":\"n1\"}\n",
            "[notification] second notice · 2026-12-29T06:59:00Z\n",
            "{\"id\":\"n2\"}\n",
            "\nafter",
        )
    );
}

#[test]
fn notification_block_uses_notification_role_in_ansi_output() {
    let mut renderer = Renderer::new(Vec::new(), colored_theme());
    renderer
        .notification("lights updated", "2026-12-29T06:58:54Z", "{\"id\":\"n1\"}")
        .unwrap();
    assert_eq!(
        String::from_utf8(renderer.into_inner()).unwrap(),
        concat!(
            "\x1b[38;5;201m[notification] lights updated · 2026-12-29T06:58:54Z\x1b[0m\n",
            "\x1b[38;5;201m{\"id\":\"n1\"}\x1b[0m\n",
        )
    );
}

#[test]
fn streamed_methods_flush_immediately() {
    let writer = CountingWriter::new();
    let mut renderer = Renderer::new(writer, plain_theme());
    renderer.prompt(PromptMode::Insert).unwrap();
    assert_eq!(renderer.writer().flushes, 1);
    renderer.thinking("a").unwrap();
    assert_eq!(renderer.writer().flushes, 2);
    renderer.thinking("b").unwrap();
    assert_eq!(renderer.writer().flushes, 3);
    renderer.agent_response("c").unwrap();
    assert_eq!(renderer.writer().flushes, 4);
    renderer.tool_call("t", &json!({})).unwrap();
    assert_eq!(renderer.writer().flushes, 5);
    renderer.tool_result("r").unwrap();
    assert_eq!(renderer.writer().flushes, 6);
}

#[test]
fn section_transitions_space_distinct_sections_but_not_streamed_tokens() {
    let mut renderer = Renderer::new(Vec::new(), plain_theme());
    renderer.agent_response("one").unwrap();
    renderer.agent_response("two").unwrap();
    renderer.error("bad").unwrap();
    renderer.stats("[stats] x\n").unwrap();
    assert_eq!(
        String::from_utf8(renderer.into_inner()).unwrap(),
        "onetwo\n\nbad\n\n[stats] x\n"
    );
}

#[test]
fn end_section_terminates_partial_line() {
    let mut renderer = Renderer::new(Vec::new(), plain_theme());
    renderer.thinking("partial").unwrap();
    renderer.end_section().unwrap();
    renderer.agent_response("next").unwrap();
    assert_eq!(
        String::from_utf8(renderer.into_inner()).unwrap(),
        "partial\n\nnext"
    );
}

#[test]
fn selection_reverse_video_helper_respects_ansi() {
    assert_eq!(
        reverse_video(&colored_theme(), "selected"),
        "\x1b[7mselected\x1b[27m"
    );
    assert_eq!(reverse_video(&plain_theme(), "selected"), "selected");
}
