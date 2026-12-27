use framework_session::keys::{
    ESC_TIMEOUT, MAX_PASTE_BYTES, PASTE_TIMEOUT, KeyDecoder, KeyEvent,
};

#[test]
fn decoder_decodes_utf8_and_survives_split_boundaries() {
    let mut decoder = KeyDecoder::new();
    assert_eq!(
        decoder.feed("hé🙂".as_bytes()),
        vec![
            KeyEvent::Char('h'),
            KeyEvent::Char('é'),
            KeyEvent::Char('🙂')
        ]
    );
    let mut split = KeyDecoder::new();
    let bytes = "🙂".as_bytes();
    assert!(split.feed(&bytes[..2]).is_empty());
    assert!(split.has_pending());
    assert_eq!(split.pending_timeout(), Some(ESC_TIMEOUT));
    assert_eq!(split.feed(&bytes[2..]), vec![KeyEvent::Char('🙂')]);
    assert!(!split.has_pending());
    assert_eq!(split.pending_timeout(), None);
}

#[test]
fn decoder_timeout_drops_incomplete_utf8_and_sequences_without_hanging() {
    let mut decoder = KeyDecoder::new();
    assert!(decoder.feed(&[0xf0, 0x9f]).is_empty());
    assert!(decoder.has_pending());
    assert_eq!(decoder.timeout(), vec![KeyEvent::Unknown]);
    assert!(!decoder.has_pending());
    assert_eq!(decoder.feed(b"a"), vec![KeyEvent::Char('a')]);

    let mut decoder = KeyDecoder::new();
    assert!(decoder.feed(b"\x1b[").is_empty());
    assert_eq!(decoder.timeout(), vec![KeyEvent::Unknown]);
    assert!(!decoder.has_pending());

    let mut decoder = KeyDecoder::new();
    let mut oversized = b"\x1b[".to_vec();
    oversized.extend(vec![b'1'; 64]);
    let events = decoder.feed(&oversized);
    assert!(events.is_empty());
    assert!(decoder.has_pending());
    assert_eq!(decoder.feed(b"A"), vec![KeyEvent::Unknown]);
    assert!(!decoder.has_pending());
}

#[test]
fn decoder_decodes_navigation_delete_and_control_keys() {
    let mut decoder = KeyDecoder::new();
    assert_eq!(
        decoder.feed(b"\x1b[A\x1b[B\x1b[C\x1b[D"),
        vec![
            KeyEvent::Up,
            KeyEvent::Down,
            KeyEvent::Right,
            KeyEvent::Left
        ]
    );
    assert_eq!(
        decoder.feed(b"\x1b[H\x1b[F\x1b[1~\x1b[4~\x1b[7~\x1b[8~\x1bOH\x1bOF\x1b[3~"),
        vec![
            KeyEvent::Home,
            KeyEvent::End,
            KeyEvent::Home,
            KeyEvent::End,
            KeyEvent::Home,
            KeyEvent::End,
            KeyEvent::Home,
            KeyEvent::End,
            KeyEvent::Delete
        ]
    );
    assert_eq!(
        decoder.feed(b"\x01\x05\x7f\x08\x03\x04"),
        vec![
            KeyEvent::Home,
            KeyEvent::End,
            KeyEvent::Backspace,
            KeyEvent::Backspace,
            KeyEvent::CtrlC,
            KeyEvent::CtrlD
        ]
    );
}

#[test]
fn decoder_maps_enter_newline_and_all_shift_enter_encodings() {
    let mut decoder = KeyDecoder::new();
    assert_eq!(decoder.feed(b"\r"), vec![KeyEvent::Enter]);
    assert_eq!(decoder.feed(b"\x1b[13u"), vec![KeyEvent::Enter]);
    assert_eq!(decoder.feed(b"\n"), vec![KeyEvent::Newline]);
    assert_eq!(decoder.feed(b"\x1b[13;2u"), vec![KeyEvent::Newline]);
    assert_eq!(decoder.feed(b"\x1b[27;2;13~"), vec![KeyEvent::Newline]);
    assert_eq!(decoder.feed(b"\x1b\r"), vec![KeyEvent::Newline]);
}

#[test]
fn decoder_disambiguates_bare_escape_timeout_from_sequences() {
    let mut decoder = KeyDecoder::new();
    assert!(decoder.feed(b"\x1b").is_empty());
    assert!(decoder.has_pending());
    assert_eq!(decoder.pending_timeout(), Some(ESC_TIMEOUT));
    assert_eq!(decoder.timeout(), vec![KeyEvent::Escape]);
    assert!(!decoder.has_pending());

    let mut decoder = KeyDecoder::new();
    assert!(decoder.feed(b"\x1b").is_empty());
    assert_eq!(decoder.feed(b"[A"), vec![KeyEvent::Up]);
    assert!(!decoder.has_pending());

    let mut decoder = KeyDecoder::new();
    assert!(decoder.feed(b"\x1b").is_empty());
    assert_eq!(decoder.feed(b"\r"), vec![KeyEvent::Newline]);
    assert!(!decoder.has_pending());

    let mut decoder = KeyDecoder::new();
    assert_eq!(decoder.feed(b"\x1b[27u"), vec![KeyEvent::Escape]);
    assert_eq!(decoder.feed(b"\x1b[999~"), vec![KeyEvent::Unknown]);
}

#[test]
fn decoder_reads_bracketed_paste_as_literal_multiline_text() {
    let mut decoder = KeyDecoder::new();
    let events = decoder.feed(b"\x1b[200~line1\r\nline2\rline3\x1b[201~");
    assert_eq!(events, vec![KeyEvent::Paste("line1\nline2\nline3".to_owned())]);
    assert!(!decoder.has_pending());

    let mut decoder = KeyDecoder::new();
    assert!(decoder.feed(b"\x1b[200~first\r").is_empty());
    assert_eq!(
        decoder.feed(b"\nsecond\x1b[201~"),
        vec![KeyEvent::Paste("first\nsecond".to_owned())]
    );
    assert_eq!(decoder.feed(b"\r"), vec![KeyEvent::Enter]);
}

#[test]
fn decoder_csi_u_maps_control_and_printable_keys() {
    let mut decoder = KeyDecoder::new();
    assert_eq!(
        decoder.feed(
            b"\x1b[99;5u\x1b[100;5u\x1b[110;5u\x1b[112;5u\x1b[114;5u\x1b[108;5u"
        ),
        vec![
            KeyEvent::CtrlC,
            KeyEvent::CtrlD,
            KeyEvent::CtrlN,
            KeyEvent::CtrlP,
            KeyEvent::CtrlR,
            KeyEvent::CtrlL,
        ]
    );
    assert_eq!(
        decoder.feed(b"\x1b[97;5u\x1b[101;5u\x1b[99;5:1u\x1b[108;5:1u"),
        vec![
            KeyEvent::Home,
            KeyEvent::End,
            KeyEvent::CtrlC,
            KeyEvent::CtrlL,
        ]
    );
    assert_eq!(
        decoder.feed("\x1b[97u\x1b[32u\x1b[233u\x1b[128578u".as_bytes()),
        vec![
            KeyEvent::Char('a'),
            KeyEvent::Char(' '),
            KeyEvent::Char('é'),
            KeyEvent::Char('🙂'),
        ]
    );
    assert_eq!(decoder.feed(b"\x0c"), vec![KeyEvent::CtrlL]);
    assert_eq!(
        decoder.feed(b"\x1b[27;5;99~\x1b[27;5;108~"),
        vec![KeyEvent::CtrlC, KeyEvent::CtrlL]
    );
}

#[test]
fn decoder_rejects_malformed_and_unknown_csi_u_sequences() {
    let malformed: [&[u8]; 10] = [
        b"\x1b[u",
        b"\x1b[;5u",
        b"\x1b[99;u",
        b"\x1b[99;0u",
        b"\x1b[99;5:u",
        b"\x1b[99;5:9u",
        b"\x1b[99;5:1:2u",
        b"\x1b[99;5;1u",
        b"\x1b[9:9;5u",
        b"\x1b[42949672960;5u",
    ];
    for bytes in malformed {
        let mut decoder = KeyDecoder::new();
        assert_eq!(
            decoder.feed(bytes),
            vec![KeyEvent::Unknown],
            "bytes {bytes:?}"
        );
        assert!(!decoder.has_pending(), "bytes {bytes:?}");
    }
    let mut decoder = KeyDecoder::new();
    assert_eq!(decoder.feed(b"\x1b[999~"), vec![KeyEvent::Unknown]);
    assert_eq!(decoder.feed(b"\x1b[13;9u"), vec![KeyEvent::Unknown]);
}

#[test]
fn decoder_emits_control_keys_immediately_mid_sequence() {
    let mut decoder = KeyDecoder::new();
    assert!(decoder.feed(b"\x1b[99;").is_empty());
    assert!(decoder.has_pending());
    assert_eq!(decoder.feed(b"\x03"), vec![KeyEvent::CtrlC]);
    assert!(!decoder.has_pending());
    assert_eq!(decoder.feed(b"a"), vec![KeyEvent::Char('a')]);

    assert!(decoder.feed(b"\x1b[200~unterminated").is_empty());
    assert!(decoder.has_pending());
    assert_eq!(decoder.feed(b"\x04"), vec![KeyEvent::CtrlD]);
    assert!(!decoder.has_pending());

    assert!(decoder.feed(&[0xf0, 0x9f]).is_empty());
    assert!(decoder.has_pending());
    assert_eq!(decoder.feed(b"\x0c"), vec![KeyEvent::CtrlL]);
    assert!(!decoder.has_pending());
    assert_eq!(decoder.feed(b"x"), vec![KeyEvent::Char('x')]);

    assert!(decoder.feed(b"\x1bO").is_empty());
    assert_eq!(decoder.feed(b"\x03"), vec![KeyEvent::CtrlC]);
    assert!(!decoder.has_pending());
}

#[test]
fn decoder_recovers_from_unterminated_and_oversized_bracketed_paste() {
    let mut decoder = KeyDecoder::new();
    assert!(decoder.feed(b"\x1b[200~partial\rtext").is_empty());
    assert!(decoder.has_pending());
    assert_eq!(decoder.pending_timeout(), Some(PASTE_TIMEOUT));
    assert_eq!(decoder.timeout(), vec![KeyEvent::Unknown]);
    assert!(!decoder.has_pending());
    assert_eq!(
        decoder.feed(b"ok"),
        vec![KeyEvent::Char('o'), KeyEvent::Char('k')]
    );

    let mut oversized = b"\x1b[200~".to_vec();
    oversized.extend(vec![b'x'; MAX_PASTE_BYTES + 1]);
    oversized.extend_from_slice(b"\x1b[201~");
    let mut decoder = KeyDecoder::new();
    assert_eq!(decoder.feed(&oversized), vec![KeyEvent::Unknown]);
    assert!(!decoder.has_pending());
    assert_eq!(
        decoder.feed(b"\x1b[200~a\r\nb\x1b[201~"),
        vec![KeyEvent::Paste("a\nb".to_owned())]
    );
    assert_eq!(decoder.feed(b"\r"), vec![KeyEvent::Enter]);
}

#[test]
fn decoder_maps_ctrl_history_redo_and_rejects_blockwise_visual_bytes() {
    let mut decoder = KeyDecoder::new();
    assert_eq!(
        decoder.feed(b"\x0e\x10\x12"),
        vec![KeyEvent::CtrlN, KeyEvent::CtrlP, KeyEvent::CtrlR]
    );
    assert_eq!(decoder.feed(b"\x16"), vec![KeyEvent::Unknown]);
}
