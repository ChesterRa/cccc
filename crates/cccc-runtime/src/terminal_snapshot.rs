use crate::terminal_program_status::TerminalProgramReport;
use crate::terminal_query_responder::{TerminalQueryReply, TerminalQueryResponder};
use crate::terminal_sequence_tracker::TerminalSequenceTracker;
use cccc_contracts::group_terminal::GroupTerminalScreen;
use retach::screen::{AnsiRenderer, Row, Screen};
use std::panic::{AssertUnwindSafe, catch_unwind};

const SNAPSHOT_SCROLLBACK_LINES: usize = 512;
const MAX_SNAPSHOT_BYTES: usize = 192 * 1024;
const MAX_MIRROR_COLS: u16 = 1_000;
const MAX_MIRROR_ROWS: u16 = 500;
const MAX_MIRROR_CELLS: usize = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TerminalSnapshot {
    pub(crate) data: Vec<u8>,
    pub(crate) cursor: u64,
    pub(crate) cols: u16,
    pub(crate) rows: u16,
}

pub(crate) struct TerminalStateMirror {
    screen: Screen,
    sequences: TerminalSequenceTracker,
    queries: TerminalQueryResponder,
    snapshot_enabled: bool,
    emulator_enabled: bool,
    cols: u16,
    rows: u16,
}

impl TerminalStateMirror {
    pub(crate) fn new(cols: u16, rows: u16) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        let emulator_enabled = supported_size(cols, rows);
        Self {
            screen: Screen::new(
                if emulator_enabled { cols } else { 1 },
                if emulator_enabled { rows } else { 1 },
                SNAPSHOT_SCROLLBACK_LINES,
            ),
            sequences: TerminalSequenceTracker::default(),
            queries: TerminalQueryResponder::default(),
            snapshot_enabled: emulator_enabled,
            emulator_enabled,
            cols,
            rows,
        }
    }

    pub(crate) fn process(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
        self.process_output(data, None)
    }

    pub(crate) fn process_displayed(
        &mut self,
        data: &[u8],
        previous: &mut Vec<String>,
    ) -> (Vec<Vec<u8>>, String, bool) {
        let mut displayed = Vec::new();
        let mut responses = Vec::new();
        let mut gap = false;
        // Drain newly scrolled rows before a burst can fill the emulator's
        // retained scrollback. Control sequences can scroll many rows at once.
        for chunk in data.chunks(SNAPSHOT_SCROLLBACK_LINES / 2) {
            let previous_count = displayed.len();
            responses.extend(self.process_output(chunk, Some(&mut displayed)));
            gap |= displayed.len() - previous_count >= SNAPSHOT_SCROLLBACK_LINES;
        }
        if let Some(current) = self.visible_text() {
            for (index, text) in current.iter().enumerate() {
                if !text.is_empty() && previous.get(index) != Some(text) {
                    displayed.push(text.clone());
                }
            }
            *previous = current;
        }
        (responses, displayed.join("\n"), gap)
    }

    fn process_output(
        &mut self,
        data: &[u8],
        mut displayed: Option<&mut Vec<String>>,
    ) -> Vec<Vec<u8>> {
        if data.is_empty() {
            return Vec::new();
        }
        let query_responses = self.queries.process(data);
        self.sequences.process(data);
        if !self.sequences.snapshot_safe() {
            self.snapshot_enabled = false;
        }
        if !self.emulator_enabled {
            let mut responses = Vec::new();
            let mut start = 0;
            for response in query_responses {
                self.process_fallback_screen_segment(
                    &data[start..response.end_offset],
                    &mut responses,
                );
                match response.reply {
                    TerminalQueryReply::Bytes(data) => responses.push(data),
                    TerminalQueryReply::PrivateCursorPosition => {
                        responses.push(b"\x1b[?1;1R".to_vec())
                    }
                }
                start = response.end_offset;
            }
            self.process_fallback_screen_segment(&data[start..], &mut responses);
            return responses;
        }
        let mut responses = Vec::new();
        let mut start = 0;
        for response in query_responses {
            self.process_screen_segment(
                &data[start..response.end_offset],
                &mut responses,
                displayed.as_deref_mut(),
            );
            match response.reply {
                TerminalQueryReply::Bytes(data) => responses.push(data),
                TerminalQueryReply::PrivateCursorPosition if self.emulator_enabled => {
                    let (column, row) = self.screen.cursor_position();
                    responses.push(format!("\x1b[?{};{}R", row + 1, column + 1).into_bytes());
                }
                TerminalQueryReply::PrivateCursorPosition => {}
            }
            start = response.end_offset;
        }
        self.process_screen_segment(&data[start..], &mut responses, displayed);
        responses
    }

    fn process_screen_segment(
        &mut self,
        data: &[u8],
        responses: &mut Vec<Vec<u8>>,
        displayed: Option<&mut Vec<String>>,
    ) {
        if data.is_empty() || !self.emulator_enabled {
            return;
        }
        if catch_unwind(AssertUnwindSafe(|| self.screen.process(data))).is_err() {
            self.snapshot_enabled = false;
            self.emulator_enabled = false;
            return;
        }
        responses.extend(self.take_responses_and_discard_side_effects(displayed));
    }

    fn process_fallback_screen_segment(&mut self, data: &[u8], responses: &mut Vec<Vec<u8>>) {
        if data.is_empty() {
            return;
        }
        if catch_unwind(AssertUnwindSafe(|| self.screen.process(data))).is_ok() {
            responses.extend(self.take_responses_and_discard_side_effects(None));
        }
    }

    pub(crate) fn resize(&mut self, cols: u16, rows: u16) {
        let cols = cols.max(1);
        let rows = rows.max(1);
        self.cols = cols;
        self.rows = rows;
        if !self.emulator_enabled {
            return;
        }
        if !supported_size(cols, rows) {
            self.snapshot_enabled = false;
            self.emulator_enabled = false;
            return;
        }
        if catch_unwind(AssertUnwindSafe(|| {
            self.screen.resize(cols, rows);
        }))
        .is_err()
        {
            self.snapshot_enabled = false;
            self.emulator_enabled = false;
        }
    }

    pub(crate) fn size(&self) -> (u16, u16) {
        (self.cols, self.rows)
    }

    pub(crate) fn codex_input_ready(&self) -> bool {
        self.queries.codex_input_ready()
    }

    pub(crate) fn program_report(&self) -> Option<TerminalProgramReport> {
        self.queries.program_report()
    }

    /// Kilo's native session composer has a padded edit row and shows the
    /// agent and model below it only in chat mode. A modal can leave that row
    /// visible, so check the actual terminal cursor as well.
    pub(crate) fn kilo_composer_ready(&self) -> bool {
        let (x, y) = self.screen.cursor_position();
        if !self.emulator_enabled
            || !self.screen.cursor_visible()
            || x < 3
            || y == 0
            || y.saturating_add(3) >= self.screen.rows()
        {
            return false;
        }
        let left = usize::from(x - 3);
        // Agent and model labels can wrap across several bordered rows.
        let Some(bottom) = (y + 3..self.screen.rows())
            .map(|row| self.screen.visible_row(row))
            .find(|row| row.get(left).map(|cell| cell.c) != Some('┃'))
        else {
            return false;
        };
        if bottom.get(left).map(|cell| cell.c) != Some('╹') {
            return false;
        }
        // The sidebar can occupy the rest of the same terminal rows.
        let width = bottom[left + 1..]
            .iter()
            .take_while(|cell| cell.c == '▀')
            .count();
        let right = left + 1 + width;
        if width < 3 {
            return false;
        }
        let empty = (y - 1..=y + 1).all(|row| {
            let row = self.screen.visible_row(row);
            row[left].c == '┃' && row[left + 1..right].iter().all(|cell| cell.c == ' ')
        });
        let metadata = self.screen.visible_row(y + 2);
        empty
            && metadata[left].c == '┃'
            && metadata[left + 1..right].iter().any(|cell| cell.c == '·')
    }

    pub(crate) fn visible_text(&self) -> Option<Vec<String>> {
        self.emulator_enabled.then(|| {
            self.screen
                .visible_rows()
                .map(|row| self.displayed_row(row))
                .collect()
        })
    }

    fn displayed_row(&self, row: &Row) -> String {
        let mut text = String::new();
        for glyph in row.graphemes() {
            if self.screen.resolve_style(glyph.style_id).hidden {
                for _ in 0..glyph.width {
                    text.push(' ');
                }
            } else {
                text.push(glyph.c);
                text.extend(glyph.combining.iter().copied());
            }
        }
        text.trim_end_matches(' ').to_owned()
    }

    pub(crate) fn visible_screen(&self) -> Option<GroupTerminalScreen> {
        Some(GroupTerminalScreen {
            rows: self.visible_text()?,
            cursor: self.screen.cursor_position(),
            alternate_screen: self.sequences.alternate_screen(),
        })
    }

    pub(crate) fn application_cursor_keys(&self) -> bool {
        self.emulator_enabled && self.screen.modes().cursor_key_mode
    }

    pub(crate) fn clear(&mut self) {
        // Clearing history does not restart the live terminal program.
        *self = Self {
            queries: std::mem::take(&mut self.queries),
            ..Self::new(self.cols, self.rows)
        };
    }

    pub(crate) fn snapshot(&self, cursor: u64) -> Option<TerminalSnapshot> {
        if !self.snapshot_enabled || !self.sequences.snapshot_safe() {
            return None;
        }
        let history = self.screen.get_history();
        let mut renderer = AnsiRenderer::new();
        let rendered = catch_unwind(AssertUnwindSafe(|| {
            renderer.render_with_scrollback(&self.screen, &history)
        }))
        .ok()?;
        let main_restore = self.sequences.main_keyboard_restore();
        let active_restore = self.sequences.active_keyboard_restore();
        let pending = self.sequences.pending();
        let extra = main_restore
            .len()
            .saturating_add(active_restore.len())
            .saturating_add(pending.len());
        if rendered.len().saturating_add(extra) > MAX_SNAPSHOT_BYTES {
            return None;
        }

        let mut data = Vec::with_capacity(rendered.len() + extra);
        if self.sequences.alternate_screen() {
            data.extend_from_slice(&main_restore);
        }
        data.extend_from_slice(&rendered);
        data.extend_from_slice(&active_restore);
        data.extend_from_slice(pending);
        if data.is_empty() {
            return None;
        }
        Some(TerminalSnapshot {
            data,
            cursor,
            cols: self.screen.cols(),
            rows: self.screen.rows(),
        })
    }

    fn take_responses_and_discard_side_effects(
        &mut self,
        displayed: Option<&mut Vec<String>>,
    ) -> Vec<Vec<u8>> {
        let responses = self.screen.take_responses();
        self.screen.take_passthrough();
        self.screen.take_queued_notifications();
        if let Some(displayed) = displayed {
            displayed.extend(
                self.screen
                    .take_pending_scrollback()
                    .into_iter()
                    .map(|row| self.displayed_row(&row)),
            );
        } else {
            self.screen.discard_pending_scrollback();
        }
        responses
    }
}

fn supported_size(cols: u16, rows: u16) -> bool {
    cols <= MAX_MIRROR_COLS
        && rows <= MAX_MIRROR_ROWS
        && usize::from(cols).saturating_mul(usize::from(rows) + SNAPSHOT_SCROLLBACK_LINES)
            <= MAX_MIRROR_CELLS
}

#[cfg(test)]
#[path = "terminal_snapshot_tests.rs"]
mod tests;
