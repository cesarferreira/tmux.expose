use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

use crate::{
    model::{App, pop_word},
    ui,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ToggleKey {
    code: KeyCode,
    modifiers: KeyModifiers,
}

impl ToggleKey {
    pub fn from_tmux_key(value: &str) -> Option<Self> {
        let (mut modifiers, key) = if let Some(key) = value.strip_prefix("M-") {
            (KeyModifiers::ALT, key)
        } else if let Some(key) = value.strip_prefix("C-") {
            (KeyModifiers::CONTROL, key)
        } else {
            (KeyModifiers::NONE, value)
        };

        let code = match key {
            "Esc" => KeyCode::Esc,
            key if key.chars().count() == 1 => {
                let ch = key.chars().next()?;
                if ch.is_ascii_uppercase() {
                    modifiers.insert(KeyModifiers::SHIFT);
                }
                KeyCode::Char(ch)
            }
            _ => return None,
        };

        Some(Self { code, modifiers })
    }

    fn matches(self, key: KeyEvent) -> bool {
        self.code == key.code && self.modifiers == key.modifiers
    }
}

pub fn handle_key(app: &mut App, key: KeyEvent, columns: usize) {
    handle_key_with_toggle(app, key, columns, None);
}

pub fn handle_key_with_toggle(
    app: &mut App,
    key: KeyEvent,
    columns: usize,
    toggle_key: Option<ToggleKey>,
) {
    if key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL {
        app.should_quit = true;
        return;
    }

    app.notice = None;

    if toggle_key.is_some_and(|toggle_key| toggle_key.matches(key)) {
        // A typeable toggle key — e.g. `e`/`E` from a `prefix + e` binding — must
        // stay usable as filter input while searching, so only close on it when a
        // query is not being entered. A modified toggle (e.g. M-e) can't be typed
        // into the filter, so it still closes from anywhere. The kill dialog and rename
        // dialogs also need plain keys: a `y` toggle must answer, not quit.
        let claimed_by_input =
            (app.is_searching() || app.has_open_prompt()) && is_typeable_filter_key(key);
        if !claimed_by_input {
            app.should_quit = true;
            return;
        }
    }

    if app.kill_prompt.is_some() {
        handle_kill_prompt_key(app, key);
        return;
    }
    if app.rename_prompt.is_some() {
        handle_rename_prompt_key(app, key);
        return;
    }

    // These work in every mode; plain `x` and `r` are filter text outside vim
    // NORMAL mode.
    if key.code == KeyCode::Char('x') && key.modifiers == KeyModifiers::CONTROL {
        app.request_kill();
        return;
    }
    if key.code == KeyCode::Char('r') && key.modifiers == KeyModifiers::CONTROL {
        app.request_rename();
        return;
    }

    if app.is_searching() {
        handle_search_key(app, key, columns);
        return;
    }

    if app.vim_keys {
        handle_vim_normal_key(app, key, columns);
        return;
    }

    handle_default_key(app, key, columns);
}

/// Only `y` confirms. Enter is deliberately ignored: it means "switch"
/// everywhere else, so it's too easy to hit by reflex.
fn handle_kill_prompt_key(app: &mut App, key: KeyEvent) {
    match (key.code, key.modifiers) {
        (KeyCode::Char('y' | 'Y'), KeyModifiers::NONE | KeyModifiers::SHIFT) => app.confirm_kill(),
        (KeyCode::Esc, _)
        | (KeyCode::Char('n' | 'N' | 'q'), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
            app.cancel_kill();
        }
        _ => {}
    }
}

/// Text entry with the same editing keys as the search filter.
fn handle_rename_prompt_key(app: &mut App, key: KeyEvent) {
    match key.code {
        KeyCode::Enter => return app.confirm_rename(),
        KeyCode::Esc => return app.cancel_rename(),
        _ => {}
    }

    let Some(prompt) = &mut app.rename_prompt else {
        return;
    };
    match (key.code, key.modifiers) {
        (KeyCode::Backspace, _) => {
            prompt.input.pop();
        }
        (KeyCode::Char('w'), KeyModifiers::CONTROL) => pop_word(&mut prompt.input),
        (KeyCode::Char('u'), KeyModifiers::CONTROL) => prompt.input.clear(),
        (KeyCode::Char(ch), KeyModifiers::NONE | KeyModifiers::SHIFT) => prompt.input.push(ch),
        _ => {}
    }
}

/// Default mode: typing any character immediately fuzzy-filters the list.
fn handle_default_key(app: &mut App, key: KeyEvent, columns: usize) {
    match (key.code, key.modifiers) {
        (KeyCode::Esc, _) => app.should_quit = true,
        (KeyCode::Enter, _) => app.should_switch = true,
        (KeyCode::Left, _) => move_left(app, columns),
        (KeyCode::Right, _) => move_right(app, columns),
        (KeyCode::Up, _) => app.move_up(columns),
        (KeyCode::Down, _) => app.move_down(columns),
        (KeyCode::Char(ch), KeyModifiers::NONE | KeyModifiers::SHIFT) => push_filter_char(app, ch),
        _ => {}
    }
}

/// Vim NORMAL mode: hjkl (and arrows) move the selection, `/` enters search.
/// An applied-but-not-editing filter (see `App::stop_editing_search`) is
/// still active here — Esc clears that filter before it falls back to
/// quitting, so a filtered browse needs two Escs to close, same as `q`
/// always does in one.
fn handle_vim_normal_key(app: &mut App, key: KeyEvent, columns: usize) {
    match (key.code, key.modifiers) {
        (KeyCode::Esc, _) if app.search_text().is_some() => app.clear_search(),
        (KeyCode::Esc, _) | (KeyCode::Char('q'), KeyModifiers::NONE) => app.should_quit = true,
        (KeyCode::Enter, _) => app.should_switch = true,
        (KeyCode::Char('/'), KeyModifiers::NONE) => app.start_search(),
        (KeyCode::Char('x'), KeyModifiers::NONE) => app.request_kill(),
        (KeyCode::Char('r'), KeyModifiers::NONE) => app.request_rename(),
        (KeyCode::Left, _) | (KeyCode::Char('h'), KeyModifiers::NONE) => move_left(app, columns),
        (KeyCode::Right, _) | (KeyCode::Char('l'), KeyModifiers::NONE) => move_right(app, columns),
        (KeyCode::Up, _) | (KeyCode::Char('k'), KeyModifiers::NONE) => app.move_up(columns),
        (KeyCode::Down, _) | (KeyCode::Char('j'), KeyModifiers::NONE) => app.move_down(columns),
        _ => {}
    }
}

pub fn handle_mouse(
    app: &mut App,
    mouse: MouseEvent,
    grid_area: Rect,
    min_card_width: Option<u16>,
    forced_columns: Option<usize>,
) {
    if !matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
        return;
    }
    // Dialogs are modal: don't switch to a session behind one.
    if app.has_open_prompt() {
        return;
    }

    let grid = ui::calculate_grid(
        grid_area,
        app.visible_session_count(),
        min_card_width,
        forced_columns,
    );
    if let Some(index) = grid
        .cards
        .iter()
        .position(|card| contains(*card, mouse.column, mouse.row))
    {
        app.selected_index = index;
        app.should_switch = true;
    }
}

fn contains(area: Rect, x: u16, y: u16) -> bool {
    x >= area.x
        && x < area.x.saturating_add(area.width)
        && y >= area.y
        && y < area.y.saturating_add(area.height)
}

/// Keys the search filter accepts as text input — matching the `Char` arm in
/// `handle_search_key`. Uppercase keys arrive with `SHIFT`, so both lower- and
/// uppercase configured toggle keys count as typeable.
fn is_typeable_filter_key(key: KeyEvent) -> bool {
    matches!(key.code, KeyCode::Char(_))
        && matches!(key.modifiers, KeyModifiers::NONE | KeyModifiers::SHIFT)
}

fn handle_search_key(app: &mut App, key: KeyEvent, columns: usize) {
    match (key.code, key.modifiers) {
        // Vim mode: Esc on an empty query cancels (nothing to keep); Esc on
        // a typed query commits it as a filter and drops into NORMAL mode —
        // hjkl then browses the filtered results instead of typing into it.
        (KeyCode::Esc, _) if app.vim_keys && app.search_text().is_some_and(str::is_empty) => {
            app.clear_search();
        }
        (KeyCode::Esc, _) if app.vim_keys => app.stop_editing_search(),
        (KeyCode::Esc, _) if app.search_text().is_some_and(str::is_empty) => app.should_quit = true,
        (KeyCode::Esc, _) => app.clear_search(),
        (KeyCode::Enter, _) => app.should_switch = true,
        (KeyCode::Backspace, _) => app.pop_search_char(),
        (KeyCode::Char('w'), KeyModifiers::CONTROL) => app.pop_search_word(),
        (KeyCode::Char('u'), KeyModifiers::CONTROL) => app.clear_search_text(),
        (KeyCode::Left, _) => move_left(app, columns),
        (KeyCode::Right, _) => move_right(app, columns),
        (KeyCode::Up, _) => app.move_up(columns),
        (KeyCode::Down, _) => app.move_down(columns),
        (KeyCode::Char(ch), KeyModifiers::NONE | KeyModifiers::SHIFT) => push_filter_char(app, ch),
        _ => {}
    }
}

fn push_filter_char(app: &mut App, ch: char) {
    if !app.is_searching() {
        app.start_search();
    }
    app.push_search_char(ch);
}

fn move_left(app: &mut App, columns: usize) {
    let columns = columns.max(1);
    if !app.selected_index.is_multiple_of(columns) {
        app.move_left();
    }
}

fn move_right(app: &mut App, columns: usize) {
    let columns = columns.max(1);
    if app.selected_index % columns != columns - 1 {
        app.move_right();
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::{
        KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    };
    use ratatui::layout::Rect;

    use super::*;
    use crate::model::{App, Session};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn session(name: &str) -> Session {
        Session {
            id: format!("${name}"),
            name: name.to_string(),
            attached: false,
            window_count: 1,
            current_window: None,
            last_activity: None,
            preview: Vec::new(),
            preview_error: None,
            agent_status: None,
            agent_status_since: None,
            agent_pane_counts: crate::model::AgentPaneCounts::default(),
        }
    }

    #[test]
    fn arrow_keys_move_selection() {
        let mut app = App::new(vec![session("one"), session("two"), session("three")], None);

        handle_key(&mut app, key(KeyCode::Right), 2);
        assert_eq!(app.selected_index, 1);

        handle_key(&mut app, key(KeyCode::Down), 2);
        assert_eq!(app.selected_index, 2);

        handle_key(&mut app, key(KeyCode::Left), 2);
        assert_eq!(app.selected_index, 2);
    }

    #[test]
    fn hjkl_filter_instead_of_moving() {
        let mut app = App::new(vec![session("one"), session("two"), session("three")], None);

        handle_key(&mut app, key(KeyCode::Char('h')), 2);

        assert_eq!(app.selected_index, 0);
        assert_eq!(app.search_text(), Some("h"));
    }

    fn vim_app(names: &[&str]) -> App {
        let mut app = App::new(names.iter().map(|name| session(name)).collect(), None);
        app.vim_keys = true;
        app
    }

    #[test]
    fn vim_hjkl_move_selection_without_filtering() {
        let mut app = vim_app(&["one", "two", "three", "four"]);

        handle_key(&mut app, key(KeyCode::Char('l')), 2); // right
        assert_eq!(app.selected_index, 1);

        handle_key(&mut app, key(KeyCode::Char('j')), 2); // down
        assert_eq!(app.selected_index, 3);

        handle_key(&mut app, key(KeyCode::Char('h')), 2); // left
        assert_eq!(app.selected_index, 2);

        handle_key(&mut app, key(KeyCode::Char('k')), 2); // up
        assert_eq!(app.selected_index, 0);

        // hjkl must not leak into the search filter while navigating.
        assert!(!app.is_searching());
    }

    #[test]
    fn vim_arrows_still_move_selection() {
        let mut app = vim_app(&["one", "two", "three"]);

        handle_key(&mut app, key(KeyCode::Right), 2);
        assert_eq!(app.selected_index, 1);

        handle_key(&mut app, key(KeyCode::Down), 2);
        assert_eq!(app.selected_index, 2);
    }

    #[test]
    fn vim_slash_enters_search_mode() {
        let mut app = vim_app(&["one", "two"]);

        handle_key(&mut app, key(KeyCode::Char('/')), 1);

        assert!(app.is_searching());
        assert_eq!(app.search_text(), Some(""));
    }

    #[test]
    fn vim_typing_in_search_filters_including_hjkl() {
        let mut app = vim_app(&["backend", "frontend", "hjkl-box"]);

        handle_key(&mut app, key(KeyCode::Char('/')), 1);
        handle_key(&mut app, key(KeyCode::Char('h')), 1);

        assert_eq!(app.search_text(), Some("h"));
        assert_eq!(app.selected_session().unwrap().name, "hjkl-box");
    }

    #[test]
    fn vim_esc_in_search_returns_to_normal_without_quitting() {
        let mut app = vim_app(&["one", "two"]);

        handle_key(&mut app, key(KeyCode::Char('/')), 1);
        handle_key(&mut app, key(KeyCode::Char('o')), 1);
        handle_key(&mut app, key(KeyCode::Esc), 1);

        assert!(!app.is_searching());
        assert!(!app.should_quit);
    }

    #[test]
    fn vim_esc_on_typed_query_keeps_it_as_a_filter() {
        // The actual bug this exists to pin: Esc used to discard the query
        // outright. It should commit it instead, Telescope-style, so hjkl
        // can browse the filtered results afterward.
        let mut app = vim_app(&["backend", "database", "notes"]);

        handle_key(&mut app, key(KeyCode::Char('/')), 1);
        handle_key(&mut app, key(KeyCode::Char('d')), 1);
        handle_key(&mut app, key(KeyCode::Esc), 1);

        assert!(!app.is_searching());
        assert_eq!(app.search_text(), Some("d"));
        assert_eq!(app.visible_session_count(), 2); // backend, database (not notes)
    }

    #[test]
    fn vim_hjkl_navigates_a_filter_committed_by_esc() {
        let mut app = vim_app(&["backend", "database", "notes"]);

        handle_key(&mut app, key(KeyCode::Char('/')), 1);
        handle_key(&mut app, key(KeyCode::Char('d')), 1);
        handle_key(&mut app, key(KeyCode::Esc), 1);
        assert_eq!(app.selected_session().unwrap().name, "backend");

        // If Esc failed to leave text-entry, 'j' would filter instead of moving.
        handle_key(&mut app, key(KeyCode::Char('j')), 1);

        assert_eq!(app.search_text(), Some("d"));
        assert_eq!(app.selected_session().unwrap().name, "database");
    }

    #[test]
    fn vim_esc_on_empty_query_cancels_instead_of_committing() {
        let mut app = vim_app(&["one", "two"]);

        handle_key(&mut app, key(KeyCode::Char('/')), 1);
        handle_key(&mut app, key(KeyCode::Esc), 1);

        assert!(!app.is_searching());
        assert_eq!(app.search_text(), None);
        assert!(!app.should_quit);
    }

    #[test]
    fn vim_esc_on_committed_filter_clears_it_before_quitting() {
        let mut app = vim_app(&["backend", "frontend"]);

        handle_key(&mut app, key(KeyCode::Char('/')), 1);
        handle_key(&mut app, key(KeyCode::Char('f')), 1);
        handle_key(&mut app, key(KeyCode::Esc), 1); // commit filter, -> NORMAL

        handle_key(&mut app, key(KeyCode::Esc), 1); // first NORMAL Esc: clear filter
        assert_eq!(app.search_text(), None);
        assert!(!app.should_quit);
        assert_eq!(app.visible_session_count(), 2);

        handle_key(&mut app, key(KeyCode::Esc), 1); // second: no filter left, quits
        assert!(app.should_quit);
    }

    #[test]
    fn vim_q_quits_immediately_even_with_a_committed_filter() {
        let mut app = vim_app(&["backend", "frontend"]);

        handle_key(&mut app, key(KeyCode::Char('/')), 1);
        handle_key(&mut app, key(KeyCode::Char('f')), 1);
        handle_key(&mut app, key(KeyCode::Esc), 1); // commit filter, -> NORMAL

        handle_key(&mut app, key(KeyCode::Char('q')), 1);

        assert!(app.should_quit);
    }

    #[test]
    fn vim_slash_after_committed_filter_starts_a_fresh_search() {
        let mut app = vim_app(&["backend", "frontend"]);

        handle_key(&mut app, key(KeyCode::Char('/')), 1);
        handle_key(&mut app, key(KeyCode::Char('f')), 1);
        handle_key(&mut app, key(KeyCode::Esc), 1); // commit filter, -> NORMAL

        handle_key(&mut app, key(KeyCode::Char('/')), 1);

        assert!(app.is_searching());
        assert_eq!(app.search_text(), Some(""));
    }

    #[test]
    fn vim_plain_letters_do_not_filter_in_normal_mode() {
        let mut app = vim_app(&["alpha", "beta"]);

        handle_key(&mut app, key(KeyCode::Char('a')), 1);

        assert!(!app.is_searching());
        assert_eq!(app.search_text(), None);
    }

    #[test]
    fn vim_q_quits_in_normal_mode() {
        let mut app = vim_app(&["queue"]);

        handle_key(&mut app, key(KeyCode::Char('q')), 1);

        assert!(app.should_quit);
        assert!(!app.is_searching());
    }

    #[test]
    fn vim_esc_quits_in_normal_mode() {
        let mut app = vim_app(&["one"]);

        handle_key(&mut app, key(KeyCode::Esc), 1);

        assert!(app.should_quit);
    }

    #[test]
    fn vim_enter_marks_app_for_switch() {
        let mut app = vim_app(&["one"]);

        handle_key(&mut app, key(KeyCode::Enter), 1);

        assert!(app.should_switch);
    }

    #[test]
    fn vim_ctrl_c_still_quits() {
        // Ctrl-C is handled before the mode dispatch, so it works in vim mode too.
        let mut app = vim_app(&["one"]);

        handle_key(
            &mut app,
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
            1,
        );

        assert!(app.should_quit);
    }

    #[test]
    fn q_filters_instead_of_quitting() {
        let mut app = App::new(vec![session("queue")], None);

        handle_key(&mut app, key(KeyCode::Char('q')), 1);

        assert_eq!(app.search_text(), Some("q"));
        assert!(!app.should_quit);
    }

    #[test]
    fn enter_marks_app_for_switch() {
        let mut app = App::new(vec![session("one")], None);

        handle_key(&mut app, key(KeyCode::Enter), 1);

        assert!(app.should_switch);
    }

    #[test]
    fn ctrl_c_marks_app_for_exit() {
        let mut app = App::new(vec![session("one")], None);

        handle_key(
            &mut app,
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
            1,
        );

        assert!(app.should_quit);
    }

    #[test]
    fn alt_e_does_not_quit_without_configured_toggle_key() {
        let mut app = App::new(vec![session("one")], None);

        handle_key(
            &mut app,
            KeyEvent::new(KeyCode::Char('e'), KeyModifiers::ALT),
            1,
        );

        assert!(!app.should_quit);
        assert!(!app.should_switch);
    }

    #[test]
    fn configured_alt_e_marks_app_for_exit() {
        let mut app = App::new(vec![session("one")], None);
        let toggle_key = ToggleKey::from_tmux_key("M-e");

        handle_key_with_toggle(
            &mut app,
            KeyEvent::new(KeyCode::Char('e'), KeyModifiers::ALT),
            1,
            toggle_key,
        );

        assert!(app.should_quit);
        assert!(!app.should_switch);
    }

    #[test]
    fn plain_toggle_key_is_typeable_while_searching() {
        let mut app = App::new(vec![session("session")], None);
        let toggle_key = ToggleKey::from_tmux_key("s");
        app.start_search();
        app.push_search_char('e');

        // `s` is the toggle key, but while searching it must filter, not quit.
        handle_key_with_toggle(
            &mut app,
            KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE),
            1,
            toggle_key,
        );

        assert!(!app.should_quit);
        assert_eq!(app.search_text(), Some("es"));
    }

    #[test]
    fn uppercase_toggle_key_is_typeable_while_searching() {
        let mut app = App::new(vec![session("Editor")], None);
        // `@tmux-expose-key 'E'` yields a toggle of Char('E') + SHIFT.
        let toggle_key = ToggleKey::from_tmux_key("E");
        app.start_search();

        handle_key_with_toggle(
            &mut app,
            KeyEvent::new(KeyCode::Char('E'), KeyModifiers::SHIFT),
            1,
            toggle_key,
        );

        assert!(!app.should_quit);
        assert_eq!(app.search_text(), Some("E"));
    }

    #[test]
    fn plain_toggle_key_still_quits_when_not_searching() {
        let mut app = App::new(vec![session("one")], None);
        let toggle_key = ToggleKey::from_tmux_key("s");

        handle_key_with_toggle(
            &mut app,
            KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE),
            1,
            toggle_key,
        );

        assert!(app.should_quit);
    }

    #[test]
    fn modified_toggle_key_still_quits_while_searching() {
        let mut app = App::new(vec![session("one")], None);
        let toggle_key = ToggleKey::from_tmux_key("M-e");
        app.start_search();
        app.push_search_char('o');

        // A modified chord can't be typed into the filter, so it still closes.
        handle_key_with_toggle(
            &mut app,
            KeyEvent::new(KeyCode::Char('e'), KeyModifiers::ALT),
            1,
            toggle_key,
        );

        assert!(app.should_quit);
    }

    fn ctrl(ch: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL)
    }

    #[test]
    fn vim_r_renames_the_selected_session() {
        let mut app = vim_app(&["0", "1"]);

        handle_key(&mut app, key(KeyCode::Char('r')), 1);
        assert_eq!(app.rename_prompt.as_ref().unwrap().input, "0");
        handle_key(&mut app, key(KeyCode::Backspace), 1);
        type_query(&mut app, "api");
        handle_key(&mut app, key(KeyCode::Enter), 1);

        let rename = app.confirmed_rename.unwrap();
        assert_eq!(
            (rename.session_id.as_str(), rename.input.as_str()),
            ("$0", "api")
        );
        assert!(!app.should_switch);
    }

    #[test]
    fn plain_r_still_filters_in_default_mode() {
        let mut app = App::new(vec![session("one")], None);

        handle_key(&mut app, key(KeyCode::Char('r')), 1);

        assert!(app.rename_prompt.is_none());
        assert_eq!(app.search_text(), Some("r"));
    }

    #[test]
    fn rename_edits_leave_an_active_filter_alone() {
        let mut app = App::new(vec![session("one"), session("two")], None);
        handle_key(&mut app, key(KeyCode::Char('w')), 1);

        handle_key(&mut app, ctrl('r'), 1);
        handle_key(&mut app, ctrl('u'), 1);
        type_query(&mut app, "my api");
        handle_key(&mut app, ctrl('w'), 1);

        assert_eq!(app.rename_prompt.as_ref().unwrap().input, "my ");
        assert_eq!(app.search_text(), Some("w"));
    }

    #[test]
    fn esc_cancels_rename_without_quitting() {
        let mut app = vim_app(&["one"]);
        handle_key(&mut app, key(KeyCode::Char('r')), 1);

        handle_key(&mut app, key(KeyCode::Esc), 1);

        assert!(app.rename_prompt.is_none());
        assert!(!app.should_quit);
    }

    #[test]
    fn typeable_toggle_key_can_be_typed_into_a_new_name() {
        let mut app = vim_app(&["on"]);
        let toggle = ToggleKey::from_tmux_key("e");
        handle_key_with_toggle(&mut app, key(KeyCode::Char('r')), 1, toggle);

        handle_key_with_toggle(&mut app, key(KeyCode::Char('e')), 1, toggle);

        assert_eq!(app.rename_prompt.as_ref().unwrap().input, "one");
        assert!(!app.should_quit);
    }

    fn ctrl_x() -> KeyEvent {
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL)
    }

    #[test]
    fn vim_x_then_y_confirms_kill() {
        let mut app = vim_app(&["one", "two"]);

        handle_key(&mut app, key(KeyCode::Char('x')), 1);
        assert!(app.confirmed_kill.is_none());
        assert_eq!(app.kill_prompt.as_ref().unwrap().session_name, "one");

        handle_key(&mut app, key(KeyCode::Char('y')), 1);
        assert_eq!(app.confirmed_kill.as_deref(), Some("$one"));
    }

    #[test]
    fn plain_x_still_filters_in_default_mode() {
        let mut app = App::new(vec![session("one"), session("two")], None);

        handle_key(&mut app, key(KeyCode::Char('x')), 1);

        assert!(app.kill_prompt.is_none());
        assert_eq!(app.search_text(), Some("x"));
    }

    #[test]
    fn ctrl_x_opens_kill_prompt_while_searching() {
        let mut app = App::new(vec![session("one"), session("two")], None);
        handle_key(&mut app, key(KeyCode::Char('w')), 1);

        handle_key(&mut app, ctrl_x(), 1);

        assert_eq!(app.kill_prompt.as_ref().unwrap().session_name, "two");
        assert_eq!(app.search_text(), Some("w"));
    }

    #[test]
    fn enter_neither_confirms_the_kill_nor_switches() {
        let mut app = App::new(vec![session("one"), session("two")], None);
        handle_key(&mut app, ctrl_x(), 1);

        handle_key(&mut app, key(KeyCode::Enter), 1);

        assert!(app.kill_prompt.is_some());
        assert!(app.confirmed_kill.is_none());
        assert!(!app.should_switch);
    }

    #[test]
    fn esc_and_n_cancel_the_kill_without_quitting() {
        for code in [KeyCode::Esc, KeyCode::Char('n')] {
            let mut app = App::new(vec![session("one"), session("two")], None);
            handle_key(&mut app, ctrl_x(), 1);

            handle_key(&mut app, key(code), 1);

            assert!(app.kill_prompt.is_none());
            assert!(app.confirmed_kill.is_none());
            assert!(!app.should_quit);
        }
    }

    #[test]
    fn typeable_toggle_key_answers_the_kill_prompt_instead_of_quitting() {
        let mut app = App::new(vec![session("one"), session("two")], None);
        let toggle = ToggleKey::from_tmux_key("y");
        handle_key_with_toggle(&mut app, ctrl_x(), 1, toggle);

        handle_key_with_toggle(&mut app, key(KeyCode::Char('y')), 1, toggle);

        assert!(app.confirmed_kill.is_some());
        assert!(!app.should_quit);
    }

    #[test]
    fn notice_clears_on_the_next_key() {
        let mut app = App::new(vec![session("one")], None);
        handle_key(&mut app, ctrl_x(), 1);
        assert!(app.notice.is_some());

        handle_key(&mut app, key(KeyCode::Down), 1);

        assert!(app.notice.is_none());
    }

    #[test]
    fn clicks_are_ignored_while_the_kill_prompt_is_open() {
        let mut app = App::new(vec![session("one"), session("two")], None);
        handle_key(&mut app, ctrl_x(), 2);
        let mouse = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 1,
            row: 1,
            modifiers: KeyModifiers::NONE,
        };

        handle_mouse(&mut app, mouse, Rect::new(0, 0, 100, 20), None, Some(2));

        assert!(!app.should_switch);
    }

    #[test]
    fn left_click_on_session_marks_it_for_switch() {
        let mut app = App::new(vec![session("one"), session("two"), session("three")], None);
        let mouse = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 40,
            row: 1,
            modifiers: KeyModifiers::NONE,
        };

        handle_mouse(&mut app, mouse, Rect::new(0, 0, 100, 20), None, Some(3));

        assert_eq!(app.selected_index, 1);
        assert!(app.should_switch);
        assert!(!app.should_quit);
    }

    #[test]
    fn characters_start_filtering_without_slash() {
        let mut app = App::new(
            vec![session("backend"), session("frontend"), session("database")],
            None,
        );

        handle_key(&mut app, key(KeyCode::Char('f')), 1);

        assert!(app.is_searching());
        assert_eq!(app.search_text(), Some("f"));
        assert_eq!(app.visible_session_count(), 1);
        assert_eq!(app.selected_session().unwrap().name, "frontend");
    }

    #[test]
    fn slash_filters_instead_of_starting_empty_search() {
        let mut app = App::new(vec![session("docs/api")], None);

        handle_key(&mut app, key(KeyCode::Char('/')), 1);

        assert_eq!(app.search_text(), Some("/"));
        assert_eq!(app.visible_session_count(), 1);
        assert_eq!(app.selected_session().unwrap().name, "docs/api");
    }

    #[test]
    fn characters_continue_filtering_while_searching() {
        let mut app = App::new(
            vec![session("backend"), session("frontend"), session("database")],
            None,
        );

        handle_key(&mut app, key(KeyCode::Char('f')), 1);
        handle_key(&mut app, key(KeyCode::Char('r')), 1);

        assert_eq!(app.search_text(), Some("fr"));
        assert_eq!(app.visible_session_count(), 1);
        assert_eq!(app.selected_session().unwrap().name, "frontend");
    }

    #[test]
    fn esc_clears_search_before_quitting() {
        let mut app = App::new(vec![session("one")], None);

        handle_key(&mut app, key(KeyCode::Char('o')), 1);
        handle_key(&mut app, key(KeyCode::Esc), 1);

        assert!(!app.is_searching());
        assert!(!app.should_quit);
    }

    #[test]
    fn esc_quits_when_search_query_is_empty() {
        let mut app = App::new(vec![session("one")], None);

        handle_key(&mut app, key(KeyCode::Char('o')), 1);
        handle_key(&mut app, key(KeyCode::Backspace), 1);
        handle_key(&mut app, key(KeyCode::Esc), 1);

        assert!(app.should_quit);
    }

    #[test]
    fn backspace_edits_search_query() {
        let mut app = App::new(vec![session("frontend")], None);

        handle_key(&mut app, key(KeyCode::Char('f')), 1);
        handle_key(&mut app, key(KeyCode::Backspace), 1);

        assert_eq!(app.search_text(), Some(""));
    }

    fn type_query(app: &mut App, text: &str) {
        for ch in text.chars() {
            handle_key(app, key(KeyCode::Char(ch)), 1);
        }
    }

    #[test]
    fn ctrl_w_deletes_previous_word_from_search_query() {
        let mut app = App::new(vec![session("frontend")], None);

        type_query(&mut app, "api dev ");
        handle_key(
            &mut app,
            KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL),
            1,
        );

        assert_eq!(app.search_text(), Some("api "));
    }

    #[test]
    fn ctrl_u_clears_search_query_but_keeps_searching() {
        let mut app = App::new(vec![session("frontend")], None);

        type_query(&mut app, "api dev");
        handle_key(
            &mut app,
            KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
            1,
        );

        assert_eq!(app.search_text(), Some(""));
        assert!(app.is_searching());
    }

    #[test]
    fn horizontal_navigation_clamps_at_row_edges() {
        let mut app = App::new(
            vec![
                session("one"),
                session("two"),
                session("three"),
                session("four"),
            ],
            None,
        );
        app.selected_index = 2;

        handle_key(&mut app, key(KeyCode::Right), 3);
        assert_eq!(app.selected_index, 2);

        app.selected_index = 3;
        handle_key(&mut app, key(KeyCode::Left), 3);
        assert_eq!(app.selected_index, 3);
    }
}
