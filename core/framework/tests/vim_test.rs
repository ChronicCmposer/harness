use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{self, Write};
use std::rc::Rc;

use framework_core::CancellationToken;
use framework_session::input::ReadOutcome;
use framework_session::keys::KeyEvent;
use framework_session::render::PromptMode;
use framework_session::theme::{Color, StyleRole, Theme};
use framework_session::editor::{
    Editor, EditorAction, EditorCore, EditorMode, SelectionSpan, Terminal, VisualKind,
    layout_with_prompt,
};

fn theme(ansi: bool) -> Theme {
    let white = Color {
        r: 255,
        g: 255,
        b: 255,
    };
    Theme::from_colors(white, white, white, white, white, ansi)
}

fn type_text(core: &mut EditorCore, text: &str) {
    for character in text.chars() {
        let key = if character == '\n' {
            KeyEvent::Newline
        } else {
            KeyEvent::Char(character)
        };
        assert_eq!(
            core.apply_key(key),
            EditorAction::Continue,
            "inserting {character:?}"
        );
    }
}

fn normal(core: &mut EditorCore, keys: &str) {
    for character in keys.chars() {
        assert_eq!(
            core.apply_key(KeyEvent::Char(character)),
            EditorAction::Continue,
            "normal key {character:?}"
        );
    }
}

fn press(core: &mut EditorCore, key: KeyEvent) -> EditorAction {
    core.apply_key(key)
}

fn active(text: &str) -> EditorCore {
    let mut core = EditorCore::new();
    type_text(&mut core, text);
    assert_eq!(press(&mut core, KeyEvent::Escape), EditorAction::Continue);
    core
}

fn submit(core: &mut EditorCore, text: &str) {
    type_text(core, text);
    assert_eq!(
        press(core, KeyEvent::Enter),
        EditorAction::Submit(text.to_owned())
    );
}

#[test]
fn ctrl_l_preserves_text_cursor_mode_pending_and_undo_state_across_modes() {
    let mut insert = EditorCore::new();
    type_text(&mut insert, "abc");
    assert_eq!(press(&mut insert, KeyEvent::CtrlL), EditorAction::Clear);
    assert_eq!(insert.text(), "abc");
    assert_eq!(insert.cursor(), 3);
    assert_eq!(insert.mode(), EditorMode::Insert);
    type_text(&mut insert, "d");
    assert_eq!(press(&mut insert, KeyEvent::Escape), EditorAction::Continue);
    assert_eq!(insert.mode(), EditorMode::Normal);
    normal(&mut insert, "u");
    assert_eq!(insert.text(), "");
    assert_eq!(insert.mode(), EditorMode::Normal);

    let mut normal_mode = active("abc");
    assert_eq!(normal_mode.cursor(), 3);
    assert_eq!(
        press(&mut normal_mode, KeyEvent::CtrlL),
        EditorAction::Clear
    );
    assert_eq!(normal_mode.text(), "abc");
    assert_eq!(normal_mode.cursor(), 3);
    assert_eq!(normal_mode.mode(), EditorMode::Normal);

    let mut operator_pending = active("abc");
    normal(&mut operator_pending, "0d");
    assert_eq!(
        press(&mut operator_pending, KeyEvent::CtrlL),
        EditorAction::Clear
    );
    assert_eq!(operator_pending.text(), "abc");
    assert_eq!(operator_pending.cursor(), 0);
    assert_eq!(operator_pending.mode(), EditorMode::Normal);
    assert_eq!(
        press(&mut operator_pending, KeyEvent::Char('d')),
        EditorAction::Continue
    );
    assert_eq!(operator_pending.text(), "");
    assert_eq!(operator_pending.mode(), EditorMode::Normal);

    let mut count_pending = active("abcd");
    normal(&mut count_pending, "02");
    assert_eq!(
        press(&mut count_pending, KeyEvent::CtrlL),
        EditorAction::Clear
    );
    assert_eq!(count_pending.text(), "abcd");
    assert_eq!(count_pending.cursor(), 0);
    assert_eq!(
        press(&mut count_pending, KeyEvent::Char('x')),
        EditorAction::Continue
    );
    assert_eq!(count_pending.text(), "cd");
    assert_eq!(count_pending.mode(), EditorMode::Normal);

    let mut replace_pending = active("ab");
    normal(&mut replace_pending, "0r");
    assert_eq!(
        press(&mut replace_pending, KeyEvent::CtrlL),
        EditorAction::Clear
    );
    assert_eq!(
        press(&mut replace_pending, KeyEvent::Char('z')),
        EditorAction::Continue
    );
    assert_eq!(replace_pending.text(), "zb");
    assert_eq!(replace_pending.mode(), EditorMode::Normal);

    let mut visual = active("abcd");
    normal(&mut visual, "0v");
    let selection_before = visual.selection();
    assert!(selection_before.is_some());
    assert_eq!(visual.mode(), EditorMode::Visual(VisualKind::Char));
    assert_eq!(press(&mut visual, KeyEvent::CtrlL), EditorAction::Clear);
    assert_eq!(visual.text(), "abcd");
    assert_eq!(visual.cursor(), 0);
    assert_eq!(visual.selection(), selection_before);
    assert_eq!(visual.mode(), EditorMode::Visual(VisualKind::Char));
    normal(&mut visual, "2");
    assert_eq!(press(&mut visual, KeyEvent::CtrlL), EditorAction::Clear);
    assert_eq!(visual.selection(), selection_before);
    assert_eq!(
        press(&mut visual, KeyEvent::Char('l')),
        EditorAction::Continue
    );
    assert_eq!(visual.cursor(), 2);
    assert_eq!(visual.mode(), EditorMode::Visual(VisualKind::Char));

    let mut search = active("abc");
    assert_eq!(
        press(&mut search, KeyEvent::Char('/')),
        EditorAction::Continue
    );
    type_text(&mut search, "b");
    assert_eq!(search.display_text(), "b");
    assert_eq!(search.display_cursor(), 1);
    assert_eq!(
        search.mode(),
        EditorMode::Search(framework_session::editor::SearchDirection::Forward)
    );
    assert_eq!(press(&mut search, KeyEvent::CtrlL), EditorAction::Clear);
    assert_eq!(search.text(), "abc");
    assert_eq!(search.display_text(), "b");
    assert_eq!(search.display_cursor(), 1);
    assert_eq!(
        search.mode(),
        EditorMode::Search(framework_session::editor::SearchDirection::Forward)
    );
    assert_eq!(press(&mut search, KeyEvent::Enter), EditorAction::Continue);
    assert_eq!(search.cursor(), 1);
    assert_eq!(search.mode(), EditorMode::Normal);

    let mut undo = active("abcd");
    normal(&mut undo, "0x");
    assert_eq!(undo.text(), "bcd");
    assert_eq!(press(&mut undo, KeyEvent::CtrlL), EditorAction::Clear);
    assert_eq!(undo.text(), "bcd");
    normal(&mut undo, "u");
    assert_eq!(undo.text(), "abcd");
}

#[test]
fn modal_state_transitions_update_prompt_modes_and_reset_on_submission() {
    let mut core = EditorCore::new();
    assert_eq!(core.mode(), EditorMode::Insert);
    assert_eq!(core.prompt_mode(), PromptMode::Insert);
    type_text(&mut core, "abc");
    assert_eq!(core.cursor(), 3);
    assert_eq!(press(&mut core, KeyEvent::Escape), EditorAction::Continue);
    assert_eq!(core.mode(), EditorMode::Normal);
    assert_eq!(core.prompt_mode(), PromptMode::Normal);
    assert_eq!(core.cursor(), 3);
    assert_eq!(press(&mut core, KeyEvent::Escape), EditorAction::Continue);
    assert_eq!(core.mode(), EditorMode::Normal);
    assert_eq!(core.cursor(), 3);
    normal(&mut core, "v");
    assert_eq!(core.mode(), EditorMode::Visual(VisualKind::Char));
    assert_eq!(core.prompt_mode(), PromptMode::Visual);
    assert_eq!(press(&mut core, KeyEvent::Escape), EditorAction::Continue);
    assert_eq!(core.mode(), EditorMode::Normal);
    normal(&mut core, "v");
    assert_eq!(core.mode(), EditorMode::Visual(VisualKind::Char));
    normal(&mut core, "v");
    assert_eq!(core.mode(), EditorMode::Normal);
    normal(&mut core, "V");
    assert_eq!(core.mode(), EditorMode::Visual(VisualKind::Line));
    normal(&mut core, "V");
    assert_eq!(core.mode(), EditorMode::Normal);
    normal(&mut core, "V");
    normal(&mut core, "v");
    assert_eq!(core.mode(), EditorMode::Normal);
    assert_eq!(press(&mut core, KeyEvent::Enter), EditorAction::Submit("abc".to_owned()));
    assert_eq!(core.mode(), EditorMode::Insert);
    assert_eq!(core.prompt_mode(), PromptMode::Insert);
    assert!(core.is_empty());
    assert_eq!(core.cursor(), 0);
    assert_eq!(core.history(), ["abc"]);
    assert_eq!(press(&mut core, KeyEvent::Enter), EditorAction::Continue);
    assert_eq!(core.mode(), EditorMode::Insert);
    assert!(core.is_empty());
}

#[test]
fn normal_motions_with_counts_cover_lines_words_and_edges() {
    let mut core = active("foo bar\nbaz qux");
    normal(&mut core, "gg");
    assert_eq!(core.cursor(), 0);
    normal(&mut core, "w");
    assert_eq!(core.cursor(), 4);
    normal(&mut core, "gg");
    normal(&mut core, "2w");
    assert_eq!(core.cursor(), 8);
    normal(&mut core, "b");
    assert_eq!(core.cursor(), 4);
    normal(&mut core, "2b");
    assert_eq!(core.cursor(), 0);
    normal(&mut core, "gg");
    normal(&mut core, "e");
    assert_eq!(core.cursor(), 2);
    normal(&mut core, "gg");
    normal(&mut core, "2e");
    assert_eq!(core.cursor(), 6);
    normal(&mut core, "gg");
    normal(&mut core, "$");
    assert_eq!(core.cursor(), 6);
    normal(&mut core, "G");
    assert_eq!(core.cursor(), 8);
    normal(&mut core, "gg");
    assert_eq!(core.cursor(), 0);

    let mut words = active("foo.bar baz");
    normal(&mut words, "gg");
    normal(&mut words, "w");
    assert_eq!(words.cursor(), 3);
    normal(&mut words, "gg");
    normal(&mut words, "W");
    assert_eq!(words.cursor(), 8);
    normal(&mut words, "gg");
    normal(&mut words, "E");
    assert_eq!(words.cursor(), 6);
    normal(&mut words, "b");
    assert_eq!(words.cursor(), 4);
    normal(&mut words, "B");
    assert_eq!(words.cursor(), 0);

    let mut counted = active("one two three");
    normal(&mut counted, "gg");
    normal(&mut counted, "$");
    assert_eq!(counted.cursor(), 12);
    normal(&mut counted, "b");
    assert_eq!(counted.cursor(), 8);
    normal(&mut counted, "2b");
    assert_eq!(counted.cursor(), 0);
    normal(&mut counted, "3e");
    assert_eq!(counted.cursor(), 12);

    let mut indented = active("  foo\n\tbar");
    normal(&mut indented, "gg");
    assert_eq!(indented.cursor(), 2);
    normal(&mut indented, "0");
    assert_eq!(indented.cursor(), 0);
    normal(&mut indented, "^");
    assert_eq!(indented.cursor(), 2);
    normal(&mut indented, "G");
    assert_eq!(indented.cursor(), 7);
    normal(&mut indented, "0");
    assert_eq!(indented.cursor(), 6);
    normal(&mut indented, "^");
    assert_eq!(indented.cursor(), 7);
    normal(&mut indented, "$");
    assert_eq!(indented.cursor(), 9);

    let mut vertical = active("abcd\nx\nabcdef");
    normal(&mut vertical, "gg");
    normal(&mut vertical, "2l");
    assert_eq!(vertical.cursor(), 2);
    normal(&mut vertical, "2j");
    assert_eq!(vertical.cursor(), 9);
    normal(&mut vertical, "k");
    assert_eq!(vertical.cursor(), 5);
    normal(&mut vertical, "2G");
    assert_eq!(vertical.cursor(), 5);
    normal(&mut vertical, "3G");
    assert_eq!(vertical.cursor(), 7);
    normal(&mut vertical, "99G");
    assert_eq!(vertical.cursor(), 7);
    normal(&mut vertical, "2gg");
    assert_eq!(vertical.cursor(), 5);
    normal(&mut vertical, "gg");
    normal(&mut vertical, "999999999l");
    assert_eq!(vertical.cursor(), 3);
    normal(&mut vertical, "999999999h");
    assert_eq!(vertical.cursor(), 0);
}

#[test]
fn normal_delete_substitute_replace_and_join_commands_work() {
    let mut core = active("abc");
    normal(&mut core, "0");
    normal(&mut core, "2x");
    assert_eq!(core.text(), "c");
    assert_eq!(core.cursor(), 0);
    assert_eq!(core.register().text, "ab");
    assert!(!core.register().linewise);

    let mut before = active("abcd");
    normal(&mut before, "0");
    normal(&mut before, "3l");
    normal(&mut before, "2X");
    assert_eq!(before.text(), "ad");
    assert_eq!(before.cursor(), 1);
    assert_eq!(before.register().text, "bc");

    let mut delete_to_end = active("abc\ndef");
    normal(&mut delete_to_end, "gg");
    normal(&mut delete_to_end, "l");
    normal(&mut delete_to_end, "D");
    assert_eq!(delete_to_end.text(), "a\ndef");
    assert_eq!(delete_to_end.cursor(), 0);
    assert_eq!(delete_to_end.register().text, "bc");
    assert_eq!(core.mode(), EditorMode::Normal);

    let mut change_to_end = active("abc");
    normal(&mut change_to_end, "0");
    normal(&mut change_to_end, "l");
    normal(&mut change_to_end, "C");
    assert_eq!(change_to_end.text(), "a");
    assert_eq!(change_to_end.mode(), EditorMode::Insert);
    assert_eq!(change_to_end.cursor(), 1);
    assert_eq!(change_to_end.register().text, "bc");
    type_text(&mut change_to_end, "Z");
    assert_eq!(change_to_end.text(), "aZ");
    assert_eq!(press(&mut change_to_end, KeyEvent::Escape), EditorAction::Continue);
    assert_eq!(change_to_end.mode(), EditorMode::Normal);

    let mut substitute = active("abcd");
    normal(&mut substitute, "0");
    normal(&mut substitute, "2s");
    assert_eq!(substitute.text(), "cd");
    assert_eq!(substitute.mode(), EditorMode::Insert);
    assert_eq!(substitute.cursor(), 0);
    assert_eq!(substitute.register().text, "ab");
    type_text(&mut substitute, "XY");
    assert_eq!(substitute.text(), "XYcd");
    press(&mut substitute, KeyEvent::Escape);

    let mut substitute_line = active("one\ntwo");
    normal(&mut substitute_line, "gg");
    normal(&mut substitute_line, "S");
    assert_eq!(substitute_line.text(), "\ntwo");
    assert_eq!(substitute_line.mode(), EditorMode::Insert);
    assert_eq!(substitute_line.cursor(), 0);
    assert_eq!(substitute_line.register().text, "one");
    assert!(substitute_line.register().linewise);
    type_text(&mut substitute_line, "X");
    assert_eq!(substitute_line.text(), "X\ntwo");
    press(&mut substitute_line, KeyEvent::Escape);

    let mut replace = active("abcd");
    normal(&mut replace, "0");
    normal(&mut replace, "2rX");
    assert_eq!(replace.text(), "XXcd");
    assert_eq!(replace.cursor(), 0);
    normal(&mut replace, "10rY");
    assert_eq!(replace.text(), "XXcd");

    let mut join = active("one\n  two\nthree");
    normal(&mut join, "gg");
    normal(&mut join, "J");
    assert_eq!(join.text(), "one two\nthree");
    normal(&mut join, "J");
    assert_eq!(join.text(), "one two three");
    let mut counted_join = active("a\nb\nc\nd");
    normal(&mut counted_join, "gg");
    normal(&mut counted_join, "3J");
    assert_eq!(counted_join.text(), "a b c\nd");
}

#[test]
fn normal_mode_entries_and_paste_use_the_unnamed_register() {
    let mut core = active("abc");
    normal(&mut core, "0");
    normal(&mut core, "yl");
    assert_eq!(core.register().text, "a");
    normal(&mut core, "p");
    assert_eq!(core.text(), "aabc");
    assert_eq!(core.cursor(), 1);
    let mut paste_before = active("abc");
    normal(&mut paste_before, "0");
    normal(&mut paste_before, "yl");
    normal(&mut paste_before, "P");
    assert_eq!(paste_before.text(), "aabc");
    assert_eq!(paste_before.cursor(), 0);

    let mut linewise = active("one\ntwo\nthree");
    normal(&mut linewise, "gg");
    normal(&mut linewise, "yy");
    assert_eq!(linewise.register().text, "one");
    assert!(linewise.register().linewise);
    normal(&mut linewise, "dd");
    assert_eq!(linewise.text(), "two\nthree");
    assert_eq!(linewise.cursor(), 0);
    assert_eq!(linewise.register().text, "one");
    normal(&mut linewise, "p");
    assert_eq!(linewise.text(), "two\none\nthree");
    assert_eq!(linewise.cursor(), 4);
    normal(&mut linewise, "gg");
    normal(&mut linewise, "P");
    assert_eq!(linewise.text(), "one\ntwo\none\nthree");

    let mut entries = active("abc");
    normal(&mut entries, "0");
    normal(&mut entries, "i");
    assert_eq!(entries.mode(), EditorMode::Insert);
    type_text(&mut entries, "X");
    assert_eq!(entries.text(), "Xabc");
    let mut append = active("abc");
    normal(&mut append, "0");
    normal(&mut append, "a");
    type_text(&mut append, "X");
    assert_eq!(append.text(), "aXbc");
    let mut append_end = active("abc");
    normal(&mut append_end, "0");
    normal(&mut append_end, "A");
    type_text(&mut append_end, "X");
    assert_eq!(append_end.text(), "abcX");
    let mut insert_first = active("  abc");
    normal(&mut insert_first, "G");
    normal(&mut insert_first, "I");
    type_text(&mut insert_first, "X");
    assert_eq!(insert_first.text(), "  Xabc");
    let mut open_below = active("abc");
    normal(&mut open_below, "0");
    normal(&mut open_below, "o");
    assert_eq!(open_below.text(), "abc\n");
    assert_eq!(open_below.cursor(), 4);
    assert_eq!(open_below.mode(), EditorMode::Insert);
    type_text(&mut open_below, "X");
    assert_eq!(open_below.text(), "abc\nX");
    let mut open_above = active("abc");
    normal(&mut open_above, "0");
    normal(&mut open_above, "O");
    assert_eq!(open_above.text(), "\nabc");
    assert_eq!(open_above.cursor(), 0);
    type_text(&mut open_above, "X");
    assert_eq!(open_above.text(), "X\nabc");
}

#[test]
fn operators_with_counts_motions_and_doubled_forms_work() {
    let mut word = active("one two three");
    normal(&mut word, "gg");
    normal(&mut word, "dw");
    assert_eq!(word.text(), "two three");
    assert_eq!(word.register().text, "one ");
    normal(&mut word, "u");
    assert_eq!(word.text(), "one two three");
    normal(&mut word, "d2w");
    assert_eq!(word.text(), "three");
    assert_eq!(word.register().text, "one two ");
    normal(&mut word, "u");
    normal(&mut word, "2dw");
    assert_eq!(word.text(), "three");

    let mut lines = active("one\ntwo\nthree");
    normal(&mut lines, "gg");
    normal(&mut lines, "dj");
    assert_eq!(lines.text(), "three");
    assert_eq!(lines.register().text, "one\ntwo");
    assert!(lines.register().linewise);
    let mut all = active("one\ntwo\nthree");
    normal(&mut all, "gg");
    normal(&mut all, "dG");
    assert!(all.is_empty());
    assert_eq!(all.register().text, "one\ntwo\nthree");
    let mut to_start = active("one\ntwo\nthree");
    normal(&mut to_start, "G");
    normal(&mut to_start, "dgg");
    assert!(to_start.is_empty());

    let mut twice = active("one\ntwo\nthree");
    normal(&mut twice, "gg");
    normal(&mut twice, "2dd");
    assert_eq!(twice.text(), "three");
    assert_eq!(twice.register().text, "one\ntwo");
    let mut yank = active("one\ntwo\nthree");
    normal(&mut yank, "gg");
    normal(&mut yank, "2yy");
    assert_eq!(yank.text(), "one\ntwo\nthree");
    assert_eq!(yank.register().text, "one\ntwo");
    assert!(yank.register().linewise);

    let mut change = active("foo bar");
    normal(&mut change, "gg");
    normal(&mut change, "cw");
    assert_eq!(change.text(), " bar");
    assert_eq!(change.mode(), EditorMode::Insert);
    assert_eq!(change.register().text, "foo");
    type_text(&mut change, "XY");
    assert_eq!(change.text(), "XY bar");
    press(&mut change, KeyEvent::Escape);
    normal(&mut change, "u");
    assert_eq!(change.text(), "foo bar");
    assert_eq!(change.cursor(), 0);

    let mut change_line = active("one\ntwo\nthree");
    normal(&mut change_line, "gg");
    normal(&mut change_line, "cc");
    assert_eq!(change_line.text(), "\ntwo\nthree");
    assert_eq!(change_line.cursor(), 0);
    assert_eq!(change_line.mode(), EditorMode::Insert);
    assert_eq!(change_line.register().text, "one");
    type_text(&mut change_line, "X");
    assert_eq!(change_line.text(), "X\ntwo\nthree");
    press(&mut change_line, KeyEvent::Escape);
    let mut change_two = active("one\ntwo\nthree");
    normal(&mut change_two, "gg");
    normal(&mut change_two, "2cc");
    assert_eq!(change_two.text(), "\nthree");
    assert_eq!(change_two.register().text, "one\ntwo");
    assert!(change_two.register().linewise);

    let mut to_line_end = active("abc\ndef");
    normal(&mut to_line_end, "gg");
    normal(&mut to_line_end, "d$");
    assert_eq!(to_line_end.text(), "\ndef");
    assert_eq!(to_line_end.register().text, "abc");
    let mut to_line_start = active("abcdef");
    normal(&mut to_line_start, "0");
    normal(&mut to_line_start, "3l");
    normal(&mut to_line_start, "d0");
    assert_eq!(to_line_start.text(), "def");
    assert_eq!(to_line_start.register().text, "abc");
}

#[test]
fn normal_undo_redo_snapshots_commands_and_insert_sessions() {
    let mut core = active("abc");
    normal(&mut core, "0");
    normal(&mut core, "x");
    assert_eq!(core.text(), "bc");
    normal(&mut core, "u");
    assert_eq!(core.text(), "abc");
    assert_eq!(core.cursor(), 0);
    press(&mut core, KeyEvent::CtrlR);
    assert_eq!(core.text(), "bc");
    assert_eq!(core.cursor(), 0);
    normal(&mut core, "x");
    assert_eq!(core.text(), "c");
    press(&mut core, KeyEvent::CtrlR);
    assert_eq!(core.text(), "c");

    let mut sequence = active("abc");
    normal(&mut sequence, "0");
    normal(&mut sequence, "x");
    normal(&mut sequence, "x");
    assert_eq!(sequence.text(), "c");
    normal(&mut sequence, "u");
    assert_eq!(sequence.text(), "bc");
    normal(&mut sequence, "u");
    assert_eq!(sequence.text(), "abc");
    press(&mut sequence, KeyEvent::CtrlR);
    assert_eq!(sequence.text(), "bc");
    press(&mut sequence, KeyEvent::CtrlR);
    assert_eq!(sequence.text(), "c");

    let mut insert = active("abc");
    normal(&mut insert, "gg");
    normal(&mut insert, "i");
    type_text(&mut insert, "XY");
    assert_eq!(insert.text(), "XYabc");
    assert_eq!(insert.cursor(), 2);
    press(&mut insert, KeyEvent::Escape);
    assert_eq!(insert.cursor(), 2);
    normal(&mut insert, "u");
    assert_eq!(insert.text(), "abc");
    assert_eq!(insert.cursor(), 0);
    press(&mut insert, KeyEvent::CtrlR);
    assert_eq!(insert.text(), "XYabc");
    assert_eq!(insert.cursor(), 2);

    let mut initial = EditorCore::new();
    type_text(&mut initial, "abc");
    press(&mut initial, KeyEvent::Escape);
    normal(&mut initial, "u");
    assert!(initial.is_empty());
    assert_eq!(initial.cursor(), 0);
    press(&mut initial, KeyEvent::CtrlR);
    assert_eq!(initial.text(), "abc");
    assert_eq!(initial.cursor(), 3);
}

#[test]
fn visual_character_selection_operations_and_swapping_ends_work() {
    let mut core = active("abcdef");
    normal(&mut core, "0");
    normal(&mut core, "v");
    normal(&mut core, "ll");
    assert_eq!(
        core.selection(),
        Some(SelectionSpan {
            start: 0,
            end: 3,
            linewise: false
        })
    );
    normal(&mut core, "o");
    assert_eq!(core.cursor(), 0);
    assert_eq!(
        core.selection(),
        Some(SelectionSpan {
            start: 0,
            end: 3,
            linewise: false
        })
    );
    normal(&mut core, "l");
    assert_eq!(
        core.selection(),
        Some(SelectionSpan {
            start: 1,
            end: 3,
            linewise: false
        })
    );
    normal(&mut core, "d");
    assert_eq!(core.text(), "adef");
    assert_eq!(core.cursor(), 1);
    assert_eq!(core.mode(), EditorMode::Normal);
    assert_eq!(core.register().text, "bc");
    assert!(!core.register().linewise);
    normal(&mut core, "u");
    assert_eq!(core.text(), "abcdef");
    assert_eq!(core.cursor(), 1);
    press(&mut core, KeyEvent::CtrlR);
    assert_eq!(core.text(), "adef");

    let mut yank = active("abcdef");
    normal(&mut yank, "0");
    normal(&mut yank, "vll");
    normal(&mut yank, "y");
    assert_eq!(yank.text(), "abcdef");
    assert_eq!(yank.cursor(), 0);
    assert_eq!(yank.register().text, "abc");
    assert_eq!(yank.mode(), EditorMode::Normal);

    let mut change = active("abcdef");
    normal(&mut change, "0");
    normal(&mut change, "vll");
    normal(&mut change, "c");
    assert_eq!(change.text(), "def");
    assert_eq!(change.cursor(), 0);
    assert_eq!(change.mode(), EditorMode::Insert);
    assert_eq!(change.register().text, "abc");
    type_text(&mut change, "XY");
    assert_eq!(change.text(), "XYdef");
    press(&mut change, KeyEvent::Escape);
    normal(&mut change, "u");
    assert_eq!(change.text(), "abcdef");
    assert_eq!(change.cursor(), 2);

    let mut delete_x = active("abcdef");
    normal(&mut delete_x, "0");
    normal(&mut delete_x, "vlx");
    assert_eq!(delete_x.text(), "cdef");
    assert_eq!(delete_x.register().text, "ab");

    let mut replace = active("abcdef");
    normal(&mut replace, "0");
    normal(&mut replace, "v2lrX");
    assert_eq!(replace.text(), "XXXdef");
    assert_eq!(replace.cursor(), 0);
    assert_eq!(replace.mode(), EditorMode::Normal);

    let mut paste = active("abcdef");
    normal(&mut paste, "0");
    normal(&mut paste, "lvly");
    assert_eq!(paste.register().text, "bc");
    normal(&mut paste, "2lvlp");
    assert_eq!(paste.text(), "abcbcf");
    assert_eq!(paste.register().text, "de");

    let mut paste_upper = active("abcdef");
    normal(&mut paste_upper, "0");
    normal(&mut paste_upper, "lvly");
    normal(&mut paste_upper, "2lvlP");
    assert_eq!(paste_upper.text(), "abcbcf");

    let mut counted = active("abcdef");
    normal(&mut counted, "0");
    normal(&mut counted, "v2l");
    assert_eq!(
        counted.selection(),
        Some(SelectionSpan {
            start: 0,
            end: 3,
            linewise: false
        })
    );

    let mut visual_undo = active("abcdef");
    normal(&mut visual_undo, "0");
    normal(&mut visual_undo, "x");
    assert_eq!(visual_undo.text(), "bcdef");
    normal(&mut visual_undo, "0vl");
    normal(&mut visual_undo, "u");
    assert_eq!(visual_undo.text(), "abcdef");
    assert_eq!(visual_undo.mode(), EditorMode::Normal);
    normal(&mut visual_undo, "0vl");
    press(&mut visual_undo, KeyEvent::CtrlR);
    assert_eq!(visual_undo.text(), "bcdef");

    let mut newline_replace = active("abc\ndef");
    normal(&mut newline_replace, "gg");
    normal(&mut newline_replace, "vjrx");
    assert_eq!(newline_replace.text(), "xxx\nxef");
}

#[test]
fn visual_line_selection_operations_preserve_whole_lines() {
    let mut core = active("one\ntwo\nthree");
    normal(&mut core, "gg");
    normal(&mut core, "V");
    assert_eq!(core.mode(), EditorMode::Visual(VisualKind::Line));
    normal(&mut core, "j");
    assert_eq!(
        core.selection(),
        Some(SelectionSpan {
            start: 0,
            end: 7,
            linewise: true
        })
    );
    normal(&mut core, "d");
    assert_eq!(core.text(), "three");
    assert_eq!(core.cursor(), 0);
    assert_eq!(core.register().text, "one\ntwo");
    assert!(core.register().linewise);
    assert_eq!(core.mode(), EditorMode::Normal);

    let mut yank = active("one\ntwo\nthree");
    normal(&mut yank, "gg");
    normal(&mut yank, "Vjy");
    assert_eq!(yank.register().text, "one\ntwo");
    assert!(yank.register().linewise);
    assert_eq!(yank.cursor(), 0);
    normal(&mut yank, "p");
    assert_eq!(yank.text(), "one\none\ntwo\ntwo\nthree");
    assert_eq!(yank.cursor(), 4);

    let mut change = active("one\ntwo\nthree");
    normal(&mut change, "gg");
    normal(&mut change, "Vjc");
    assert_eq!(change.text(), "\nthree");
    assert_eq!(change.cursor(), 0);
    assert_eq!(change.mode(), EditorMode::Insert);
    assert_eq!(change.register().text, "one\ntwo");
    assert!(change.register().linewise);
    type_text(&mut change, "X");
    assert_eq!(change.text(), "X\nthree");
    press(&mut change, KeyEvent::Escape);

    let mut replace = active("one\ntwo\nthree");
    normal(&mut replace, "gg");
    normal(&mut replace, "VjrX");
    assert_eq!(replace.text(), "XXX\nXXX\nthree");

    let mut paste_lines = active("one\ntwo\nthree");
    normal(&mut paste_lines, "gg");
    normal(&mut paste_lines, "Vjy");
    normal(&mut paste_lines, "2jVp");
    assert_eq!(paste_lines.text(), "one\ntwo\none\ntwo");
}

#[test]
fn visual_utf8_selection_stays_on_character_boundaries() {
    let mut core = active("aé🙂b");
    normal(&mut core, "0");
    normal(&mut core, "vll");
    let span = core.selection().expect("selection");
    assert_eq!(
        span,
        SelectionSpan {
            start: 0,
            end: 7,
            linewise: false
        }
    );
    assert!(core.text().is_char_boundary(span.start));
    assert!(core.text().is_char_boundary(span.end));
    normal(&mut core, "d");
    assert_eq!(core.text(), "b");
    assert_eq!(core.register().text, "aé🙂");
    assert!(core.cursor() <= core.text().len());
    assert!(core.text().is_char_boundary(core.cursor()));
}

#[test]
fn search_supports_forward_backward_wrap_repeat_and_cancel() {
    let mut core = active("alpha beta alpha gamma alpha");
    normal(&mut core, "0");
    normal(&mut core, "/");
    assert_eq!(core.mode(), EditorMode::Search(framework_session::editor::SearchDirection::Forward));
    assert_eq!(core.display_prompt_override(), Some("/"));
    assert_eq!(core.display_text(), "");
    type_text(&mut core, "alpha");
    assert_eq!(core.display_text(), "alpha");
    assert_eq!(core.text(), "alpha beta alpha gamma alpha");
    assert_eq!(press(&mut core, KeyEvent::Enter), EditorAction::Continue);
    assert_eq!(core.mode(), EditorMode::Normal);
    assert_eq!(core.cursor(), 11);
    normal(&mut core, "n");
    assert_eq!(core.cursor(), 23);
    normal(&mut core, "n");
    assert_eq!(core.cursor(), 0);
    normal(&mut core, "N");
    assert_eq!(core.cursor(), 23);

    normal(&mut core, "0");
    normal(&mut core, "?");
    assert_eq!(core.display_prompt_override(), Some("?"));
    type_text(&mut core, "beta");
    assert_eq!(press(&mut core, KeyEvent::Enter), EditorAction::Continue);
    assert_eq!(core.cursor(), 6);
    assert_eq!(core.text(), "alpha beta alpha gamma alpha");

    let mut repeat = active("alpha beta alpha");
    normal(&mut repeat, "0");
    normal(&mut repeat, "/");
    type_text(&mut repeat, "alpha");
    press(&mut repeat, KeyEvent::Enter);
    assert_eq!(repeat.cursor(), 11);
    normal(&mut repeat, "/");
    assert_eq!(press(&mut repeat, KeyEvent::Enter), EditorAction::Continue);
    assert_eq!(repeat.cursor(), 0);

    let mut cancel = active("abc");
    normal(&mut cancel, "0");
    normal(&mut cancel, "/");
    type_text(&mut cancel, "b");
    assert_eq!(cancel.display_text(), "b");
    assert_eq!(press(&mut cancel, KeyEvent::Escape), EditorAction::Continue);
    assert_eq!(cancel.mode(), EditorMode::Normal);
    assert_eq!(cancel.cursor(), 0);
    assert_eq!(cancel.text(), "abc");
    assert_eq!(cancel.display_prompt_override(), None);
    normal(&mut cancel, "/");
    assert_eq!(press(&mut cancel, KeyEvent::Enter), EditorAction::Continue);
    assert_eq!(cancel.mode(), EditorMode::Normal);
    assert_eq!(cancel.cursor(), 0);

    let mut editing = active("abc");
    normal(&mut editing, "0");
    normal(&mut editing, "/");
    type_text(&mut editing, "ab");
    assert_eq!(press(&mut editing, KeyEvent::Backspace), EditorAction::Continue);
    type_text(&mut editing, "c");
    assert_eq!(editing.display_text(), "ac");
    assert_eq!(press(&mut editing, KeyEvent::Left), EditorAction::Continue);
    assert_eq!(press(&mut editing, KeyEvent::Delete), EditorAction::Continue);
    assert_eq!(editing.display_text(), "a");
    assert_eq!(press(&mut editing, KeyEvent::Escape), EditorAction::Continue);
    assert_eq!(editing.text(), "abc");
}

#[test]
fn search_is_literal_case_sensitive_and_reports_missing_patterns() {
    let mut core = active("Foo foo");
    normal(&mut core, "0");
    normal(&mut core, "/");
    type_text(&mut core, "foo");
    assert_eq!(press(&mut core, KeyEvent::Enter), EditorAction::Continue);
    assert_eq!(core.cursor(), 4);
    normal(&mut core, "/");
    type_text(&mut core, "FOO");
    assert_eq!(
        press(&mut core, KeyEvent::Enter),
        EditorAction::Notice("Pattern not found: FOO".to_owned())
    );
    assert_eq!(core.cursor(), 4);
    assert_eq!(core.text(), "Foo foo");
    assert_eq!(core.mode(), EditorMode::Normal);
    assert_eq!(
        press(&mut core, KeyEvent::Char('n')),
        EditorAction::Notice("Pattern not found: FOO".to_owned())
    );
    assert_eq!(core.cursor(), 4);

    let mut missing = active("abc");
    normal(&mut missing, "0");
    normal(&mut missing, "/");
    type_text(&mut missing, "zzz");
    assert_eq!(
        press(&mut missing, KeyEvent::Enter),
        EditorAction::Notice("Pattern not found: zzz".to_owned())
    );
    assert_eq!(missing.cursor(), 0);
    assert_eq!(missing.text(), "abc");

    let mut interrupt = active("abc");
    normal(&mut interrupt, "0");
    normal(&mut interrupt, "/");
    assert_eq!(press(&mut interrupt, KeyEvent::CtrlC), EditorAction::Interrupted);
    assert_eq!(interrupt.mode(), EditorMode::Insert);
    assert_eq!(interrupt.text(), "");
    assert_eq!(press(&mut interrupt, KeyEvent::CtrlC), EditorAction::Shutdown);
}

#[test]
fn history_navigation_works_in_insert_and_normal_without_breaking_jk() {
    let mut core = EditorCore::new();
    submit(&mut core, "one");
    submit(&mut core, "two");
    type_text(&mut core, "draft");
    assert_eq!(press(&mut core, KeyEvent::Up), EditorAction::Continue);
    assert_eq!(core.text(), "two");
    assert_eq!(press(&mut core, KeyEvent::Up), EditorAction::Continue);
    assert_eq!(core.text(), "one");
    assert_eq!(press(&mut core, KeyEvent::Up), EditorAction::Continue);
    assert_eq!(core.text(), "one");
    assert_eq!(press(&mut core, KeyEvent::Down), EditorAction::Continue);
    assert_eq!(core.text(), "two");
    assert_eq!(press(&mut core, KeyEvent::Down), EditorAction::Continue);
    assert_eq!(core.text(), "draft");
    assert_eq!(press(&mut core, KeyEvent::Down), EditorAction::Continue);
    assert_eq!(core.text(), "draft");
    assert_eq!(press(&mut core, KeyEvent::CtrlP), EditorAction::Continue);
    assert_eq!(core.text(), "two");
    assert_eq!(press(&mut core, KeyEvent::CtrlP), EditorAction::Continue);
    assert_eq!(core.text(), "one");
    assert_eq!(press(&mut core, KeyEvent::CtrlN), EditorAction::Continue);
    assert_eq!(core.text(), "two");
    assert_eq!(press(&mut core, KeyEvent::CtrlN), EditorAction::Continue);
    assert_eq!(core.text(), "draft");

    let mut multiline = EditorCore::new();
    submit(&mut multiline, "old");
    type_text(&mut multiline, "a\nb");
    assert_eq!(multiline.cursor(), 3);
    assert_eq!(press(&mut multiline, KeyEvent::Up), EditorAction::Continue);
    assert_eq!(multiline.text(), "a\nb");
    assert_eq!(multiline.cursor(), 1);
    assert_eq!(press(&mut multiline, KeyEvent::Up), EditorAction::Continue);
    assert_eq!(multiline.text(), "old");
    assert_eq!(press(&mut multiline, KeyEvent::Down), EditorAction::Continue);
    assert_eq!(multiline.text(), "a\nb");

    let mut normal_history = EditorCore::new();
    submit(&mut normal_history, "first");
    submit(&mut normal_history, "second");
    type_text(&mut normal_history, "current");
    press(&mut normal_history, KeyEvent::Escape);
    assert_eq!(normal_history.mode(), EditorMode::Normal);
    assert_eq!(press(&mut normal_history, KeyEvent::CtrlP), EditorAction::Continue);
    assert_eq!(normal_history.text(), "second");
    assert_eq!(normal_history.mode(), EditorMode::Normal);
    assert_eq!(press(&mut normal_history, KeyEvent::CtrlP), EditorAction::Continue);
    assert_eq!(normal_history.text(), "first");
    assert_eq!(press(&mut normal_history, KeyEvent::CtrlN), EditorAction::Continue);
    assert_eq!(normal_history.text(), "second");
    assert_eq!(press(&mut normal_history, KeyEvent::CtrlN), EditorAction::Continue);
    assert_eq!(normal_history.text(), "current");

    let mut line_motions = EditorCore::new();
    submit(&mut line_motions, "one");
    submit(&mut line_motions, "two");
    type_text(&mut line_motions, "a\nb\nc");
    press(&mut line_motions, KeyEvent::Escape);
    normal(&mut line_motions, "k");
    assert_eq!(line_motions.cursor(), 2);
    normal(&mut line_motions, "k");
    assert_eq!(line_motions.cursor(), 0);
    normal(&mut line_motions, "k");
    assert_eq!(line_motions.cursor(), 0);
    normal(&mut line_motions, "j");
    assert_eq!(line_motions.cursor(), 2);
    normal(&mut line_motions, "j");
    assert_eq!(line_motions.cursor(), 4);
    normal(&mut line_motions, "j");
    assert_eq!(line_motions.cursor(), 4);
    assert_eq!(line_motions.text(), "a\nb\nc");
    assert_eq!(press(&mut line_motions, KeyEvent::CtrlP), EditorAction::Continue);
    assert_eq!(line_motions.text(), "two");
}

#[test]
fn ctrl_c_and_ctrl_d_actions_work_in_normal_visual_and_insert() {
    let mut empty = EditorCore::new();
    assert_eq!(press(&mut empty, KeyEvent::CtrlD), EditorAction::Eof);
    let mut normal_ctrl_c = active("abc");
    normal(&mut normal_ctrl_c, "0");
    assert_eq!(press(&mut normal_ctrl_c, KeyEvent::CtrlC), EditorAction::Interrupted);
    assert_eq!(normal_ctrl_c.mode(), EditorMode::Insert);
    assert_eq!(normal_ctrl_c.text(), "");
    assert_eq!(press(&mut normal_ctrl_c, KeyEvent::CtrlC), EditorAction::Shutdown);
    let mut visual_ctrl_c = active("abc");
    normal(&mut visual_ctrl_c, "0v");
    assert_eq!(press(&mut visual_ctrl_c, KeyEvent::CtrlC), EditorAction::Interrupted);
    assert_eq!(visual_ctrl_c.mode(), EditorMode::Insert);
    assert_eq!(visual_ctrl_c.text(), "");
    assert_eq!(press(&mut visual_ctrl_c, KeyEvent::CtrlC), EditorAction::Shutdown);
    let mut insert_ctrl_c = EditorCore::new();
    type_text(&mut insert_ctrl_c, "abc");
    assert_eq!(press(&mut insert_ctrl_c, KeyEvent::CtrlC), EditorAction::Interrupted);
    assert!(insert_ctrl_c.is_empty());
    assert_eq!(press(&mut insert_ctrl_c, KeyEvent::CtrlD), EditorAction::Eof);

    let mut normal_delete = active("abc");
    normal(&mut normal_delete, "0");
    assert_eq!(press(&mut normal_delete, KeyEvent::CtrlD), EditorAction::Continue);
    assert_eq!(normal_delete.text(), "bc");
    assert_eq!(normal_delete.cursor(), 0);
    assert_eq!(normal_delete.register().text, "a");

    let mut insert_delete = EditorCore::new();
    type_text(&mut insert_delete, "abc");
    press(&mut insert_delete, KeyEvent::Home);
    assert_eq!(press(&mut insert_delete, KeyEvent::CtrlD), EditorAction::Continue);
    assert_eq!(insert_delete.text(), "bc");

    let mut visual_delete = active("abc");
    normal(&mut visual_delete, "0vl");
    assert_eq!(press(&mut visual_delete, KeyEvent::CtrlD), EditorAction::Continue);
    assert_eq!(visual_delete.text(), "c");
    assert_eq!(visual_delete.mode(), EditorMode::Normal);

    let mut empty_delete = active("x");
    normal(&mut empty_delete, "0x");
    assert_eq!(press(&mut empty_delete, KeyEvent::CtrlD), EditorAction::Eof);
}

#[test]
fn empty_buffers_counts_and_utf8_edits_remain_safe() {
    let commands = [
        "x", "X", "D", "J", "p", "P", "dd", "yy", "u", "ggG", "hjkl", "wWbBeE", "0^$",
        "rX", "2x", "999j", "999l", "5k",
    ];
    for command in commands {
        let mut core = EditorCore::new();
        press(&mut core, KeyEvent::Escape);
        for character in command.chars() {
            let _ = core.apply_key(KeyEvent::Char(character));
        }
        assert!(core.text().is_char_boundary(core.cursor()), "command {command}");
    }
    for command in ["i", "I", "a", "A", "o", "O", "s", "S", "cc", "cc", "v", "V"] {
        let mut core = EditorCore::new();
        press(&mut core, KeyEvent::Escape);
        for character in command.chars() {
            let _ = core.apply_key(KeyEvent::Char(character));
        }
        let _ = press(&mut core, KeyEvent::Escape);
        assert!(core.text().is_char_boundary(core.cursor()), "command {command}");
    }

    let mut huge = active("abc\ndef");
    normal(&mut huge, "gg");
    normal(&mut huge, "999999999j");
    assert!(huge.cursor() <= huge.text().len());
    normal(&mut huge, "999999999l");
    assert!(huge.text().is_char_boundary(huge.cursor()));
    normal(&mut huge, "999999999x");
    assert!(huge.text().is_char_boundary(huge.cursor()));
    normal(&mut huge, "u");

    let mut utf8 = active("aé🙂b");
    normal(&mut utf8, "0");
    normal(&mut utf8, "x");
    assert_eq!(utf8.text(), "é🙂b");
    assert_eq!(utf8.register().text, "a");
    normal(&mut utf8, "l");
    assert_eq!(utf8.cursor(), 2);
    normal(&mut utf8, "rz");
    assert_eq!(utf8.text(), "ézb");
    assert_eq!(utf8.cursor(), 2);
    assert!(utf8.text().is_char_boundary(utf8.cursor()));
    normal(&mut utf8, "0");
    normal(&mut utf8, "e");
    assert!(utf8.text().is_char_boundary(utf8.cursor()));
    normal(&mut utf8, "b");
    assert!(utf8.text().is_char_boundary(utf8.cursor()));
}

#[test]
fn layout_renders_visual_selection_with_reverse_video() {
    let plain = theme(false);
    let ansi = theme(true);
    let frame = layout_with_prompt(
        "abcdef",
        3,
        20,
        PromptMode::Visual,
        None,
        Some((0, 3)),
    );
    assert_eq!(frame.render(&plain), "[V]> abcdef");
    assert_eq!(
        frame.render(&ansi),
        format!(
            "{}\x1b[7mabc\x1b[27mdef",
            ansi.style(StyleRole::Prompt, "[V]> ")
        )
    );
    let multiline = layout_with_prompt(
        "ab\ncd",
        5,
        20,
        PromptMode::Visual,
        None,
        Some((0, 5)),
    );
    assert_eq!(multiline.render(&plain), "[V]> ab\r\n  cd");
    assert_eq!(
        multiline.render(&ansi),
        format!(
            "{}\x1b[7mab\x1b[27m\r\n  \x1b[7mcd\x1b[27m",
            ansi.style(StyleRole::Prompt, "[V]> ")
        )
    );
}

enum Step {
    Bytes(Vec<u8>),
    Eof,
}

struct FakeState {
    entered: usize,
    left: usize,
    output: Vec<u8>,
    input: VecDeque<Step>,
    width: usize,
}

#[derive(Clone)]
struct FakeTerminal {
    state: Rc<RefCell<FakeState>>,
}

impl FakeTerminal {
    fn new(steps: Vec<Step>, width: usize) -> (Self, Rc<RefCell<FakeState>>) {
        let state = Rc::new(RefCell::new(FakeState {
            entered: 0,
            left: 0,
            output: Vec::new(),
            input: steps.into(),
            width,
        }));
        (Self { state: state.clone() }, state)
    }
}

impl Terminal for FakeTerminal {
    fn enter(&mut self) -> io::Result<()> {
        self.state.borrow_mut().entered += 1;
        Ok(())
    }

    fn leave(&mut self) -> io::Result<()> {
        self.state.borrow_mut().left += 1;
        Ok(())
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.state.borrow_mut().output.extend_from_slice(bytes);
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn width(&mut self) -> usize {
        self.state.borrow().width
    }

    fn poll(&mut self, _timeout_ms: i32) -> io::Result<bool> {
        Ok(!self.state.borrow().input.is_empty())
    }

    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let step = self.state.borrow_mut().input.pop_front().expect("read step");
        match step {
            Step::Bytes(data) => {
                let count = data.len().min(buf.len());
                buf[..count].copy_from_slice(&data[..count]);
                if count < data.len() {
                    self.state
                        .borrow_mut()
                        .input
                        .push_front(Step::Bytes(data[count..].to_vec()));
                }
                Ok(count)
            }
            Step::Eof => Ok(0),
        }
    }
}

struct SharedBuffer {
    data: Rc<RefCell<Vec<u8>>>,
}

impl Write for SharedBuffer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.data.borrow_mut().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn run_editor(
    steps: Vec<Step>,
    theme: Theme,
) -> (ReadOutcome, Rc<RefCell<FakeState>>, Rc<RefCell<Vec<u8>>>) {
    let (terminal, state) = FakeTerminal::new(steps, 40);
    let errors = Rc::new(RefCell::new(Vec::new()));
    let writer = SharedBuffer {
        data: errors.clone(),
    };
    let mut editor = Editor::with_error_writer(terminal, theme, Box::new(writer));
    let token = CancellationToken::new();
    let outcome = editor.read_line(&token);
    (outcome, state, errors)
}

#[test]
fn editor_renders_mode_indicators_and_reverse_video_selection() {
    let plain = theme(false);
    let (outcome, state, _) = run_editor(
        vec![Step::Bytes(b"ab\x1b[27u".to_vec()), Step::Eof],
        plain,
    );
    assert_eq!(outcome, ReadOutcome::Eof);
    let output = String::from_utf8_lossy(&state.borrow().output).into_owned();
    assert!(output.contains("[I]> "));
    assert!(output.contains("[N]> "));

    let ansi = theme(true);
    let (outcome, state, _) = run_editor(
        vec![Step::Bytes(b"ab\ncd\x1bggVj".to_vec()), Step::Eof],
        ansi.clone(),
    );
    assert_eq!(outcome, ReadOutcome::Eof);
    let output = String::from_utf8_lossy(&state.borrow().output).into_owned();
    assert!(output.contains(&ansi.style(StyleRole::Prompt, "[V]> ")));
    assert!(output.contains("\x1b[7mab\x1b[27m"));
    assert!(output.contains("\x1b[7mcd\x1b[27m"));
}

#[test]
fn editor_renders_search_prompt_in_prompt_color() {
    let ansi = theme(true);
    let (outcome, state, _) =
        run_editor(vec![Step::Bytes(b"\x1b/".to_vec()), Step::Eof], ansi.clone());
    assert_eq!(outcome, ReadOutcome::Eof);
    let output = String::from_utf8_lossy(&state.borrow().output).into_owned();
    assert!(output.contains(&ansi.style(StyleRole::Prompt, "/")));
}

#[test]
fn editor_writes_search_not_found_notice_to_stderr_and_keeps_cursor() {
    let (outcome, state, errors) = run_editor(
        vec![Step::Bytes(b"abc\x1b/z\r".to_vec()), Step::Eof],
        theme(false),
    );
    assert_eq!(outcome, ReadOutcome::Eof);
    let errors = String::from_utf8_lossy(&errors.borrow()).into_owned();
    assert_eq!(errors, "Pattern not found: z\n");
    let output = String::from_utf8_lossy(&state.borrow().output).into_owned();
    assert!(output.contains("[N]> "));
}

#[test]
fn editor_persists_history_across_prompts_and_wires_ctrl_keys() {
    let (terminal, state) = FakeTerminal::new(
        vec![
            Step::Bytes(b"one\r".to_vec()),
            Step::Bytes(b"\x10\r".to_vec()),
        ],
        40,
    );
    let errors = Rc::new(RefCell::new(Vec::new()));
    let mut editor = Editor::with_error_writer(
        terminal,
        theme(false),
        Box::new(SharedBuffer {
            data: errors.clone(),
        }),
    );
    let token = CancellationToken::new();
    assert_eq!(editor.read_line(&token), ReadOutcome::Line("one".to_owned()));
    assert_eq!(editor.core().history(), ["one"]);
    assert_eq!(editor.read_line(&token), ReadOutcome::Line("one".to_owned()));
    assert_eq!(state.borrow().entered, 2);
    assert_eq!(state.borrow().left, 2);

    let (outcome, state, errors) = run_editor(
        vec![Step::Bytes(b"abc\x1b0\x03".to_vec()), Step::Eof],
        theme(false),
    );
    assert_eq!(outcome, ReadOutcome::Eof);
    assert_eq!(state.borrow().left, 1);
    let errors = String::from_utf8_lossy(&errors.borrow()).into_owned();
    assert_eq!(
        errors,
        "input cancelled (press Ctrl+C again to exit)\n"
    );

    let (outcome, state, _) = run_editor(
        vec![Step::Bytes(b"abc\x1b0\x03\x03".to_vec())],
        theme(false),
    );
    assert_eq!(outcome, ReadOutcome::Shutdown);
    assert_eq!(state.borrow().entered, 1);
    assert_eq!(state.borrow().left, 1);

    let (outcome, _, _) = run_editor(vec![Step::Bytes(b"\x1b\x04".to_vec()), Step::Eof], theme(false));
    assert_eq!(outcome, ReadOutcome::Eof);
}

#[test]
fn editor_ctrl_c_cancels_line_with_notice_and_resets_armed_state() {
    let (terminal, state) = FakeTerminal::new(
        vec![
            Step::Bytes(b"draft\x03".to_vec()),
            Step::Bytes(b"next\r".to_vec()),
        ],
        40,
    );
    let errors = Rc::new(RefCell::new(Vec::new()));
    let mut editor = Editor::with_error_writer(
        terminal,
        theme(false),
        Box::new(SharedBuffer {
            data: errors.clone(),
        }),
    );
    let token = CancellationToken::new();
    assert_eq!(editor.read_line(&token), ReadOutcome::Line("next".to_owned()));
    let errors_text = String::from_utf8_lossy(&errors.borrow()).into_owned();
    assert_eq!(
        errors_text,
        "input cancelled (press Ctrl+C again to exit)\n"
    );
    let output = String::from_utf8_lossy(&state.borrow().output).into_owned();
    assert!(output.contains("[I]> "));

    let (outcome, state, errors) = run_editor(
        vec![Step::Bytes(b"draft\x03x\x03".to_vec()), Step::Eof],
        theme(false),
    );
    assert_eq!(outcome, ReadOutcome::Eof);
    assert_eq!(state.borrow().entered, 1);
    assert_eq!(state.borrow().left, 1);
    let errors = String::from_utf8_lossy(&errors.borrow()).into_owned();
    assert_eq!(
        errors,
        "input cancelled (press Ctrl+C again to exit)\ninput cancelled (press Ctrl+C again to exit)\n"
    );

    let (terminal, state) = FakeTerminal::new(
        vec![
            Step::Bytes(b"\x03hi\r".to_vec()),
            Step::Bytes(b"\x03\x03".to_vec()),
        ],
        40,
    );
    let errors = Rc::new(RefCell::new(Vec::new()));
    let mut editor = Editor::with_error_writer(
        terminal,
        theme(false),
        Box::new(SharedBuffer {
            data: errors.clone(),
        }),
    );
    assert_eq!(editor.read_line(&token), ReadOutcome::Line("hi".to_owned()));
    assert_eq!(editor.read_line(&token), ReadOutcome::Shutdown);
    assert_eq!(state.borrow().entered, 2);
    assert_eq!(state.borrow().left, 2);
    let errors = String::from_utf8_lossy(&errors.borrow()).into_owned();
    assert_eq!(
        errors,
        "input cancelled (press Ctrl+C again to exit)\ninput cancelled (press Ctrl+C again to exit)\n"
    );
}

#[test]
fn editor_ctrl_c_notice_uses_configured_program_label() {
    let (terminal, _state) = FakeTerminal::new(
        vec![
            Step::Bytes(b"draft\x03".to_vec()),
            Step::Bytes(b"next\r".to_vec()),
        ],
        40,
    );
    let errors = Rc::new(RefCell::new(Vec::new()));
    let mut editor = Editor::with_error_writer(
        terminal,
        theme(false),
        Box::new(SharedBuffer {
            data: errors.clone(),
        }),
    )
    .with_program_label("hue-harness");
    let token = CancellationToken::new();
    assert_eq!(editor.read_line(&token), ReadOutcome::Line("next".to_owned()));
    let errors_text = String::from_utf8_lossy(&errors.borrow()).into_owned();
    assert_eq!(
        errors_text,
        "hue-harness: input cancelled (press Ctrl+C again to exit)\n"
    );
}
