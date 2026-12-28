use std::io::{self, Write};

use framework_core::CancellationToken;
use crate::input::{IdlePollResult, LineInput, ReadOutcome, drain_wake_fd};
use crate::keys::{
    BRACKETED_PASTE_OFF, BRACKETED_PASTE_ON, KITTY_POP, KITTY_PUSH, KeyDecoder, KeyEvent,
};
use crate::render::{PromptMode, reverse_video};
use crate::theme::{StyleRole, Theme};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorAction {
    Continue,
    Clear,
    Submit(String),
    Interrupted,
    Shutdown,
    Eof,
    Notice(String),
}

fn interrupt_notice(program_label: &str) -> String {
    if program_label.is_empty() {
        "input cancelled (press Ctrl+C again to exit)".to_owned()
    } else {
        format!("{program_label}: input cancelled (press Ctrl+C again to exit)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualKind {
    Char,
    Line,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchDirection {
    Forward,
    Backward,
}

impl SearchDirection {
    fn opposite(self) -> Self {
        match self {
            SearchDirection::Forward => SearchDirection::Backward,
            SearchDirection::Backward => SearchDirection::Forward,
        }
    }

    fn prompt(self) -> &'static str {
        match self {
            SearchDirection::Forward => "/",
            SearchDirection::Backward => "?",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorMode {
    Insert,
    Normal,
    Visual(VisualKind),
    Search(SearchDirection),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Register {
    pub text: String,
    pub linewise: bool,
}

impl Register {
    fn empty() -> Self {
        Self {
            text: String::new(),
            linewise: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionSpan {
    pub start: usize,
    pub end: usize,
    pub linewise: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operator {
    Delete,
    Change,
    Yank,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Pending {
    Idle { count: Option<usize> },
    Operator {
        operator: Operator,
        before: Option<usize>,
        after: Option<usize>,
    },
    G {
        operator: Option<Operator>,
        line_number: usize,
    },
    Replace { count: usize },
    ReplaceVisual,
}

impl Pending {
    fn idle() -> Self {
        Pending::Idle { count: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ModeState {
    Insert,
    Normal {
        pending: Pending,
    },
    Visual {
        kind: VisualKind,
        anchor: usize,
        pending: Pending,
    },
    Search {
        direction: SearchDirection,
        query: String,
        cursor: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Snapshot {
    text: String,
    cursor: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InsertSession {
    start: Snapshot,
    dirty: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HistoryNav {
    index: usize,
    draft: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Motion {
    Left(usize),
    Right(usize),
    Down(usize),
    Up(usize),
    WordForward { big: bool, count: usize },
    WordBackward { big: bool, count: usize },
    WordEnd { big: bool, count: usize },
    LineStart,
    FirstNonBlank,
    LineEnd,
    GotoLine(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MotionResult {
    cursor_target: usize,
    char_range: Option<(usize, usize)>,
    line_range: Option<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorCore {
    text: String,
    cursor: usize,
    state: ModeState,
    register: Register,
    undo_stack: Vec<Snapshot>,
    redo_stack: Vec<Snapshot>,
    insert_session: Option<InsertSession>,
    last_search: Option<(String, SearchDirection)>,
    history: Vec<String>,
    history_nav: Option<HistoryNav>,
    ctrl_c_armed: bool,
}

impl EditorCore {
    pub fn new() -> Self {
        Self {
            text: String::new(),
            cursor: 0,
            state: ModeState::Insert,
            register: Register::empty(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            insert_session: Some(InsertSession {
                start: Snapshot {
                    text: String::new(),
                    cursor: 0,
                },
                dirty: false,
            }),
            last_search: None,
            history: Vec::new(),
            history_nav: None,
            ctrl_c_armed: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn clear(&mut self) {
        self.reset_for_prompt();
    }

    pub fn mode(&self) -> EditorMode {
        match &self.state {
            ModeState::Insert => EditorMode::Insert,
            ModeState::Normal { .. } => EditorMode::Normal,
            ModeState::Visual { kind, .. } => EditorMode::Visual(*kind),
            ModeState::Search { direction, .. } => EditorMode::Search(*direction),
        }
    }

    pub fn prompt_mode(&self) -> PromptMode {
        match self.mode() {
            EditorMode::Insert => PromptMode::Insert,
            EditorMode::Normal | EditorMode::Search(_) => PromptMode::Normal,
            EditorMode::Visual(_) => PromptMode::Visual,
        }
    }

    pub fn register(&self) -> &Register {
        &self.register
    }

    pub fn history(&self) -> &[String] {
        &self.history
    }

    pub fn selection(&self) -> Option<SelectionSpan> {
        match &self.state {
            ModeState::Visual { kind, anchor, .. } => {
                Some(compute_selection(&self.text, *kind, *anchor, self.cursor))
            }
            _ => None,
        }
    }

    pub fn display_text(&self) -> &str {
        match &self.state {
            ModeState::Search { query, .. } => query,
            _ => &self.text,
        }
    }

    pub fn display_cursor(&self) -> usize {
        match &self.state {
            ModeState::Search { cursor, .. } => *cursor,
            _ => self.cursor,
        }
    }

    pub fn display_prompt_override(&self) -> Option<&'static str> {
        match &self.state {
            ModeState::Search { direction, .. } => Some(direction.prompt()),
            _ => None,
        }
    }

    pub fn insert_char(&mut self, character: char) {
        self.text.insert(self.cursor, character);
        self.cursor += character.len_utf8();
        self.mark_insert_dirty();
        self.history_nav = None;
    }

    pub fn insert_str(&mut self, input: &str) {
        if input.is_empty() {
            return;
        }
        self.text.insert_str(self.cursor, input);
        self.cursor += input.len();
        self.mark_insert_dirty();
        self.history_nav = None;
    }

    pub fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let previous = previous_boundary(&self.text, self.cursor);
        self.text.drain(previous..self.cursor);
        self.cursor = previous;
        self.mark_insert_dirty();
        self.history_nav = None;
    }

    pub fn delete_forward(&mut self) {
        if self.cursor >= self.text.len() {
            return;
        }
        let next = next_boundary(&self.text, self.cursor);
        self.text.drain(self.cursor..next);
        self.mark_insert_dirty();
        self.history_nav = None;
    }

    pub fn move_left(&mut self) {
        self.cursor = previous_boundary(&self.text, self.cursor);
    }

    pub fn move_right(&mut self) {
        self.cursor = next_boundary(&self.text, self.cursor);
    }

    pub fn move_home(&mut self) {
        self.cursor = line_start(&self.text, self.cursor);
    }

    pub fn move_end(&mut self) {
        self.cursor = line_end(&self.text, self.cursor);
    }

    pub fn move_up(&mut self) {
        let start = line_start(&self.text, self.cursor);
        if start == 0 {
            return;
        }
        let previous_newline = start - 1;
        let previous_start = line_start(&self.text, previous_newline);
        let column = self.text[start..self.cursor].chars().count();
        let previous_line = &self.text[previous_start..previous_newline];
        let target_column = column.min(previous_line.chars().count());
        self.cursor = previous_start + byte_for_char_column(previous_line, target_column);
    }

    pub fn move_down(&mut self) {
        let end = line_end(&self.text, self.cursor);
        if end >= self.text.len() {
            return;
        }
        let next_start = end + 1;
        let next_end = line_end(&self.text, next_start);
        let start = line_start(&self.text, self.cursor);
        let column = self.text[start..self.cursor].chars().count();
        let next_line = &self.text[next_start..next_end];
        let target_column = column.min(next_line.chars().count());
        self.cursor = next_start + byte_for_char_column(next_line, target_column);
    }

    pub fn apply_key(&mut self, key: KeyEvent) -> EditorAction {
        if key != KeyEvent::CtrlC {
            self.ctrl_c_armed = false;
        }
        if key == KeyEvent::CtrlL {
            return EditorAction::Clear;
        }
        let state = std::mem::replace(&mut self.state, ModeState::Insert);
        match state {
            ModeState::Insert => self.apply_insert_key(key),
            ModeState::Normal { pending } => self.apply_normal_key(key, pending),
            ModeState::Visual {
                kind,
                anchor,
                pending,
            } => self.apply_visual_key(key, kind, anchor, pending),
            ModeState::Search {
                direction,
                query,
                cursor,
            } => self.apply_search_key(key, direction, query, cursor),
        }
    }

    fn handle_ctrl_c(&mut self) -> EditorAction {
        let armed = self.ctrl_c_armed;
        self.reset_for_prompt();
        self.ctrl_c_armed = true;
        if armed {
            EditorAction::Shutdown
        } else {
            EditorAction::Interrupted
        }
    }

    fn reset_for_prompt(&mut self) {
        self.text.clear();
        self.cursor = 0;
        self.state = ModeState::Insert;
        self.register = Register::empty();
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.insert_session = Some(InsertSession {
            start: Snapshot {
                text: String::new(),
                cursor: 0,
            },
            dirty: false,
        });
        self.history_nav = None;
        self.ctrl_c_armed = false;
    }

    fn mark_insert_dirty(&mut self) {
        if let Some(session) = self.insert_session.as_mut() {
            session.dirty = true;
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.text.clone(),
            cursor: self.cursor,
        }
    }

    fn restore_snapshot(&mut self, snapshot: Snapshot) {
        self.text = snapshot.text;
        self.cursor = snapshot.cursor;
    }

    fn record_change(&mut self, before: Snapshot) {
        if self.text != before.text {
            self.undo_stack.push(before);
            self.redo_stack.clear();
        }
        self.history_nav = None;
    }

    fn finish_insert_session(&mut self) {
        if let Some(session) = self.insert_session.take() {
            if session.dirty && self.text != session.start.text {
                self.undo_stack.push(session.start);
                self.redo_stack.clear();
            }
        }
    }

    fn submit_or_clear(&mut self) -> EditorAction {
        if self.text.trim().is_empty() {
            self.reset_for_prompt();
            EditorAction::Continue
        } else {
            let text = std::mem::take(&mut self.text);
            self.history.push(text.clone());
            self.reset_for_prompt();
            EditorAction::Submit(text)
        }
    }

    fn on_first_logical_line(&self) -> bool {
        let cursor = self.cursor.min(self.text.len());
        self.text[..cursor].rfind('\n').is_none()
    }

    fn on_last_logical_line(&self) -> bool {
        let cursor = self.cursor.min(self.text.len());
        self.text[cursor..].find('\n').is_none()
    }

    fn history_previous(&mut self) {
        if self.history.is_empty() {
            return;
        }
        self.history_nav = match self.history_nav.take() {
            None => Some(HistoryNav {
                index: self.history.len() - 1,
                draft: self.text.clone(),
            }),
            Some(nav) => Some(HistoryNav {
                index: nav.index.saturating_sub(1),
                draft: nav.draft,
            }),
        };
        if let Some(index) = self.history_nav.as_ref().map(|nav| nav.index) {
            let text = self.history[index].clone();
            self.set_text_from_history(text);
        }
    }

    fn history_next(&mut self) {
        let Some(nav) = self.history_nav.take() else {
            return;
        };
        if nav.index + 1 < self.history.len() {
            let index = nav.index + 1;
            self.history_nav = Some(HistoryNav {
                index,
                draft: nav.draft,
            });
            let text = self.history[index].clone();
            self.set_text_from_history(text);
        } else {
            self.set_text_from_history(nav.draft);
        }
    }

    fn set_text_from_history(&mut self, text: String) {
        self.text = text;
        self.cursor = self.text.len();
        if !matches!(self.state, ModeState::Insert) {
            self.cursor = normalize_normal_cursor(&self.text, self.cursor);
        }
    }

    fn apply_insert_key(&mut self, key: KeyEvent) -> EditorAction {
        self.state = ModeState::Insert;
        match key {
            KeyEvent::Char(character) => {
                self.insert_char(character);
                EditorAction::Continue
            }
            KeyEvent::Newline => {
                self.insert_char('\n');
                EditorAction::Continue
            }
            KeyEvent::Enter => self.submit_or_clear(),
            KeyEvent::Escape => {
                self.finish_insert_session();
                self.state = ModeState::Normal {
                    pending: Pending::idle(),
                };
                EditorAction::Continue
            }
            KeyEvent::Backspace => {
                self.backspace();
                EditorAction::Continue
            }
            KeyEvent::Delete => {
                self.delete_forward();
                EditorAction::Continue
            }
            KeyEvent::Left => {
                self.move_left();
                EditorAction::Continue
            }
            KeyEvent::Right => {
                self.move_right();
                EditorAction::Continue
            }
            KeyEvent::Up => {
                if self.on_first_logical_line() {
                    self.history_previous();
                } else {
                    self.move_up();
                }
                EditorAction::Continue
            }
            KeyEvent::Down => {
                if self.on_last_logical_line() {
                    self.history_next();
                } else {
                    self.move_down();
                }
                EditorAction::Continue
            }
            KeyEvent::Home => {
                self.move_home();
                EditorAction::Continue
            }
            KeyEvent::End => {
                self.move_end();
                EditorAction::Continue
            }
            KeyEvent::CtrlC => self.handle_ctrl_c(),
            KeyEvent::CtrlD => {
                if self.text.is_empty() {
                    EditorAction::Eof
                } else {
                    self.delete_forward();
                    EditorAction::Continue
                }
            }
            KeyEvent::CtrlN => {
                self.history_next();
                EditorAction::Continue
            }
            KeyEvent::CtrlP => {
                self.history_previous();
                EditorAction::Continue
            }
            KeyEvent::CtrlR => EditorAction::Continue,
            KeyEvent::CtrlL => EditorAction::Clear,
            KeyEvent::Paste(text) => {
                self.insert_str(&text);
                EditorAction::Continue
            }
            KeyEvent::Unknown => EditorAction::Continue,
        }
    }

    fn apply_search_key(
        &mut self,
        key: KeyEvent,
        direction: SearchDirection,
        mut query: String,
        mut cursor: usize,
    ) -> EditorAction {
        cursor = clamp_char_boundary(&query, cursor);
        match key {
            KeyEvent::Char(character) => {
                if !character.is_control() {
                    query.insert(cursor, character);
                    cursor += character.len_utf8();
                }
            }
            KeyEvent::Backspace => {
                if cursor > 0 {
                    let previous = previous_boundary(&query, cursor);
                    query.drain(previous..cursor);
                    cursor = previous;
                }
            }
            KeyEvent::Delete => {
                if cursor < query.len() {
                    let next = next_boundary(&query, cursor);
                    query.drain(cursor..next);
                }
            }
            KeyEvent::Left => {
                cursor = previous_boundary(&query, cursor);
            }
            KeyEvent::Right => {
                cursor = next_boundary(&query, cursor);
            }
            KeyEvent::Home => {
                cursor = 0;
            }
            KeyEvent::End => {
                cursor = query.len();
            }
            KeyEvent::Paste(text) => {
                let normalized = text.replace('\n', " ");
                let length = normalized.len();
                query.insert_str(cursor, &normalized);
                cursor += length;
            }
            KeyEvent::Enter => {
                let resolved = if query.is_empty() {
                    self.last_search
                        .as_ref()
                        .map(|(pattern, _)| pattern.clone())
                } else {
                    Some(query)
                };
                let Some(pattern) = resolved else {
                    self.state = ModeState::Normal {
                        pending: Pending::idle(),
                    };
                    return EditorAction::Continue;
                };
                self.last_search = Some((pattern.clone(), direction));
                if let Some(position) =
                    find_match(&self.text, &pattern, self.cursor, direction)
                {
                    self.cursor = clamp_char_boundary(&self.text, position);
                    self.state = ModeState::Normal {
                        pending: Pending::idle(),
                    };
                    return EditorAction::Continue;
                }
                self.state = ModeState::Normal {
                    pending: Pending::idle(),
                };
                return EditorAction::Notice(format!("Pattern not found: {pattern}"));
            }
            KeyEvent::Escape => {
                self.state = ModeState::Normal {
                    pending: Pending::idle(),
                };
                return EditorAction::Continue;
            }
            KeyEvent::CtrlC => return self.handle_ctrl_c(),
            KeyEvent::CtrlL => {
                self.state = ModeState::Search {
                    direction,
                    query,
                    cursor,
                };
                return EditorAction::Clear;
            }
            _ => {}
        }
        self.state = ModeState::Search {
            direction,
            query,
            cursor,
        };
        EditorAction::Continue
    }

    fn apply_normal_key(&mut self, key: KeyEvent, pending: Pending) -> EditorAction {
        if key == KeyEvent::CtrlL {
            self.state = ModeState::Normal { pending };
            return EditorAction::Clear;
        }
        self.state = ModeState::Normal {
            pending: Pending::idle(),
        };
        match key {
            KeyEvent::CtrlC => return self.handle_ctrl_c(),
            KeyEvent::Enter => return self.submit_or_clear(),
            KeyEvent::Escape => {
                self.state = ModeState::Normal {
                    pending: Pending::idle(),
                };
                return EditorAction::Continue;
            }
            KeyEvent::Newline => {
                self.normal_insert_newline();
                return EditorAction::Continue;
            }
            KeyEvent::CtrlD => {
                if self.text.is_empty() {
                    return EditorAction::Eof;
                }
                self.delete_under_cursor_normal(Some(1));
                return EditorAction::Continue;
            }
            KeyEvent::CtrlP => {
                self.history_previous();
                return EditorAction::Continue;
            }
            KeyEvent::CtrlN => {
                self.history_next();
                return EditorAction::Continue;
            }
            KeyEvent::CtrlL => return EditorAction::Clear,
            _ => {}
        }
        match pending {
            Pending::Idle { count } => self.apply_normal_idle(key, count),
            Pending::Operator {
                operator,
                before,
                after,
            } => self.apply_normal_operator_key(key, operator, before, after),
            Pending::G {
                operator,
                line_number,
            } => {
                if matches!(key, KeyEvent::Char('g')) {
                    match operator {
                        Some(operator) => self.apply_operator(operator, Motion::GotoLine(line_number)),
                        None => self.execute_motion(Motion::GotoLine(line_number)),
                    }
                    return EditorAction::Continue;
                }
                self.state = ModeState::Normal {
                    pending: Pending::idle(),
                };
                EditorAction::Continue
            }
            Pending::Replace { count } => {
                if let KeyEvent::Char(character) = key {
                    self.replace_normal(character, count);
                } else {
                    self.state = ModeState::Normal {
                        pending: Pending::idle(),
                    };
                }
                EditorAction::Continue
            }
            Pending::ReplaceVisual => {
                self.state = ModeState::Normal {
                    pending: Pending::idle(),
                };
                EditorAction::Continue
            }
        }
    }

    fn apply_normal_operator_key(
        &mut self,
        key: KeyEvent,
        operator: Operator,
        before: Option<usize>,
        after: Option<usize>,
    ) -> EditorAction {
        let KeyEvent::Char(character) = key else {
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return EditorAction::Continue;
        };
        if character.is_ascii_digit() {
            if character == '0' && after.is_none() {
                self.apply_operator(operator, Motion::LineStart);
                return EditorAction::Continue;
            }
            let digit = character.to_digit(10).unwrap_or(0) as usize;
            let new_after = Some(match after {
                Some(value) => value.saturating_mul(10).saturating_add(digit),
                None => digit,
            });
            self.state = ModeState::Normal {
                pending: Pending::Operator {
                    operator,
                    before,
                    after: new_after,
                },
            };
            return EditorAction::Continue;
        }
        let effective = effective_count(before, after);
        if character == 'g' {
            self.state = ModeState::Normal {
                pending: Pending::G {
                    operator: Some(operator),
                    line_number: effective.max(1),
                },
            };
            return EditorAction::Continue;
        }
        if matches!(
            (operator, character),
            (Operator::Delete, 'd') | (Operator::Change, 'c') | (Operator::Yank, 'y')
        ) {
            let line = line_index_at(&self.text, self.cursor);
            let last = line
                .saturating_add(effective.saturating_sub(1))
                .min(line_count(&self.text).saturating_sub(1));
            let snapshot = self.snapshot();
            self.apply_linewise_operator_at(operator, line, last, snapshot);
            return EditorAction::Continue;
        }
        if character == 'G' {
            let has_count = before.is_some() || after.is_some();
            let target = if has_count {
                effective.max(1)
            } else {
                line_count(&self.text).max(1)
            };
            self.apply_operator(operator, Motion::GotoLine(target));
            return EditorAction::Continue;
        }
        if let Some(motion) = motion_for_char(character, Some(effective)) {
            self.apply_operator(operator, motion);
            return EditorAction::Continue;
        }
        self.state = ModeState::Normal {
            pending: Pending::idle(),
        };
        EditorAction::Continue
    }

    fn apply_normal_idle(&mut self, key: KeyEvent, count: Option<usize>) -> EditorAction {
        match key {
            KeyEvent::Char(character) => {
                if character.is_ascii_digit() {
                    if character == '0' && count.is_none() {
                        self.execute_motion(Motion::LineStart);
                        return EditorAction::Continue;
                    }
                    let digit = character.to_digit(10).unwrap_or(0) as usize;
                    let next = match count {
                        Some(value) => value.saturating_mul(10).saturating_add(digit),
                        None => digit,
                    };
                    self.state = ModeState::Normal {
                        pending: Pending::Idle { count: Some(next.max(1)) },
                    };
                    return EditorAction::Continue;
                }
                match character {
                    'd' => self.state = ModeState::Normal {
                        pending: Pending::Operator {
                            operator: Operator::Delete,
                            before: count,
                            after: None,
                        },
                    },
                    'c' => self.state = ModeState::Normal {
                        pending: Pending::Operator {
                            operator: Operator::Change,
                            before: count,
                            after: None,
                        },
                    },
                    'y' => self.state = ModeState::Normal {
                        pending: Pending::Operator {
                            operator: Operator::Yank,
                            before: count,
                            after: None,
                        },
                    },
                    'g' => self.state = ModeState::Normal {
                        pending: Pending::G {
                            operator: None,
                            line_number: count.unwrap_or(1).max(1),
                        },
                    },
                    'r' => self.state = ModeState::Normal {
                        pending: Pending::Replace {
                            count: count.unwrap_or(1).max(1),
                        },
                    },
                    'u' => self.undo(count.unwrap_or(1)),
                    'h' | 'j' | 'k' | 'l' | 'w' | 'W' | 'b' | 'B' | 'e' | 'E' | '^' | '$' => {
                        if let Some(motion) = motion_for_char(character, count) {
                            self.execute_motion(motion);
                        } else {
                            self.state = ModeState::Normal {
                                pending: Pending::idle(),
                            };
                        }
                    }
                    'G' => {
                        let target = count.unwrap_or_else(|| line_count(&self.text)).max(1);
                        self.execute_motion(Motion::GotoLine(target));
                    }
                    'v' => {
                        self.state = ModeState::Visual {
                            kind: VisualKind::Char,
                            anchor: self.cursor,
                            pending: Pending::idle(),
                        };
                    }
                    'V' => {
                        self.state = ModeState::Visual {
                            kind: VisualKind::Line,
                            anchor: self.cursor,
                            pending: Pending::idle(),
                        };
                    }
                    'i' => self.enter_insert(false),
                    'I' => self.enter_insert(true),
                    'a' => self.enter_append(false),
                    'A' => self.enter_append(true),
                    'o' => self.open_line(false, count),
                    'O' => self.open_line(true, count),
                    'x' => self.delete_under_cursor_normal(count),
                    'X' => self.delete_before_cursor_normal(count.unwrap_or(1).max(1)),
                    'D' => self.delete_to_line_end_normal(),
                    'C' => self.change_to_line_end_normal(),
                    's' => self.substitute_chars(count.unwrap_or(1).max(1)),
                    'S' => self.substitute_lines(count.unwrap_or(1).max(1)),
                    'J' => self.join_lines(count),
                    'p' => self.paste(false, count.unwrap_or(1).max(1)),
                    'P' => self.paste(true, count.unwrap_or(1).max(1)),
                    '/' => {
                        self.state = ModeState::Search {
                            direction: SearchDirection::Forward,
                            query: String::new(),
                            cursor: 0,
                        };
                    }
                    '?' => {
                        self.state = ModeState::Search {
                            direction: SearchDirection::Backward,
                            query: String::new(),
                            cursor: 0,
                        };
                    }
                    'n' => return self.repeat_search(false),
                    'N' => return self.repeat_search(true),
                    _ => {
                        self.state = ModeState::Normal {
                            pending: Pending::idle(),
                        };
                    }
                }
                EditorAction::Continue
            }
            KeyEvent::CtrlR => {
                self.redo(count.unwrap_or(1));
                EditorAction::Continue
            }
            KeyEvent::Left => {
                self.execute_motion(Motion::Left(count.unwrap_or(1).max(1)));
                EditorAction::Continue
            }
            KeyEvent::Right => {
                self.execute_motion(Motion::Right(count.unwrap_or(1).max(1)));
                EditorAction::Continue
            }
            KeyEvent::Up => {
                if self.on_first_logical_line() {
                    self.history_previous();
                } else {
                    self.execute_motion(Motion::Up(count.unwrap_or(1).max(1)));
                }
                EditorAction::Continue
            }
            KeyEvent::Down => {
                if self.on_last_logical_line() {
                    self.history_next();
                } else {
                    self.execute_motion(Motion::Down(count.unwrap_or(1).max(1)));
                }
                EditorAction::Continue
            }
            KeyEvent::Home => {
                self.execute_motion(Motion::LineStart);
                EditorAction::Continue
            }
            KeyEvent::End => {
                self.execute_motion(Motion::LineEnd);
                EditorAction::Continue
            }
            KeyEvent::Backspace
            | KeyEvent::Delete
            | KeyEvent::Paste(_)
            | KeyEvent::Unknown
            | KeyEvent::CtrlC
            | KeyEvent::CtrlD
            | KeyEvent::CtrlN
            | KeyEvent::CtrlP
            | KeyEvent::CtrlL
            | KeyEvent::Enter
            | KeyEvent::Escape
            | KeyEvent::Newline => {
                self.state = ModeState::Normal {
                    pending: Pending::idle(),
                };
                EditorAction::Continue
            }
        }
    }

    fn apply_visual_key(
        &mut self,
        key: KeyEvent,
        kind: VisualKind,
        anchor: usize,
        pending: Pending,
    ) -> EditorAction {
        match key {
            KeyEvent::CtrlC => {
                return self.handle_ctrl_c();
            }
            KeyEvent::Enter => {
                self.state = ModeState::Normal {
                    pending: Pending::idle(),
                };
                return self.submit_or_clear();
            }
            KeyEvent::Escape => {
                self.state = ModeState::Normal {
                    pending: Pending::idle(),
                };
                return EditorAction::Continue;
            }
            KeyEvent::Newline => {
                self.state = ModeState::Normal {
                    pending: Pending::idle(),
                };
                self.normal_insert_newline();
                return EditorAction::Continue;
            }
            KeyEvent::CtrlD => {
                if self.text.is_empty() {
                    self.state = ModeState::Normal {
                        pending: Pending::idle(),
                    };
                    return EditorAction::Eof;
                }
                let span = compute_selection(&self.text, kind, anchor, self.cursor);
                if span.start == span.end {
                    self.state = ModeState::Normal {
                        pending: Pending::idle(),
                    };
                    self.delete_under_cursor_normal(Some(1));
                } else {
                    self.delete_visual_selection(kind, anchor);
                }
                return EditorAction::Continue;
            }
            KeyEvent::CtrlP => {
                self.state = ModeState::Normal {
                    pending: Pending::idle(),
                };
                self.history_previous();
                return EditorAction::Continue;
            }
            KeyEvent::CtrlN => {
                self.state = ModeState::Normal {
                    pending: Pending::idle(),
                };
                self.history_next();
                return EditorAction::Continue;
            }
            KeyEvent::CtrlL => {
                self.state = ModeState::Visual {
                    kind,
                    anchor,
                    pending,
                };
                return EditorAction::Clear;
            }
            _ => {}
        }
        match pending {
            Pending::ReplaceVisual => {
                if let KeyEvent::Char(character) = key {
                    self.visual_replace(character, kind, anchor);
                } else {
                    self.state = ModeState::Visual {
                        kind,
                        anchor,
                        pending: Pending::idle(),
                    };
                }
                EditorAction::Continue
            }
            Pending::G {
                line_number,
                operator: _,
            } => {
                if matches!(key, KeyEvent::Char('g')) {
                    let _ = self.apply_motion_to_cursor(Motion::GotoLine(line_number));
                }
                self.state = ModeState::Visual {
                    kind,
                    anchor,
                    pending: Pending::idle(),
                };
                EditorAction::Continue
            }
            Pending::Idle { count } => self.apply_visual_idle(key, kind, anchor, count),
            _ => {
                self.state = ModeState::Visual {
                    kind,
                    anchor,
                    pending: Pending::idle(),
                };
                EditorAction::Continue
            }
        }
    }

    fn apply_visual_idle(
        &mut self,
        key: KeyEvent,
        kind: VisualKind,
        anchor: usize,
        count: Option<usize>,
    ) -> EditorAction {
        match key {
            KeyEvent::Char(character) => {
                if character.is_ascii_digit() {
                    if character == '0' && count.is_none() {
                        let _ = self.apply_motion_to_cursor(Motion::LineStart);
                        self.state = ModeState::Visual {
                            kind,
                            anchor,
                            pending: Pending::idle(),
                        };
                        return EditorAction::Continue;
                    }
                    let digit = character.to_digit(10).unwrap_or(0) as usize;
                    let next = match count {
                        Some(value) => value.saturating_mul(10).saturating_add(digit),
                        None => digit,
                    };
                    self.state = ModeState::Visual {
                        kind,
                        anchor,
                        pending: Pending::Idle {
                            count: Some(next.max(1)),
                        },
                    };
                    return EditorAction::Continue;
                }
                match character {
                    'v' | 'V' => {
                        self.state = ModeState::Normal {
                            pending: Pending::idle(),
                        };
                    }
                    'o' => {
                        let old_cursor = self.cursor;
                        self.cursor = clamp_char_boundary(&self.text, anchor);
                        self.state = ModeState::Visual {
                            kind,
                            anchor: old_cursor,
                            pending: Pending::idle(),
                        };
                    }
                    'd' | 'x' => self.delete_visual_selection(kind, anchor),
                    'c' => self.change_visual_selection(kind, anchor),
                    'y' => self.yank_visual_selection(kind, anchor),
                    'p' | 'P' => self.paste_visual_selection(kind, anchor),
                    'r' => {
                        self.state = ModeState::Visual {
                            kind,
                            anchor,
                            pending: Pending::ReplaceVisual,
                        };
                    }
                    'u' => {
                        self.undo(count.unwrap_or(1));
                    }
                    'g' => {
                        self.state = ModeState::Visual {
                            kind,
                            anchor,
                            pending: Pending::G {
                                operator: None,
                                line_number: count.unwrap_or(1).max(1),
                            },
                        };
                    }
                    'G' => {
                        let target = count.unwrap_or_else(|| line_count(&self.text)).max(1);
                        let _ = self.apply_motion_to_cursor(Motion::GotoLine(target));
                        self.state = ModeState::Visual {
                            kind,
                            anchor,
                            pending: Pending::idle(),
                        };
                    }
                    'h' | 'j' | 'k' | 'l' | 'w' | 'W' | 'b' | 'B' | 'e' | 'E' | '^' | '$'
                    | '0' => {
                        if let Some(motion) = motion_for_char(character, count) {
                            let _ = self.apply_motion_to_cursor(motion);
                        }
                        self.state = ModeState::Visual {
                            kind,
                            anchor,
                            pending: Pending::idle(),
                        };
                    }
                    _ => {
                        self.state = ModeState::Visual {
                            kind,
                            anchor,
                            pending: Pending::idle(),
                        };
                    }
                }
                EditorAction::Continue
            }
            KeyEvent::CtrlR => {
                self.redo(count.unwrap_or(1));
                EditorAction::Continue
            }
            KeyEvent::Left => {
                let _ = self.apply_motion_to_cursor(Motion::Left(count.unwrap_or(1).max(1)));
                self.state = ModeState::Visual {
                    kind,
                    anchor,
                    pending: Pending::idle(),
                };
                EditorAction::Continue
            }
            KeyEvent::Right => {
                let _ = self.apply_motion_to_cursor(Motion::Right(count.unwrap_or(1).max(1)));
                self.state = ModeState::Visual {
                    kind,
                    anchor,
                    pending: Pending::idle(),
                };
                EditorAction::Continue
            }
            KeyEvent::Up => {
                let _ = self.apply_motion_to_cursor(Motion::Up(count.unwrap_or(1).max(1)));
                self.state = ModeState::Visual {
                    kind,
                    anchor,
                    pending: Pending::idle(),
                };
                EditorAction::Continue
            }
            KeyEvent::Down => {
                let _ = self.apply_motion_to_cursor(Motion::Down(count.unwrap_or(1).max(1)));
                self.state = ModeState::Visual {
                    kind,
                    anchor,
                    pending: Pending::idle(),
                };
                EditorAction::Continue
            }
            KeyEvent::Home => {
                let _ = self.apply_motion_to_cursor(Motion::LineStart);
                self.state = ModeState::Visual {
                    kind,
                    anchor,
                    pending: Pending::idle(),
                };
                EditorAction::Continue
            }
            KeyEvent::End => {
                let _ = self.apply_motion_to_cursor(Motion::LineEnd);
                self.state = ModeState::Visual {
                    kind,
                    anchor,
                    pending: Pending::idle(),
                };
                EditorAction::Continue
            }
            _ => {
                self.state = ModeState::Visual {
                    kind,
                    anchor,
                    pending: Pending::idle(),
                };
                EditorAction::Continue
            }
        }
    }

    fn execute_motion(&mut self, motion: Motion) {
        let _ = self.apply_motion_to_cursor(motion);
        self.state = ModeState::Normal {
            pending: Pending::idle(),
        };
    }

    fn apply_motion_to_cursor(&mut self, motion: Motion) -> MotionResult {
        let result = evaluate_motion(&self.text, self.cursor, motion);
        self.cursor = clamp_motion_cursor(&self.text, result.cursor_target);
        result
    }

    fn apply_operator(&mut self, operator: Operator, motion: Motion) {
        let motion = if operator == Operator::Change {
            adjust_change_motion(&self.text, self.cursor, motion)
        } else {
            motion
        };
        let result = evaluate_motion(&self.text, self.cursor, motion);
        let before = self.snapshot();
        if let Some((first, last)) = result.line_range {
            self.apply_linewise_operator_at(operator, first, last, before);
            return;
        }
        let Some((start, end)) = result.char_range else {
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return;
        };
        let (lower, upper) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        let start = clamp_char_boundary(&self.text, lower);
        let end = clamp_char_boundary(&self.text, upper);
        if start == end {
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return;
        }
        let selected = self.text[start..end].to_string();
        match operator {
            Operator::Yank => {
                self.register = Register {
                    text: selected,
                    linewise: false,
                };
                self.state = ModeState::Normal {
                    pending: Pending::idle(),
                };
            }
            Operator::Delete => {
                self.register = Register {
                    text: selected,
                    linewise: false,
                };
                self.text.drain(start..end);
                self.cursor = normalize_normal_cursor(&self.text, start);
                self.record_change(before);
                self.state = ModeState::Normal {
                    pending: Pending::idle(),
                };
            }
            Operator::Change => {
                self.register = Register {
                    text: selected,
                    linewise: false,
                };
                self.text.drain(start..end);
                self.cursor = start;
                let dirty = self.text != before.text;
                self.insert_session = Some(InsertSession {
                    start: before,
                    dirty,
                });
                self.state = ModeState::Insert;
            }
        }
    }

    fn apply_linewise_operator_at(
        &mut self,
        operator: Operator,
        first: usize,
        last: usize,
        before: Snapshot,
    ) {
        let lines: Vec<String> = self.text.split('\n').map(str::to_string).collect();
        let last_line = lines.len().saturating_sub(1);
        let first = first.min(last_line);
        let last = last.min(last_line).max(first);
        let selected = lines[first..=last].join("\n");
        match operator {
            Operator::Yank => {
                self.register = Register {
                    text: selected,
                    linewise: true,
                };
                self.state = ModeState::Normal {
                    pending: Pending::idle(),
                };
            }
            Operator::Delete => {
                self.register = Register {
                    text: selected,
                    linewise: true,
                };
                let mut remaining = lines;
                remaining.drain(first..=last);
                self.text = if remaining.is_empty() {
                    String::new()
                } else {
                    remaining.join("\n")
                };
                let new_line_count = line_count(&self.text);
                let line = first.min(new_line_count.saturating_sub(1));
                self.cursor = first_nonblank_line_index(&self.text, line);
                self.record_change(before);
                self.state = ModeState::Normal {
                    pending: Pending::idle(),
                };
            }
            Operator::Change => {
                self.register = Register {
                    text: selected,
                    linewise: true,
                };
                let mut remaining = lines;
                remaining.splice(first..=last, [String::new()]);
                self.text = remaining.join("\n");
                self.cursor = line_start_by_index(&self.text, first);
                let dirty = self.text != before.text;
                self.insert_session = Some(InsertSession {
                    start: before,
                    dirty,
                });
                self.state = ModeState::Insert;
            }
        }
    }

    fn undo(&mut self, count: usize) {
        for _ in 0..count {
            let Some(snapshot) = self.undo_stack.pop() else {
                break;
            };
            let current = self.snapshot();
            self.redo_stack.push(current);
            self.restore_snapshot(snapshot);
        }
        self.state = ModeState::Normal {
            pending: Pending::idle(),
        };
        self.insert_session = None;
        self.history_nav = None;
    }

    fn redo(&mut self, count: usize) {
        for _ in 0..count {
            let Some(snapshot) = self.redo_stack.pop() else {
                break;
            };
            let current = self.snapshot();
            self.undo_stack.push(current);
            self.restore_snapshot(snapshot);
        }
        self.state = ModeState::Normal {
            pending: Pending::idle(),
        };
        self.insert_session = None;
        self.history_nav = None;
    }

    fn normal_insert_newline(&mut self) {
        let before = self.snapshot();
        self.text.insert(self.cursor, '\n');
        self.cursor += 1;
        self.insert_session = Some(InsertSession {
            start: before,
            dirty: true,
        });
        self.state = ModeState::Insert;
        self.history_nav = None;
    }

    fn enter_insert(&mut self, first_nonblank: bool) {
        let before = self.snapshot();
        if first_nonblank {
            let start = line_start_pos(&self.text, self.cursor);
            let end = line_end_pos(&self.text, self.cursor);
            self.cursor = first_nonblank_pos(&self.text, start, end);
        }
        self.insert_session = Some(InsertSession {
            start: before,
            dirty: false,
        });
        self.state = ModeState::Insert;
        self.history_nav = None;
    }

    fn enter_append(&mut self, end_of_line: bool) {
        let before = self.snapshot();
        if end_of_line {
            self.cursor = line_end_pos(&self.text, self.cursor);
        } else if self.cursor < self.text.len()
            && char_at(&self.text, self.cursor) != Some('\n')
        {
            self.cursor = next_boundary(&self.text, self.cursor);
        }
        self.insert_session = Some(InsertSession {
            start: before,
            dirty: false,
        });
        self.state = ModeState::Insert;
        self.history_nav = None;
    }

    fn open_line(&mut self, above: bool, count: Option<usize>) {
        let count = count.unwrap_or(1).max(1).min(10_000);
        let before = self.snapshot();
        let newlines = "\n".repeat(count);
        if above {
            let insertion = line_start_pos(&self.text, self.cursor);
            self.text.insert_str(insertion, &newlines);
            self.cursor = insertion;
        } else {
            let insertion = line_end_pos(&self.text, self.cursor);
            self.text.insert_str(insertion, &newlines);
            self.cursor = insertion + 1;
        }
        self.insert_session = Some(InsertSession {
            start: before,
            dirty: true,
        });
        self.state = ModeState::Insert;
        self.history_nav = None;
    }

    fn delete_under_cursor_normal(&mut self, count: Option<usize>) {
        let count = count.unwrap_or(1).max(1);
        let end = line_end_pos(&self.text, self.cursor);
        if self.cursor >= end {
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return;
        }
        let before = self.snapshot();
        let mut delete_end = self.cursor;
        let mut remaining = count;
        while remaining > 0 && delete_end < end {
            let next = next_boundary(&self.text, delete_end);
            if next > end {
                break;
            }
            delete_end = next;
            remaining -= 1;
        }
        if delete_end == self.cursor {
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return;
        }
        let deleted = self.text[self.cursor..delete_end].to_string();
        self.text.drain(self.cursor..delete_end);
        self.register = Register {
            text: deleted,
            linewise: false,
        };
        self.cursor = normalize_normal_cursor(&self.text, self.cursor);
        self.record_change(before);
        self.state = ModeState::Normal {
            pending: Pending::idle(),
        };
    }

    fn delete_before_cursor_normal(&mut self, count: usize) {
        let start_line = line_start_pos(&self.text, self.cursor);
        if self.cursor <= start_line {
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return;
        }
        let before = self.snapshot();
        let mut start = self.cursor;
        let mut remaining = count;
        while remaining > 0 && start > start_line {
            start = previous_boundary(&self.text, start);
            remaining -= 1;
        }
        if start == self.cursor {
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return;
        }
        let deleted = self.text[start..self.cursor].to_string();
        self.text.drain(start..self.cursor);
        self.register = Register {
            text: deleted,
            linewise: false,
        };
        self.cursor = normalize_normal_cursor(&self.text, start);
        self.record_change(before);
        self.state = ModeState::Normal {
            pending: Pending::idle(),
        };
    }

    fn delete_to_line_end_normal(&mut self) {
        let end = line_end_pos(&self.text, self.cursor);
        if self.cursor >= end {
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return;
        }
        let before = self.snapshot();
        let deleted = self.text[self.cursor..end].to_string();
        self.text.drain(self.cursor..end);
        self.register = Register {
            text: deleted,
            linewise: false,
        };
        self.cursor = normalize_normal_cursor(&self.text, self.cursor);
        self.record_change(before);
        self.state = ModeState::Normal {
            pending: Pending::idle(),
        };
    }

    fn change_to_line_end_normal(&mut self) {
        let end = line_end_pos(&self.text, self.cursor);
        let before = self.snapshot();
        if self.cursor < end {
            let deleted = self.text[self.cursor..end].to_string();
            self.text.drain(self.cursor..end);
            self.register = Register {
                text: deleted,
                linewise: false,
            };
        }
        self.cursor = self.cursor.min(self.text.len());
        let dirty = self.text != before.text;
        self.insert_session = Some(InsertSession {
            start: before,
            dirty,
        });
        self.state = ModeState::Insert;
    }

    fn substitute_chars(&mut self, count: usize) {
        let end = line_end_pos(&self.text, self.cursor);
        let before = self.snapshot();
        let mut delete_end = self.cursor;
        let mut remaining = count.max(1);
        while remaining > 0 && delete_end < end {
            let next = next_boundary(&self.text, delete_end);
            if next > end {
                break;
            }
            delete_end = next;
            remaining -= 1;
        }
        if delete_end > self.cursor {
            let deleted = self.text[self.cursor..delete_end].to_string();
            self.text.drain(self.cursor..delete_end);
            self.register = Register {
                text: deleted,
                linewise: false,
            };
        }
        let dirty = self.text != before.text;
        self.insert_session = Some(InsertSession {
            start: before,
            dirty,
        });
        self.state = ModeState::Insert;
    }

    fn substitute_lines(&mut self, count: usize) {
        let first = line_index_at(&self.text, self.cursor);
        let last = first
            .saturating_add(count.max(1).saturating_sub(1))
            .min(line_count(&self.text).saturating_sub(1));
        let before = self.snapshot();
        self.apply_linewise_operator_at(Operator::Change, first, last, before);
    }

    fn replace_normal(&mut self, character: char, count: usize) {
        let line_start = line_start_pos(&self.text, self.cursor);
        let line_end = line_end_pos(&self.text, self.cursor);
        if self.cursor >= line_end {
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return;
        }
        let content = self.text[line_start..line_end].to_string();
        let cursor_offset = self.cursor - line_start;
        let start_char = content[..cursor_offset].chars().count();
        let available = content.chars().count().saturating_sub(start_char);
        if count == 0 || available < count {
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return;
        }
        let before = self.snapshot();
        let mut new_content = String::new();
        for (index, current) in content.chars().enumerate() {
            if index >= start_char && index < start_char + count {
                new_content.push(character);
            } else {
                new_content.push(current);
            }
        }
        self.text.replace_range(line_start..line_end, &new_content);
        self.record_change(before);
        self.state = ModeState::Normal {
            pending: Pending::idle(),
        };
    }

    fn join_lines(&mut self, count: Option<usize>) {
        let join_count = count.unwrap_or(2).max(2).min(10_000);
        let lines: Vec<String> = self.text.split('\n').map(str::to_string).collect();
        let index = line_index_at(&self.text, self.cursor);
        if index + 1 >= lines.len() {
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return;
        }
        let before = self.snapshot();
        let join_end = (index + join_count).min(lines.len());
        let old_line_start = line_start_by_index(&self.text, index);
        let old_offset = self.cursor.saturating_sub(old_line_start);
        let mut joined = lines[index].clone();
        for next in &lines[index + 1..join_end] {
            let trimmed = next.trim_start();
            let ends_whitespace = joined.chars().last().is_some_and(|c| c.is_whitespace());
            if !joined.is_empty()
                && !ends_whitespace
                && !trimmed.is_empty()
                && !trimmed.starts_with(')')
            {
                joined.push(' ');
            }
            joined.push_str(trimmed);
        }
        let mut new_lines = lines;
        new_lines.splice(index..join_end, [joined.clone()]);
        self.text = new_lines.join("\n");
        let new_line_start = line_start_by_index(&self.text, index);
        let offset = old_offset.min(joined.len());
        self.cursor = normalize_normal_cursor(&self.text, new_line_start + offset);
        self.record_change(before);
        self.state = ModeState::Normal {
            pending: Pending::idle(),
        };
    }

    fn paste(&mut self, before_cursor: bool, count: usize) {
        if !self.register.linewise && self.register.text.is_empty() {
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return;
        }
        let count = count.max(1).min(10_000);
        let before = self.snapshot();
        if self.register.linewise {
            let lines: Vec<String> = self.text.split('\n').map(str::to_string).collect();
            let index = line_index_at(&self.text, self.cursor);
            let register_lines: Vec<String> =
                self.register.text.split('\n').map(str::to_string).collect();
            let mut inserted = Vec::new();
            for _ in 0..count {
                inserted.extend(register_lines.iter().cloned());
            }
            let insert_index = if before_cursor {
                index
            } else {
                (index + 1).min(lines.len())
            };
            let mut new_lines = lines;
            new_lines.splice(insert_index..insert_index, inserted);
            self.text = new_lines.join("\n");
            self.cursor = first_nonblank_line_index(&self.text, insert_index);
            self.record_change(before);
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return;
        }
        let insert_text = self.register.text.repeat(count);
        let insert_pos = if before_cursor {
            self.cursor
        } else if self.cursor < self.text.len() {
            if char_at(&self.text, self.cursor) == Some('\n') {
                self.cursor
            } else {
                next_boundary(&self.text, self.cursor)
            }
        } else {
            self.cursor
        };
        let insert_pos = clamp_char_boundary(&self.text, insert_pos);
        self.text.insert_str(insert_pos, &insert_text);
        self.cursor = if insert_text.is_empty() {
            insert_pos
        } else {
            insert_pos + previous_boundary(&insert_text, insert_text.len())
        };
        self.record_change(before);
        self.state = ModeState::Normal {
            pending: Pending::idle(),
        };
    }

    fn delete_visual_selection(&mut self, kind: VisualKind, anchor: usize) {
        if kind == VisualKind::Line {
            let first = line_index_at(&self.text, anchor)
                .min(line_index_at(&self.text, self.cursor));
            let last = line_index_at(&self.text, anchor)
                .max(line_index_at(&self.text, self.cursor));
            let before = self.snapshot();
            self.apply_linewise_operator_at(Operator::Delete, first, last, before);
            return;
        }
        let span = compute_selection(&self.text, kind, anchor, self.cursor);
        if span.start >= span.end {
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return;
        }
        let before = self.snapshot();
        let selected = self.text[span.start..span.end].to_string();
        self.text.drain(span.start..span.end);
        self.register = Register {
            text: selected,
            linewise: false,
        };
        self.cursor = normalize_normal_cursor(&self.text, span.start);
        self.record_change(before);
        self.state = ModeState::Normal {
            pending: Pending::idle(),
        };
    }

    fn change_visual_selection(&mut self, kind: VisualKind, anchor: usize) {
        if kind == VisualKind::Line {
            let first = line_index_at(&self.text, anchor)
                .min(line_index_at(&self.text, self.cursor));
            let last = line_index_at(&self.text, anchor)
                .max(line_index_at(&self.text, self.cursor));
            let before = self.snapshot();
            self.apply_linewise_operator_at(Operator::Change, first, last, before);
            return;
        }
        let span = compute_selection(&self.text, kind, anchor, self.cursor);
        let before = self.snapshot();
        if span.start < span.end {
            let selected = self.text[span.start..span.end].to_string();
            self.text.drain(span.start..span.end);
            self.register = Register {
                text: selected,
                linewise: false,
            };
        }
        self.cursor = span.start.min(self.text.len());
        let dirty = self.text != before.text;
        self.insert_session = Some(InsertSession {
            start: before,
            dirty,
        });
        self.state = ModeState::Insert;
    }

    fn yank_visual_selection(&mut self, kind: VisualKind, anchor: usize) {
        let span = compute_selection(&self.text, kind, anchor, self.cursor);
        if kind == VisualKind::Line {
            let first = line_index_at(&self.text, anchor)
                .min(line_index_at(&self.text, self.cursor));
            let last = line_index_at(&self.text, anchor)
                .max(line_index_at(&self.text, self.cursor));
            let lines: Vec<&str> = self.text.split('\n').collect();
            self.register = Register {
                text: lines[first..=last].join("\n"),
                linewise: true,
            };
            self.cursor = first_nonblank_line_index(&self.text, first);
        } else {
            self.register = Register {
                text: self.text[span.start..span.end].to_string(),
                linewise: false,
            };
            self.cursor = normalize_normal_cursor(&self.text, span.start);
        }
        self.state = ModeState::Normal {
            pending: Pending::idle(),
        };
    }

    fn replace_visual_selection(&mut self, character: char, kind: VisualKind, anchor: usize) {
        let span = compute_selection(&self.text, kind, anchor, self.cursor);
        if span.start >= span.end {
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return;
        }
        let before = self.snapshot();
        let selected = self.text[span.start..span.end].to_string();
        let mut replacement = String::with_capacity(selected.len());
        for current in selected.chars() {
            if current == '\n' {
                replacement.push('\n');
            } else {
                replacement.push(character);
            }
        }
        self.text.replace_range(span.start..span.end, &replacement);
        self.cursor = normalize_normal_cursor(&self.text, span.start);
        self.record_change(before);
        self.state = ModeState::Normal {
            pending: Pending::idle(),
        };
    }

    fn paste_visual_selection(&mut self, kind: VisualKind, anchor: usize) {
        if !self.register.linewise && self.register.text.is_empty() {
            self.state = ModeState::Visual {
                kind,
                anchor,
                pending: Pending::idle(),
            };
            return;
        }
        let span = compute_selection(&self.text, kind, anchor, self.cursor);
        let before = self.snapshot();
        let paste_text = self.register.text.clone();
        let old_selected;
        let old_linewise;
        if kind == VisualKind::Line {
            let first = line_index_at(&self.text, anchor)
                .min(line_index_at(&self.text, self.cursor));
            let last = line_index_at(&self.text, anchor)
                .max(line_index_at(&self.text, self.cursor));
            let lines: Vec<String> = self.text.split('\n').map(str::to_string).collect();
            old_selected = lines[first..=last].join("\n");
            old_linewise = true;
            let mut new_lines = lines;
            let inserted: Vec<String> = paste_text.split('\n').map(str::to_string).collect();
            new_lines.splice(first..=last, inserted);
            self.text = new_lines.join("\n");
            self.cursor = first_nonblank_line_index(&self.text, first);
        } else {
            old_selected = self.text[span.start..span.end].to_string();
            old_linewise = false;
            self.text.replace_range(span.start..span.end, &paste_text);
            self.cursor = normalize_normal_cursor(&self.text, span.start);
        }
        self.register = Register {
            text: old_selected,
            linewise: old_linewise,
        };
        self.record_change(before);
        self.state = ModeState::Normal {
            pending: Pending::idle(),
        };
    }

    fn visual_replace(&mut self, character: char, kind: VisualKind, anchor: usize) {
        self.replace_visual_selection(character, kind, anchor);
    }

    fn repeat_search(&mut self, reverse: bool) -> EditorAction {
        let Some((pattern, direction)) = self.last_search.clone() else {
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return EditorAction::Continue;
        };
        let direction = if reverse {
            direction.opposite()
        } else {
            direction
        };
        if let Some(position) = find_match(&self.text, &pattern, self.cursor, direction) {
            self.cursor = clamp_char_boundary(&self.text, position);
            self.state = ModeState::Normal {
                pending: Pending::idle(),
            };
            return EditorAction::Continue;
        }
        self.state = ModeState::Normal {
            pending: Pending::idle(),
        };
        EditorAction::Notice(format!("Pattern not found: {pattern}"))
    }
}

impl Default for EditorCore {
    fn default() -> Self {
        Self::new()
    }
}

fn effective_count(before: Option<usize>, after: Option<usize>) -> usize {
    before
        .unwrap_or(1)
        .saturating_mul(after.unwrap_or(1))
        .max(1)
}

fn motion_for_char(character: char, count: Option<usize>) -> Option<Motion> {
    let count = count.unwrap_or(1).max(1);
    match character {
        'h' => Some(Motion::Left(count)),
        'l' => Some(Motion::Right(count)),
        'j' => Some(Motion::Down(count)),
        'k' => Some(Motion::Up(count)),
        'w' => Some(Motion::WordForward {
            big: false,
            count,
        }),
        'W' => Some(Motion::WordForward { big: true, count }),
        'b' => Some(Motion::WordBackward {
            big: false,
            count,
        }),
        'B' => Some(Motion::WordBackward { big: true, count }),
        'e' => Some(Motion::WordEnd {
            big: false,
            count,
        }),
        'E' => Some(Motion::WordEnd { big: true, count }),
        '0' => Some(Motion::LineStart),
        '^' => Some(Motion::FirstNonBlank),
        '$' => Some(Motion::LineEnd),
        _ => None,
    }
}

fn adjust_change_motion(text: &str, cursor: usize, motion: Motion) -> Motion {
    match motion {
        Motion::WordForward { big, count } => {
            let is_whitespace = char_at(text, cursor).is_none_or(|c| char_class(c, big) == 0);
            if is_whitespace {
                motion
            } else {
                Motion::WordEnd { big, count }
            }
        }
        other => other,
    }
}

fn evaluate_motion(text: &str, cursor: usize, motion: Motion) -> MotionResult {
    let cursor = clamp_char_boundary(text, cursor);
    match motion {
        Motion::Left(count) => left_motion(text, cursor, count.max(1)),
        Motion::Right(count) => right_motion(text, cursor, count.max(1)),
        Motion::Down(count) => vertical_motion(text, cursor, 1, count.max(1)),
        Motion::Up(count) => vertical_motion(text, cursor, -1, count.max(1)),
        Motion::WordForward { big, count } => {
            let raw = word_forward_raw(text, cursor, big, count.max(1));
            let mut end = raw;
            if end > cursor {
                let line_start = line_start_pos(text, end);
                if end == line_start && end > 0 {
                    end = line_start - 1;
                }
            }
            MotionResult {
                cursor_target: raw,
                char_range: Some((cursor, end.max(cursor))),
                line_range: None,
            }
        }
        Motion::WordBackward { big, count } => {
            let raw = word_backward_raw(text, cursor, big, count.max(1));
            MotionResult {
                cursor_target: raw,
                char_range: Some((raw.min(cursor), cursor)),
                line_range: None,
            }
        }
        Motion::WordEnd { big, count } => {
            let raw = word_end_raw(text, cursor, big, count.max(1));
            let range = if raw >= cursor {
                Some((cursor, next_boundary(text, raw)))
            } else {
                Some((raw, cursor))
            };
            MotionResult {
                cursor_target: raw,
                char_range: range,
                line_range: None,
            }
        }
        Motion::LineStart => {
            let start = line_start_pos(text, cursor);
            MotionResult {
                cursor_target: start,
                char_range: Some((start, cursor)),
                line_range: None,
            }
        }
        Motion::FirstNonBlank => {
            let start = line_start_pos(text, cursor);
            let end = line_end_pos(text, cursor);
            let target = first_nonblank_pos(text, start, end);
            let range = if target >= cursor {
                (cursor, target)
            } else {
                (target, cursor)
            };
            MotionResult {
                cursor_target: target,
                char_range: Some(range),
                line_range: None,
            }
        }
        Motion::LineEnd => {
            let start = line_start_pos(text, cursor);
            let end = line_end_pos(text, cursor);
            let target = if end > start {
                previous_boundary(text, end)
            } else {
                start
            };
            let range = if cursor < end {
                (cursor, end)
            } else {
                (cursor, cursor)
            };
            MotionResult {
                cursor_target: target,
                char_range: Some(range),
                line_range: None,
            }
        }
        Motion::GotoLine(line_number) => {
            let ranges = line_ranges(text);
            let current_line = line_index_at(text, cursor);
            let target_line = line_number
                .saturating_sub(1)
                .min(ranges.len().saturating_sub(1));
            let (start, end) = ranges[target_line];
            let target = first_nonblank_pos(text, start, end);
            MotionResult {
                cursor_target: target,
                char_range: None,
                line_range: Some((
                    current_line.min(target_line),
                    current_line.max(target_line),
                )),
            }
        }
    }
}

fn left_motion(text: &str, cursor: usize, count: usize) -> MotionResult {
    let start = line_start_pos(text, cursor);
    let mut target = cursor;
    let mut remaining = count;
    while remaining > 0 && target > start {
        target = previous_boundary(text, target);
        remaining -= 1;
    }
    MotionResult {
        cursor_target: target,
        char_range: Some((target, cursor)),
        line_range: None,
    }
}

fn right_motion(text: &str, cursor: usize, count: usize) -> MotionResult {
    let start = line_start_pos(text, cursor);
    let end = line_end_pos(text, cursor);
    let mut target = cursor;
    let mut remaining = count;
    while remaining > 0 && target < end {
        target = next_boundary(text, target);
        remaining -= 1;
    }
    let char_range = if target >= cursor {
        (cursor, target)
    } else {
        (target, cursor)
    };
    let cursor_target = if end > start && target >= end {
        previous_boundary(text, end)
    } else {
        target
    };
    MotionResult {
        cursor_target,
        char_range: Some(char_range),
        line_range: None,
    }
}

fn vertical_motion(text: &str, cursor: usize, direction: i32, count: usize) -> MotionResult {
    let ranges = line_ranges(text);
    let current_line = line_index_at(text, cursor);
    let target_line = if direction > 0 {
        current_line.saturating_add(count).min(ranges.len() - 1)
    } else {
        current_line.saturating_sub(count)
    };
    let (current_start, current_end) = ranges[current_line];
    let cursor_clamped = cursor.min(current_end);
    let column = if cursor_clamped >= current_start {
        text[current_start..cursor_clamped].chars().count()
    } else {
        0
    };
    let (target_start, target_end) = ranges[target_line];
    let target_content = &text[target_start..target_end];
    let max_column = if target_content.is_empty() {
        0
    } else {
        target_content.chars().count() - 1
    };
    let target_column = column.min(max_column);
    let target = target_start + byte_for_char_column(target_content, target_column);
    MotionResult {
        cursor_target: target,
        char_range: None,
        line_range: Some((
            current_line.min(target_line),
            current_line.max(target_line),
        )),
    }
}

fn char_class(character: char, big: bool) -> u8 {
    if character.is_whitespace() {
        0
    } else if big || character.is_alphanumeric() || character == '_' {
        1
    } else {
        2
    }
}

fn char_at(text: &str, position: usize) -> Option<char> {
    text.get(position..).and_then(|slice| slice.chars().next())
}

fn next_boundary_opt(text: &str, position: usize) -> Option<usize> {
    let character = char_at(text, position)?;
    Some(position + character.len_utf8())
}

fn prev_boundary_opt(text: &str, position: usize) -> Option<usize> {
    if position == 0 {
        None
    } else {
        text[..position]
            .char_indices()
            .next_back()
            .map(|(index, _)| index)
    }
}

fn word_forward_raw(text: &str, mut position: usize, big: bool, count: usize) -> usize {
    let length = text.len();
    for _ in 0..count {
        if position >= length {
            break;
        }
        let Some(character) = char_at(text, position) else {
            break;
        };
        let class = char_class(character, big);
        let start = position;
        if class == 0 {
            while position < length
                && char_at(text, position).is_some_and(|c| char_class(c, big) == 0)
            {
                position = next_boundary(text, position);
            }
        } else {
            while position < length
                && char_at(text, position).is_some_and(|c| char_class(c, big) == class)
            {
                position = next_boundary(text, position);
            }
            while position < length
                && char_at(text, position).is_some_and(|c| char_class(c, big) == 0)
            {
                position = next_boundary(text, position);
            }
        }
        if position == start {
            break;
        }
    }
    position
}

fn word_backward_raw(text: &str, mut position: usize, big: bool, count: usize) -> usize {
    for _ in 0..count {
        if position == 0 {
            break;
        }
        let mut current = previous_boundary(text, position);
        let Some(mut character) = char_at(text, current) else {
            break;
        };
        if char_class(character, big) == 0 {
            loop {
                let Some(previous) = prev_boundary_opt(text, current) else {
                    break;
                };
                current = previous;
                character = char_at(text, current).unwrap_or('\0');
                if char_class(character, big) != 0 {
                    break;
                }
            }
            if char_class(character, big) == 0 {
                position = 0;
                break;
            }
        }
        let class = char_class(character, big);
        loop {
            let Some(previous) = prev_boundary_opt(text, current) else {
                break;
            };
            let previous_character = char_at(text, previous).unwrap_or('\0');
            if char_class(previous_character, big) == class {
                current = previous;
            } else {
                break;
            }
        }
        if current == position {
            break;
        }
        position = current;
    }
    position
}

fn word_end_raw(text: &str, position: usize, big: bool, count: usize) -> usize {
    let length = text.len();
    if length == 0 {
        return 0;
    }
    let mut current = position;
    for _ in 0..count {
        let mut start = if current < length {
            next_boundary(text, current)
        } else {
            length
        };
        if start >= length {
            current = previous_boundary(text, length);
            break;
        }
        while start < length && char_class(char_at(text, start).unwrap_or('\0'), big) == 0 {
            start = next_boundary(text, start);
        }
        if start >= length {
            current = previous_boundary(text, length);
            break;
        }
        let class = char_class(char_at(text, start).unwrap_or('\0'), big);
        let mut end = start;
        loop {
            let Some(next) = next_boundary_opt(text, end) else {
                break;
            };
            if next < length && char_class(char_at(text, next).unwrap_or('\0'), big) == class {
                end = next;
            } else {
                break;
            }
        }
        current = end;
    }
    current
}

fn find_match(
    text: &str,
    pattern: &str,
    cursor: usize,
    direction: SearchDirection,
) -> Option<usize> {
    if pattern.is_empty() {
        return None;
    }
    let cursor = cursor.min(text.len());
    match direction {
        SearchDirection::Forward => {
            let start = next_boundary(text, cursor);
            if start < text.len() {
                if let Some(offset) = text[start..].find(pattern) {
                    return Some(start + offset);
                }
            }
            text.find(pattern)
        }
        SearchDirection::Backward => {
            if cursor > 0 {
                if let Some(position) = text[..cursor].rfind(pattern) {
                    return Some(position);
                }
            }
            text.rfind(pattern)
        }
    }
}

fn compute_selection(
    text: &str,
    kind: VisualKind,
    anchor: usize,
    cursor: usize,
) -> SelectionSpan {
    let anchor = clamp_char_boundary(text, anchor);
    let cursor = clamp_char_boundary(text, cursor);
    match kind {
        VisualKind::Char => {
            let low = anchor.min(cursor);
            let high = anchor.max(cursor);
            let end = if high >= text.len() {
                text.len()
            } else {
                next_boundary(text, high)
            };
            SelectionSpan {
                start: low,
                end,
                linewise: false,
            }
        }
        VisualKind::Line => {
            let anchor_line = line_index_at(text, anchor);
            let cursor_line = line_index_at(text, cursor);
            let first = anchor_line.min(cursor_line);
            let last = anchor_line.max(cursor_line);
            let ranges = line_ranges(text);
            SelectionSpan {
                start: ranges[first].0,
                end: ranges[last].1,
                linewise: true,
            }
        }
    }
}

fn line_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut start = 0usize;
    for line in text.split('\n') {
        let end = start + line.len();
        ranges.push((start, end));
        start = end + 1;
    }
    ranges
}

fn line_count(text: &str) -> usize {
    text.split('\n').count()
}

fn line_index_at(text: &str, position: usize) -> usize {
    let position = position.min(text.len());
    text[..position]
        .bytes()
        .filter(|byte| *byte == b'\n')
        .count()
}

fn line_start_pos(text: &str, position: usize) -> usize {
    line_start(text, position.min(text.len()))
}

fn line_end_pos(text: &str, position: usize) -> usize {
    line_end(text, position.min(text.len()))
}

fn line_start_by_index(text: &str, index: usize) -> usize {
    let ranges = line_ranges(text);
    ranges
        .get(index)
        .map(|(start, _)| *start)
        .unwrap_or(text.len())
}

fn first_nonblank_pos(text: &str, start: usize, end: usize) -> usize {
    let content = &text[start..end];
    if content.is_empty() {
        return start;
    }
    for (offset, character) in content.char_indices() {
        if character != ' ' && character != '\t' {
            return start + offset;
        }
    }
    start + previous_boundary(content, content.len())
}

fn first_nonblank_line_index(text: &str, index: usize) -> usize {
    let ranges = line_ranges(text);
    let Some((start, end)) = ranges.get(index).copied() else {
        return text.len();
    };
    first_nonblank_pos(text, start, end)
}

fn clamp_motion_cursor(text: &str, target: usize) -> usize {
    let target = clamp_char_boundary(text, target);
    if target >= text.len() {
        if text.is_empty() {
            0
        } else if text.ends_with('\n') {
            text.len()
        } else {
            previous_boundary(text, text.len())
        }
    } else {
        target
    }
}

fn normalize_normal_cursor(text: &str, cursor: usize) -> usize {
    let cursor = clamp_char_boundary(text, cursor);
    if text.is_empty() {
        return 0;
    }
    if cursor >= text.len() {
        if text.ends_with('\n') {
            return text.len();
        }
        return previous_boundary(text, text.len());
    }
    if text.as_bytes()[cursor] == b'\n' {
        let line_start = line_start_pos(text, cursor);
        if cursor > line_start {
            return previous_boundary(text, cursor);
        }
    }
    cursor
}

fn previous_boundary(text: &str, cursor: usize) -> usize {
    text[..cursor]
        .char_indices()
        .next_back()
        .map(|(index, _)| index)
        .unwrap_or(0)
}

fn next_boundary(text: &str, cursor: usize) -> usize {
    text[cursor..]
        .chars()
        .next()
        .map(|character| cursor + character.len_utf8())
        .unwrap_or(cursor)
}

fn line_start(text: &str, cursor: usize) -> usize {
    text[..cursor]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0)
}

fn line_end(text: &str, cursor: usize) -> usize {
    text[cursor..]
        .find('\n')
        .map(|index| cursor + index)
        .unwrap_or(text.len())
}

fn byte_for_char_column(line: &str, column: usize) -> usize {
    line.char_indices()
        .nth(column)
        .map(|(index, _)| index)
        .unwrap_or(line.len())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub continuation: bool,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub prompt: String,
    pub rows: Vec<Row>,
    pub cursor_row: usize,
    pub cursor_col: usize,
    pub row_selection: Vec<Option<(usize, usize)>>,
}

pub fn layout(text: &str, cursor: usize, width: usize, mode: PromptMode) -> Frame {
    layout_with_prompt(text, cursor, width, mode, None, None)
}

pub fn layout_with_prompt(
    text: &str,
    cursor: usize,
    width: usize,
    mode: PromptMode,
    prompt_override: Option<&str>,
    selection: Option<(usize, usize)>,
) -> Frame {
    let width = if width == 0 { 80 } else { width };
    let prompt = prompt_override
        .map(str::to_owned)
        .unwrap_or_else(|| mode.prompt_prefix());
    let prompt_width = prompt.chars().count();
    let cursor = clamp_char_boundary(text, cursor);
    let mut rows: Vec<Row> = Vec::new();
    let mut row_selection: Vec<Option<(usize, usize)>> = Vec::new();
    let mut cursor_row = 0usize;
    let mut cursor_col = prompt_width;
    let mut line_start_offset = 0usize;
    for line in text.split('\n') {
        let line_end_offset = line_start_offset + line.len();
        let cursor_char = if cursor >= line_start_offset && cursor <= line_end_offset {
            Some(line[..cursor - line_start_offset].chars().count())
        } else {
            None
        };
        let selection_chars = selection.and_then(|(selection_start, selection_end)| {
            let a = selection_start.max(line_start_offset).min(line_end_offset);
            let b = selection_end.min(line_end_offset).max(line_start_offset);
            if a < b {
                let start_char = text[line_start_offset..a].chars().count();
                let end_char = text[line_start_offset..b].chars().count();
                Some((start_char, end_char))
            } else {
                None
            }
        });
        let line_chars: Vec<char> = line.chars().collect();
        let line_len = line_chars.len();
        let mut chunks: Vec<(usize, String, bool, usize)> = Vec::new();
        if line_len == 0 {
            let continuation = !rows.is_empty();
            let prefix_width = if continuation { 2 } else { prompt_width };
            chunks.push((0, String::new(), continuation, prefix_width));
        } else {
            let mut position = 0usize;
            loop {
                let continuation = !rows.is_empty() || !chunks.is_empty();
                let prefix_width = if continuation { 2 } else { prompt_width };
                let available = width.saturating_sub(prefix_width).max(1);
                let end = (position + available).min(line_len);
                chunks.push((
                    position,
                    line_chars[position..end].iter().collect(),
                    continuation,
                    prefix_width,
                ));
                if end == line_len {
                    if end - position == available {
                        chunks.push((line_len, String::new(), true, 2));
                    }
                    break;
                }
                position = end;
            }
        }
        for (start_char, chunk_text, continuation, prefix_width) in chunks {
            let row_index = rows.len();
            let chunk_len = chunk_text.chars().count();
            let end_char = start_char + chunk_len;
            let selected = selection_chars.and_then(|(selection_start, selection_end)| {
                let a = selection_start.max(start_char);
                let b = selection_end.min(end_char);
                if a < b {
                    Some((a - start_char, b - start_char))
                } else {
                    None
                }
            });
            rows.push(Row {
                continuation,
                text: chunk_text,
            });
            row_selection.push(selected);
            if let Some(cursor_char) = cursor_char {
                if cursor_char >= start_char && cursor_char <= end_char {
                    cursor_row = row_index;
                    cursor_col = prefix_width + (cursor_char - start_char);
                }
            }
        }
        line_start_offset = line_end_offset + 1;
    }
    Frame {
        prompt,
        rows,
        cursor_row,
        cursor_col,
        row_selection,
    }
}

fn clamp_char_boundary(text: &str, mut cursor: usize) -> usize {
    if cursor > text.len() {
        cursor = text.len();
    }
    while cursor > 0 && !text.is_char_boundary(cursor) {
        cursor -= 1;
    }
    cursor
}

impl Frame {
    pub fn render(&self, theme: &Theme) -> String {
        let mut output = String::new();
        for (index, row) in self.rows.iter().enumerate() {
            if index > 0 {
                output.push_str("\r\n");
            }
            if row.continuation {
                output.push_str("  ");
            } else {
                output.push_str(&theme.style(StyleRole::Prompt, &self.prompt));
            }
            let selected = self
                .row_selection
                .get(index)
                .and_then(|selection| *selection);
            if let Some((start_char, end_char)) = selected {
                let start_byte = byte_for_char_column(&row.text, start_char);
                let end_byte = byte_for_char_column(&row.text, end_char);
                if start_byte < end_byte {
                    output.push_str(&row.text[..start_byte]);
                    output.push_str(&reverse_video(theme, &row.text[start_byte..end_byte]));
                    output.push_str(&row.text[end_byte..]);
                } else {
                    output.push_str(&row.text);
                }
            } else {
                output.push_str(&row.text);
            }
        }
        output
    }

    pub fn end_col(&self) -> usize {
        match self.rows.last() {
            Some(row) => {
                let prefix = if row.continuation {
                    2
                } else {
                    self.prompt.chars().count()
                };
                prefix + row.text.chars().count()
            }
            None => 0,
        }
    }
}

pub fn redraw_sequence(previous_cursor_row: Option<usize>, frame: &Frame, theme: &Theme) -> String {
    let mut output = String::new();
    if let Some(row) = previous_cursor_row {
        output.push('\r');
        if row > 0 {
            output.push_str(&format!("\x1b[{row}A"));
        }
        output.push_str("\x1b[J");
    }
    output.push_str(&frame.render(theme));
    let last_row = frame.rows.len().saturating_sub(1);
    if last_row > frame.cursor_row {
        output.push_str(&format!("\x1b[{}A", last_row - frame.cursor_row));
    }
    output.push('\r');
    if frame.cursor_col > 0 {
        output.push_str(&format!("\x1b[{}C", frame.cursor_col));
    }
    output
}

pub fn finish_sequence(previous_cursor_row: usize, frame: &Frame) -> String {
    let mut output = String::new();
    let last_row = frame.rows.len().saturating_sub(1);
    if last_row > previous_cursor_row {
        output.push_str(&format!("\x1b[{}B", last_row - previous_cursor_row));
    } else if previous_cursor_row > last_row {
        output.push_str(&format!("\x1b[{}A", previous_cursor_row - last_row));
    }
    output.push('\r');
    let end_col = frame.end_col();
    if end_col > 0 {
        output.push_str(&format!("\x1b[{end_col}C"));
    }
    output.push_str("\r\n");
    output
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollReadiness {
    Input,
    Wake,
    Timeout,
}

pub trait Terminal {
    fn enter(&mut self) -> io::Result<()>;
    fn leave(&mut self) -> io::Result<()>;
    fn write(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn flush(&mut self) -> io::Result<()>;
    fn width(&mut self) -> usize;
    fn poll(&mut self, timeout_ms: i32) -> io::Result<bool>;
    fn poll_readiness(
        &mut self,
        timeout_ms: i32,
        wake_fd: Option<libc::c_int>,
    ) -> io::Result<PollReadiness> {
        let _ = wake_fd;
        Ok(if self.poll(timeout_ms)? {
            PollReadiness::Input
        } else {
            PollReadiness::Timeout
        })
    }
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize>;
}

static SAVED_TERMINAL: std::sync::Mutex<Option<(libc::c_int, libc::termios)>> =
    std::sync::Mutex::new(None);

pub fn restore_terminal_state() {
    let entry = SAVED_TERMINAL
        .lock()
        .ok()
        .and_then(|mut saved| saved.take());
    if let Some((fd, original)) = entry {
        unsafe {
            let _ = libc::write(
                libc::STDOUT_FILENO,
                BRACKETED_PASTE_OFF.as_ptr().cast(),
                BRACKETED_PASTE_OFF.len(),
            );
            let _ = libc::write(
                libc::STDOUT_FILENO,
                KITTY_POP.as_ptr().cast(),
                KITTY_POP.len(),
            );
            let _ = libc::tcsetattr(fd, libc::TCSAFLUSH, &original);
        }
    }
}

pub struct RawMode {
    fd: libc::c_int,
    original: Option<libc::termios>,
}

impl RawMode {
    pub fn enter(fd: libc::c_int) -> io::Result<Self> {
        let mut original = unsafe { std::mem::zeroed::<libc::termios>() };
        if unsafe { libc::tcgetattr(fd, &mut original) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut raw = original;
        raw.c_iflag &= !(libc::BRKINT | libc::ICRNL | libc::INPCK | libc::ISTRIP | libc::IXON);
        raw.c_oflag &= !libc::OPOST;
        raw.c_cflag |= libc::CS8;
        raw.c_lflag &= !(libc::ECHO | libc::ICANON | libc::IEXTEN | libc::ISIG);
        raw.c_cc[libc::VMIN] = 1;
        raw.c_cc[libc::VTIME] = 0;
        if unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &raw) } != 0 {
            return Err(io::Error::last_os_error());
        }
        if let Ok(mut saved) = SAVED_TERMINAL.lock() {
            *saved = Some((fd, original));
        }
        Ok(Self {
            fd,
            original: Some(original),
        })
    }

    fn restore(&mut self) -> io::Result<()> {
        let Some(original) = self.original.take() else {
            return Ok(());
        };
        if unsafe { libc::tcsetattr(self.fd, libc::TCSAFLUSH, &original) } != 0 {
            return Err(io::Error::last_os_error());
        }
        if let Ok(mut saved) = SAVED_TERMINAL.lock() {
            if saved.is_some_and(|(saved_fd, _)| saved_fd == self.fd) {
                *saved = None;
            }
        }
        Ok(())
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

pub fn write_protocol_enter<W: Write>(writer: &mut W) -> io::Result<()> {
    writer.write_all(KITTY_PUSH)?;
    writer.write_all(BRACKETED_PASTE_ON)?;
    writer.flush()
}

pub fn write_protocol_leave<W: Write>(writer: &mut W) -> io::Result<()> {
    writer.write_all(BRACKETED_PASTE_OFF)?;
    writer.write_all(KITTY_POP)?;
    writer.flush()
}

pub struct Tty<W: Write> {
    fd: libc::c_int,
    writer: W,
    raw: Option<RawMode>,
    entered: bool,
}

impl<W: Write> Tty<W> {
    pub fn new(fd: libc::c_int, writer: W) -> Self {
        Self {
            fd,
            writer,
            raw: None,
            entered: false,
        }
    }

    pub fn writer_mut(&mut self) -> &mut W {
        &mut self.writer
    }
}

impl<W: Write> Terminal for Tty<W> {
    fn enter(&mut self) -> io::Result<()> {
        if self.entered {
            return Ok(());
        }
        let raw = RawMode::enter(self.fd)?;
        self.raw = Some(raw);
        if let Err(error) = write_protocol_enter(&mut self.writer) {
            self.raw = None;
            return Err(error);
        }
        self.entered = true;
        Ok(())
    }

    fn leave(&mut self) -> io::Result<()> {
        let mut result = Ok(());
        if self.entered {
            self.entered = false;
            if let Err(error) = write_protocol_leave(&mut self.writer) {
                result = Err(error);
            }
        }
        if let Some(mut raw) = self.raw.take() {
            if let Err(error) = raw.restore() {
                if result.is_ok() {
                    result = Err(error);
                }
            }
        }
        result
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.writer.write_all(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }

    fn width(&mut self) -> usize {
        let mut size = unsafe { std::mem::zeroed::<libc::winsize>() };
        let result = unsafe { libc::ioctl(self.fd, libc::TIOCGWINSZ, &mut size) };
        if result == 0 && size.ws_col > 0 {
            usize::from(size.ws_col)
        } else {
            80
        }
    }

    fn poll(&mut self, timeout_ms: i32) -> io::Result<bool> {
        loop {
            let mut descriptor = libc::pollfd {
                fd: self.fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut descriptor, 1, timeout_ms) };
            if ready < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            return Ok(ready > 0);
        }
    }

    fn poll_readiness(
        &mut self,
        timeout_ms: i32,
        wake_fd: Option<libc::c_int>,
    ) -> io::Result<PollReadiness> {
        loop {
            let mut descriptors = [
                libc::pollfd {
                    fd: self.fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: wake_fd.unwrap_or(-1),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let count = if wake_fd.is_some() { 2 } else { 1 };
            let ready = unsafe { libc::poll(descriptors.as_mut_ptr(), count, timeout_ms) };
            if ready < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            if ready == 0 {
                return Ok(PollReadiness::Timeout);
            }
            if descriptors[0].revents != 0 {
                return Ok(PollReadiness::Input);
            }
            return Ok(PollReadiness::Wake);
        }
    }

    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let read = unsafe { libc::read(self.fd, buf.as_mut_ptr().cast(), buf.len()) };
            if read < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            return Ok(usize::try_from(read).unwrap_or(0));
        }
    }
}

impl<W: Write> Drop for Tty<W> {
    fn drop(&mut self) {
        let _ = self.leave();
    }
}

enum LoopExit {
    Submit(String),
    Eof,
    Shutdown,
    ExternalMessage(Box<framework::SyntheticEvent>),
}

pub struct Editor<T: Terminal> {
    terminal: T,
    theme: Theme,
    core: EditorCore,
    decoder: KeyDecoder,
    error_writer: Box<dyn Write>,
    interrupt_notice: String,
    last_cursor_row: Option<usize>,
    last_frame: Option<Frame>,
    interrupted: bool,
}

impl<T: Terminal> Editor<T> {
    pub fn new(terminal: T, theme: Theme) -> Self {
        Self::with_error_writer(terminal, theme, Box::new(io::stderr()))
    }

    pub fn with_error_writer(
        terminal: T,
        theme: Theme,
        error_writer: Box<dyn Write>,
    ) -> Self {
        Self {
            terminal,
            theme,
            core: EditorCore::new(),
            decoder: KeyDecoder::new(),
            error_writer,
            interrupt_notice: interrupt_notice(""),
            last_cursor_row: None,
            last_frame: None,
            interrupted: false,
        }
    }

    pub fn with_program_label(mut self, program_label: &str) -> Self {
        self.interrupt_notice = interrupt_notice(program_label);
        self
    }

    pub fn terminal_mut(&mut self) -> &mut T {
        &mut self.terminal
    }

    pub fn core(&self) -> &EditorCore {
        &self.core
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    pub fn read_line(&mut self, shutdown: &CancellationToken) -> ReadOutcome {
        self.read_line_with_idle(shutdown, &mut || IdlePollResult::Continue, None)
    }

    pub fn read_line_with_idle(
        &mut self,
        shutdown: &CancellationToken,
        poll: &mut dyn FnMut() -> IdlePollResult,
        wake_fd: Option<libc::c_int>,
    ) -> ReadOutcome {
        if !self.interrupted {
            self.core.clear();
        }
        self.interrupted = false;
        self.decoder.reset();
        self.last_cursor_row = None;
        self.last_frame = None;
        if shutdown.is_cancelled() {
            return ReadOutcome::Shutdown;
        }
        if let Err(error) = self.terminal.enter() {
            return ReadOutcome::Error(format!("enter terminal raw mode: {error}"));
        }
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.run_loop(shutdown, poll, wake_fd)
        }));
        let leave_result = self.terminal.leave();
        match outcome {
            Err(payload) => std::panic::resume_unwind(payload),
            Ok(result) => {
                if let Err(error) = leave_result {
                    return ReadOutcome::Error(format!("leave terminal raw mode: {error}"));
                }
                match result {
                    Err(error) => ReadOutcome::Error(format!("terminal input: {error}")),
                    Ok(LoopExit::Submit(text)) => ReadOutcome::Line(text),
                    Ok(LoopExit::Eof) => ReadOutcome::Eof,
                    Ok(LoopExit::Shutdown) => ReadOutcome::Shutdown,
                    Ok(LoopExit::ExternalMessage(event)) => {
                        self.interrupted = true;
                        ReadOutcome::ExternalMessage(event)
                    }
                }
            }
        }
    }

    fn run_loop(
        &mut self,
        shutdown: &CancellationToken,
        poll: &mut dyn FnMut() -> IdlePollResult,
        wake_fd: Option<libc::c_int>,
    ) -> io::Result<LoopExit> {
        self.redraw()?;
        loop {
            if shutdown.is_cancelled() {
                self.finish()?;
                return Ok(LoopExit::Shutdown);
            }
            let timeout_ms = self
                .decoder
                .pending_timeout()
                .map(|duration| duration.as_millis() as i32)
                .unwrap_or(if wake_fd.is_some() { -1 } else { 100 });
            let readiness = self.terminal.poll_readiness(timeout_ms, wake_fd)?;
            match readiness {
                PollReadiness::Wake => {
                    if let Some(fd) = wake_fd {
                        drain_wake_fd(fd);
                    }
                    if shutdown.is_cancelled() {
                        self.finish()?;
                        return Ok(LoopExit::Shutdown);
                    }
                    match poll() {
                        IdlePollResult::Continue => {}
                        IdlePollResult::ExternalMessage(event) => {
                            self.finish()?;
                            return Ok(LoopExit::ExternalMessage(event));
                        }
                        IdlePollResult::Error(message) => {
                            self.finish()?;
                            return Err(io::Error::other(message));
                        }
                    }
                    continue;
                }
                PollReadiness::Timeout => {
                    let keys = self.decoder.timeout();
                    for key in keys {
                        if let Some(exit) = self.apply_key(key)? {
                            return Ok(exit);
                        }
                    }
                    if shutdown.is_cancelled() {
                        self.finish()?;
                        return Ok(LoopExit::Shutdown);
                    }
                    match poll() {
                        IdlePollResult::Continue => {}
                        IdlePollResult::ExternalMessage(event) => {
                            self.finish()?;
                            return Ok(LoopExit::ExternalMessage(event));
                        }
                        IdlePollResult::Error(message) => {
                            self.finish()?;
                            return Err(io::Error::other(message));
                        }
                    }
                    continue;
                }
                PollReadiness::Input => {}
            }
            let mut buffer = [0u8; 256];
            let read = self.terminal.read(&mut buffer)?;
            if read == 0 {
                self.finish()?;
                return Ok(LoopExit::Eof);
            }
            let keys = self.decoder.feed(&buffer[..read]);
            for key in keys {
                if let Some(exit) = self.apply_key(key)? {
                    return Ok(exit);
                }
            }
        }
    }

    pub fn clear_screen(&mut self) -> io::Result<()> {
        self.terminal.write(b"\x1b[2J\x1b[H")?;
        self.last_cursor_row = None;
        self.last_frame = None;
        self.redraw()
    }

    fn apply_key(&mut self, key: KeyEvent) -> io::Result<Option<LoopExit>> {
        match self.core.apply_key(key) {
            EditorAction::Continue => {
                self.redraw()?;
                Ok(None)
            }
            EditorAction::Clear => {
                self.clear_screen()?;
                Ok(None)
            }
            EditorAction::Submit(text) => {
                self.finish()?;
                Ok(Some(LoopExit::Submit(text)))
            }
            EditorAction::Interrupted => {
                self.error_writer.write_all(self.interrupt_notice.as_bytes())?;
                self.error_writer.write_all(b"\n")?;
                self.error_writer.flush()?;
                self.redraw()?;
                Ok(None)
            }
            EditorAction::Shutdown => {
                self.finish()?;
                Ok(Some(LoopExit::Shutdown))
            }
            EditorAction::Eof => {
                self.finish()?;
                Ok(Some(LoopExit::Eof))
            }
            EditorAction::Notice(notice) => {
                self.error_writer.write_all(notice.as_bytes())?;
                self.error_writer.write_all(b"\n")?;
                self.error_writer.flush()?;
                self.redraw()?;
                Ok(None)
            }
        }
    }

    fn redraw(&mut self) -> io::Result<()> {
        let width = self.terminal.width();
        let mode = self.core.prompt_mode();
        let prompt_override = self.core.display_prompt_override();
        let selection = self
            .core
            .selection()
            .map(|span| (span.start, span.end));
        let frame = {
            let text = self.core.display_text();
            let cursor = self.core.display_cursor();
            layout_with_prompt(text, cursor, width, mode, prompt_override, selection)
        };
        let sequence = redraw_sequence(self.last_cursor_row, &frame, &self.theme);
        self.terminal.write(sequence.as_bytes())?;
        self.terminal.flush()?;
        self.last_cursor_row = Some(frame.cursor_row);
        self.last_frame = Some(frame);
        Ok(())
    }

    fn finish(&mut self) -> io::Result<()> {
        let Some(frame) = self.last_frame.as_ref() else {
            return Ok(());
        };
        let previous = self.last_cursor_row.unwrap_or(0);
        let sequence = finish_sequence(previous, frame);
        self.terminal.write(sequence.as_bytes())?;
        self.terminal.flush()?;
        self.last_cursor_row = None;
        self.last_frame = None;
        Ok(())
    }
}

impl<T: Terminal> LineInput for Editor<T> {
    fn read_line(&mut self, shutdown: &CancellationToken, _secret: bool) -> ReadOutcome {
        Editor::read_line(self, shutdown)
    }

    fn read_line_with_idle(
        &mut self,
        shutdown: &CancellationToken,
        _secret: bool,
        poll: &mut dyn FnMut() -> IdlePollResult,
        wake_fd: Option<libc::c_int>,
    ) -> ReadOutcome {
        Editor::read_line_with_idle(self, shutdown, poll, wake_fd)
    }

    fn clear_screen(&mut self) -> io::Result<()> {
        Editor::clear_screen(self)
    }

    fn renders_prompt(&self) -> bool {
        true
    }
}
