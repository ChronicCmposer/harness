use framework_core::CommonConfig;
use framework_session::theme::{Color, ColorProbe, StyleRole, Theme, check_terminal_colors};

fn color(input: &str) -> Color {
    Color::parse(input).expect("valid color")
}

#[test]
fn color_parsing_accepts_upper_and_lower_hex() {
    assert_eq!(color("#000000"), Color { r: 0, g: 0, b: 0 });
    assert_eq!(color("#ffffff"), Color { r: 255, g: 255, b: 255 });
    assert_eq!(color("#a1B2c3"), Color { r: 0xa1, g: 0xb2, b: 0xc3 });
}

#[test]
fn color_parsing_rejects_invalid_forms() {
    for input in [
        "", "#", "#fff", "ffffff", "#gggggg", "#12345", "#1234567", " #ffffff", "#ffffff ",
    ] {
        assert!(Color::parse(input).is_err(), "input {input:?} should fail");
    }
}

#[test]
fn quantization_matches_xterm_256_cube_and_grayscale() {
    assert_eq!(color("#000000").quantize_xterm_256(), 16);
    assert_eq!(color("#ffffff").quantize_xterm_256(), 231);
    assert_eq!(color("#808080").quantize_xterm_256(), 244);
    assert_eq!(color("#ff0000").quantize_xterm_256(), 196);
    assert_eq!(color("#00ff00").quantize_xterm_256(), 46);
    assert_eq!(color("#0000ff").quantize_xterm_256(), 21);
    assert_eq!(color("#b0b0b0").quantize_xterm_256(), 145);
}

#[test]
fn default_role_mapping_uses_expected_config_colors() {
    let config = CommonConfig::with_required("tok".to_owned(), "https://example.com".to_owned())
        .validate()
        .expect("valid config");
    let theme = Theme::from_config(&config, true).expect("theme");
    assert_eq!(theme.color(StyleRole::Thinking), color("#b0b0b0"));
    assert_eq!(theme.color(StyleRole::AgentResponse), color("#ffffff"));
    assert_eq!(theme.color(StyleRole::ToolCall), color("#ffffff"));
    assert_eq!(theme.color(StyleRole::Notification), color("#ffffff"));
    for role in [
        StyleRole::Prompt,
        StyleRole::Text,
        StyleRole::ToolResult,
        StyleRole::Error,
        StyleRole::Stats,
    ] {
        assert_eq!(theme.color(role), color("#ffffff"), "role {role:?}");
    }
}

#[test]
fn custom_colors_map_by_role() {
    let mut config = CommonConfig::with_required("tok".to_owned(), "https://example.com".to_owned())
        .validate()
        .expect("valid config");
    config.text_color = "#000000".to_owned();
    config.thinking_text_color = "#ff0000".to_owned();
    config.tool_call_color = "#0000ff".to_owned();
    config.agent_response_color = "#00ff00".to_owned();
    config.notification_color = "#ffff00".to_owned();
    let theme = Theme::from_config(&config, true).expect("theme");
    assert_eq!(theme.color(StyleRole::Text), color("#000000"));
    assert_eq!(theme.color(StyleRole::Thinking), color("#ff0000"));
    assert_eq!(theme.color(StyleRole::ToolCall), color("#0000ff"));
    assert_eq!(theme.color(StyleRole::AgentResponse), color("#00ff00"));
    assert_eq!(theme.color(StyleRole::Notification), color("#ffff00"));
    assert_eq!(theme.color(StyleRole::Prompt), color("#000000"));
    assert_eq!(theme.color(StyleRole::ToolResult), color("#000000"));
}

#[test]
fn theme_rejects_invalid_config_colors_with_field_context() {
    let base = CommonConfig::with_required("tok".to_owned(), "https://example.com".to_owned())
        .validate()
        .expect("valid config");
    let cases: [(&str, fn(&mut CommonConfig)); 5] = [
        ("textColor", |config| config.text_color = "nope".to_owned()),
        ("thinkingTextColor", |config| {
            config.thinking_text_color = "nope".to_owned()
        }),
        ("toolCallColor", |config| {
            config.tool_call_color = "nope".to_owned()
        }),
        ("agentResponseColor", |config| {
            config.agent_response_color = "nope".to_owned()
        }),
        ("notificationColor", |config| {
            config.notification_color = "nope".to_owned()
        }),
    ];
    for (field, mutate) in cases {
        let mut config = base.clone();
        mutate(&mut config);
        let error = Theme::from_config(&config, true).expect_err("invalid color");
        assert_eq!(
            error,
            format!("{field}: invalid color \"nope\": expected #RRGGBB")
        );
    }
}

#[test]
fn ansi_prefix_and_style_are_emitted_only_when_enabled() {
    let plain = Theme::from_colors(
        color("#ffffff"),
        color("#b0b0b0"),
        color("#ffffff"),
        color("#ffffff"),
        color("#ffffff"),
        false,
    );
    assert!(!plain.ansi_enabled());
    for role in StyleRole::ALL {
        assert_eq!(plain.prefix(role), "");
        assert_eq!(plain.style(role, "hello"), "hello");
        assert!(!plain.prefix(role).contains('\x1b'));
    }

    let colored = Theme::from_colors(
        color("#000000"),
        color("#ff0000"),
        color("#0000ff"),
        color("#00ff00"),
        color("#ff00ff"),
        true,
    );
    assert!(colored.ansi_enabled());
    assert_eq!(colored.prefix(StyleRole::Text), "\x1b[38;5;16m");
    assert_eq!(colored.prefix(StyleRole::Thinking), "\x1b[38;5;196m");
    assert_eq!(colored.prefix(StyleRole::ToolCall), "\x1b[38;5;21m");
    assert_eq!(colored.prefix(StyleRole::AgentResponse), "\x1b[38;5;46m");
    assert_eq!(colored.prefix(StyleRole::Notification), "\x1b[38;5;201m");
    assert_eq!(
        colored.style(StyleRole::Thinking, "abc"),
        "\x1b[38;5;196mabc\x1b[0m"
    );
}

#[test]
fn terminal_color_check_accepts_known_color_capable_terms() {
    for term in [
        "xterm-256color",
        "XTERM",
        "screen",
        "tmux-256color",
        "rxvt-unicode",
        "kitty",
        "alacritty",
        "foot",
        "linux",
        "ansi",
        "vt100-color",
        "custom256",
    ] {
        assert!(
            check_terminal_colors(Some(term), &ColorProbe::Fixed(None)).is_ok(),
            "term {term:?} should pass the heuristic"
        );
    }
}

#[test]
fn terminal_color_check_uses_probe_and_reports_failure_explicitly() {
    assert!(check_terminal_colors(Some("dumb"), &ColorProbe::Fixed(Some(256))).is_ok());
    assert!(check_terminal_colors(None, &ColorProbe::Fixed(Some(256))).is_ok());
    assert_eq!(
        check_terminal_colors(Some("dumb"), &ColorProbe::Fixed(None)),
        Err("terminal does not support 256 colors (TERM=\"dumb\")".to_owned())
    );
    assert_eq!(
        check_terminal_colors(Some("unknown"), &ColorProbe::Fixed(Some(8))),
        Err("terminal does not support 256 colors (TERM=\"unknown\")".to_owned())
    );
    assert_eq!(
        check_terminal_colors(None, &ColorProbe::Fixed(None)),
        Err("terminal does not support 256 colors (TERM=\"\")".to_owned())
    );
}
