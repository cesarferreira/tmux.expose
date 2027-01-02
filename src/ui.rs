use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap},
};

use crate::model::{AgentStatus, App, LayoutMode, Session, WindowPreview};

pub const MIN_CARD_WIDTH: u16 = 32;
pub const MIN_CARD_HEIGHT: u16 = 10;
const CARD_GAP: u16 = 2;
const FOOTER_HEIGHT: u16 = 1;
const MIN_LIST_WIDTH: u16 = 24;
const MAX_LIST_WIDTH: u16 = 40;
/// Below this, a preview beside the list would be too narrow to read.
const MIN_WIDTH_FOR_LIST_PREVIEW: u16 = 56;

/// Colors used to highlight session cards by state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CardColors {
    /// The currently selected card (title + border).
    pub selected: Color,
    /// The session you are currently attached to (title + border).
    pub attached: Color,
    /// Every other card (title only; the border stays dimmed).
    pub inactive: Color,
    /// A session with a pane blocked on you (e.g. a permission prompt).
    pub attention: Color,
    /// A session where an agent's turn just ended — it's idle on you.
    pub waiting: Color,
    /// A session with an agent still actively running.
    pub working: Color,
}

impl Default for CardColors {
    fn default() -> Self {
        Self {
            selected: Color::Yellow,
            attached: Color::Green,
            inactive: Color::White,
            attention: Color::Rgb(255, 85, 85),
            waiting: Color::Rgb(255, 184, 108),
            working: Color::Rgb(139, 233, 253),
        }
    }
}

fn agent_status_color(status: AgentStatus, colors: CardColors) -> Color {
    match status {
        AgentStatus::Attention => colors.attention,
        AgentStatus::Waiting => colors.waiting,
        AgentStatus::Working => colors.working,
    }
}

fn agent_status_icon(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::Attention => "‼",
        AgentStatus::Waiting => "⏳",
        AgentStatus::Working => "⚙",
    }
}

fn agent_status_word(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::Attention => "needs you",
        AgentStatus::Waiting => "awaiting reply",
        AgentStatus::Working => "working",
    }
}

fn agent_status_count(status: AgentStatus, counts: crate::model::AgentPaneCounts) -> u32 {
    match status {
        AgentStatus::Attention => counts.attention,
        AgentStatus::Waiting => counts.waiting,
        AgentStatus::Working => counts.working,
    }
}

/// The bottom-border badge text for a session's agent status. A glyph alone
/// (or a bare count like "⏳2") is a gamble — it depends on the terminal
/// font rendering that character, and tells you nothing if it doesn't. So
/// the status that actually matters — whichever one is worst, since that's
/// what set the card's color and sort position — always gets spelled out
/// in words. Other statuses present on other panes stay compact (e.g.
/// "‼ needs you · ⏳2 · ⚙1") since they're supporting context, not the
/// thing you need to read at a glance.
fn agent_status_label(session: &Session) -> Option<String> {
    let counts = session.agent_pane_counts;
    let worst = session.agent_status?;
    if counts.total() == 0 {
        return None;
    }

    let worst_count = agent_status_count(worst, counts);
    let worst_label = if worst_count > 1 {
        format!(
            "{}{} {}",
            agent_status_icon(worst),
            worst_count,
            agent_status_word(worst)
        )
    } else {
        format!("{} {}", agent_status_icon(worst), agent_status_word(worst))
    };

    if counts.total() == 1 {
        return Some(worst_label);
    }

    let mut parts = vec![worst_label];
    for status in [
        AgentStatus::Attention,
        AgentStatus::Waiting,
        AgentStatus::Working,
    ] {
        if status == worst {
            continue;
        }
        let count = agent_status_count(status, counts);
        if count > 0 {
            parts.push(format!("{}{}", agent_status_icon(status), count));
        }
    }
    Some(parts.join(" · "))
}

fn agent_status_span(session: &Session, colors: CardColors) -> Option<Span<'static>> {
    let label = agent_status_label(session)?;
    let color = agent_status_color(session.agent_status?, colors);
    Some(Span::styled(
        format!(" {label} "),
        Style::default().fg(color).add_modifier(Modifier::BOLD),
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridLayout {
    pub columns: usize,
    pub rows: usize,
    pub cards: Vec<Rect>,
}

pub fn render(
    frame: &mut Frame<'_>,
    app: &App,
    colors: CardColors,
    min_card_width: Option<u16>,
    forced_columns: Option<usize>,
) {
    let area = frame.area();
    frame.render_widget(Clear, area);

    if area.width < 20 || area.height < 6 {
        render_centered_message(frame, area, "Terminal too small");
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(FOOTER_HEIGHT)])
        .split(area);

    if let Some(error) = &app.error {
        render_centered_message(frame, chunks[0], error);
    } else if app.sessions.is_empty() {
        render_centered_message(
            frame,
            chunks[0],
            "No tmux sessions found.\nPress q or Esc to quit.",
        );
    } else if app.visible_session_count() == 0 {
        render_centered_message(frame, chunks[0], "No matching sessions");
    } else if app.layout == LayoutMode::List {
        render_list(frame, app, colors, chunks[0]);
    } else {
        render_grid(
            frame,
            app,
            colors,
            chunks[0],
            min_card_width,
            forced_columns,
        );
    }

    let footer = Paragraph::new(footer_hint_line(
        app.search_text(),
        app.vim_keys,
        app.is_searching(),
        app.layout,
    ));
    frame.render_widget(footer, chunks[1]);
}

/// Splits the list layout into the session list and, when there's room, the
/// preview pane.
fn list_areas(area: Rect) -> (Rect, Option<Rect>) {
    if area.width < MIN_WIDTH_FOR_LIST_PREVIEW {
        return (area, None);
    }

    let list_width = (area.width / 4).clamp(MIN_LIST_WIDTH, MAX_LIST_WIDTH);
    let list = Rect {
        width: list_width,
        ..area
    };
    let preview = Rect {
        x: area.x + list_width,
        width: area.width - list_width,
        ..area
    };
    (list, Some(preview))
}

fn list_rows_area(list: Rect) -> Rect {
    Block::default().borders(Borders::ALL).inner(list)
}

/// Index of the first visible row. Keeps the selection centered until either
/// end of the list is reached. Derived purely from the selection so drawing
/// and mouse hit-testing always agree.
fn list_scroll_offset(selected: usize, count: usize, height: usize) -> usize {
    selected
        .saturating_sub(height / 2)
        .min(count.saturating_sub(height))
}

/// The visible session at a screen position in the list layout.
pub fn list_index_at(app: &App, area: Rect, column: u16, row: u16) -> Option<usize> {
    let rows = list_rows_area(list_areas(area).0);
    if !rows.contains(Position::new(column, row)) {
        return None;
    }

    let count = app.visible_session_count();
    let offset = list_scroll_offset(app.selected_index, count, rows.height as usize);
    let index = offset + (row - rows.y) as usize;
    (index < count).then_some(index)
}

fn render_list(frame: &mut Frame<'_>, app: &App, colors: CardColors, area: Rect) {
    let (list_area, preview_area) = list_areas(area);
    let rows_area = list_rows_area(list_area);
    let height = rows_area.height as usize;
    let sessions = app.visible_sessions();
    let is_current = |session: &Session| {
        session.attached && app.current_session_name.as_deref() == Some(session.name.as_str())
    };

    let rows: Vec<Line<'_>> = sessions
        .iter()
        .enumerate()
        .skip(list_scroll_offset(
            app.selected_index,
            sessions.len(),
            height,
        ))
        .take(height)
        .map(|(index, session)| {
            list_row(
                session,
                index == app.selected_index,
                is_current(session),
                colors,
                rows_area.width as usize,
            )
        })
        .collect();

    let block = Block::default()
        .title(" Sessions ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));
    frame.render_widget(Paragraph::new(rows).block(block), list_area);

    if let Some(preview_area) = preview_area
        && let Some(session) = app.selected_session()
    {
        // Not drawn as selected: the list shows the selection, which leaves
        // the border free to show the session's agent status.
        let window = app
            .window_preview
            .as_ref()
            .filter(|window| window.session_id == session.id && window.panes.len() > 1);
        render_session(
            frame,
            session,
            window,
            false,
            is_current(session),
            colors,
            preview_area,
        );
    }
}

fn list_row(
    session: &Session,
    selected: bool,
    current_attached: bool,
    colors: CardColors,
    width: usize,
) -> Line<'static> {
    let marker = Span::styled(
        if selected { "▸ " } else { "  " },
        Style::default().fg(colors.selected),
    );
    let badge = session.agent_status.map(|status| {
        Span::styled(
            format!(" {} ", agent_status_icon(status)),
            Style::default()
                .fg(agent_status_color(status, colors))
                .add_modifier(Modifier::BOLD),
        )
    });

    let badge_width = badge.as_ref().map_or(0, Span::width);
    let name_width = width.saturating_sub(marker.width() + badge_width);
    let name = Span::styled(
        truncate(&session.name, name_width),
        card_title_style(selected, current_attached, colors),
    );
    let gap = " ".repeat(name_width.saturating_sub(name.width()));

    let mut spans = vec![marker, name, Span::raw(gap)];
    spans.extend(badge);
    Line::from(spans)
}

pub fn render_grid(
    frame: &mut Frame<'_>,
    app: &App,
    colors: CardColors,
    area: Rect,
    min_card_width: Option<u16>,
    forced_columns: Option<usize>,
) {
    let sessions = app.visible_sessions();
    let grid = calculate_grid(area, sessions.len(), min_card_width, forced_columns);

    for (index, card_area) in grid.cards.iter().enumerate() {
        if let Some(session) = sessions.get(index) {
            let current_attached = session.attached
                && app.current_session_name.as_deref() == Some(session.name.as_str());
            render_card(
                frame,
                session,
                index == app.selected_index,
                current_attached,
                colors,
                *card_area,
            );
        }
    }
}

pub fn render_card(
    frame: &mut Frame<'_>,
    session: &Session,
    selected: bool,
    current_attached: bool,
    colors: CardColors,
    area: Rect,
) {
    render_session(
        frame,
        session,
        None,
        selected,
        current_attached,
        colors,
        area,
    );
}

/// A session's card. Shows its active pane, or all panes of `window` if given.
fn render_session(
    frame: &mut Frame<'_>,
    session: &Session,
    window: Option<&WindowPreview>,
    selected: bool,
    current_attached: bool,
    colors: CardColors,
    area: Rect,
) {
    let title = format!(
        " {} ",
        truncate(&session.name, area.width.saturating_sub(12) as usize)
    );
    let mut bottom_spans = vec![session_status_span(session.attached)];
    if let Some(badge) = agent_status_span(session, colors) {
        bottom_spans.push(badge);
    }
    let block = Block::default()
        .title(Span::styled(
            title,
            card_title_style(selected, current_attached, colors),
        ))
        .title_bottom(Line::from(bottom_spans))
        .borders(Borders::ALL)
        .border_type(if selected {
            BorderType::Double
        } else {
            BorderType::Plain
        })
        .border_style(card_border_style(
            selected,
            current_attached,
            session.agent_status,
            colors,
        ));

    let preview_height = area.height.saturating_sub(5) as usize;
    let mut lines = Vec::new();
    let window_name = session.current_window.as_deref().unwrap_or("unknown");
    lines.push(Line::from(vec![Span::styled(
        format!("{} · {} windows", window_name, session.window_count),
        Style::default().fg(Color::Cyan),
    )]));
    lines.push(Line::from(""));

    if window.is_some() {
        // Drawn over the card below.
    } else if session.preview_error.is_some() {
        lines.push(Line::from(Span::styled(
            "Preview unavailable",
            Style::default().fg(Color::Red),
        )));
    } else if session.preview.is_empty() {
        lines.push(Line::from(Span::styled(
            "No visible content",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        let start = session.preview.len().saturating_sub(preview_height);
        for line in session.preview.iter().skip(start) {
            let line = truncate_ansi(line, area.width.saturating_sub(4) as usize);
            lines.push(ansi_to_line(&line));
        }
    }

    let paragraph = Paragraph::new(lines)
        .block(block)
        .wrap(Wrap { trim: false })
        .style(if selected {
            Style::default().fg(Color::White)
        } else {
            Style::default()
        });

    frame.render_widget(paragraph, area);

    if let Some(window) = window {
        // Inside the border, below the two header lines.
        let panes_area = Rect {
            x: area.x + 1,
            y: area.y + 3,
            width: area.width.saturating_sub(2),
            height: area.height.saturating_sub(4),
        };
        render_panes(frame, window, panes_area);
    }
}

/// Draws a window's panes in their real arrangement, scaled to `area`. Text
/// can't shrink, so each pane shows the bottom left of its contents.
fn render_panes(frame: &mut Frame<'_>, window: &WindowPreview, area: Rect) {
    if area.is_empty() || window.width == 0 || window.height == 0 {
        return;
    }

    let scale = |value: u16, from: u16, to: u16| {
        (u32::from(value.min(from)) * u32::from(to) / u32::from(from)) as u16
    };
    // One extra row and column on each side saves bounds checks below.
    let mut borders = vec![vec![false; area.width as usize + 2]; area.height as usize + 2];

    for pane in &window.panes {
        // The cell after a pane is its separator. Counting it as part of the
        // pane makes neighbours share an edge, so rounding never leaves gaps.
        let right = pane.left + pane.width;
        let bottom = pane.top + pane.height;
        let has_right_border = right < window.width;
        let has_bottom_border = bottom < window.height;
        let x0 = scale(pane.left, window.width, area.width);
        let y0 = scale(pane.top, window.height, area.height);
        let x1 = scale(right + 1, window.width, area.width);
        let y1 = scale(bottom + 1, window.height, area.height);

        if has_right_border && x1 > x0 {
            for y in y0..y1 {
                borders[y as usize + 1][x1 as usize] = true;
            }
        }
        if has_bottom_border && y1 > y0 {
            for x in x0..x1 {
                borders[y1 as usize][x as usize + 1] = true;
            }
        }

        let text_area = Rect {
            x: area.x + x0,
            y: area.y + y0,
            width: (x1 - x0).saturating_sub(u16::from(has_right_border)),
            height: (y1 - y0).saturating_sub(u16::from(has_bottom_border)),
        };
        let start = pane.lines.len().saturating_sub(text_area.height as usize);
        let lines: Vec<Line<'_>> = pane.lines[start..]
            .iter()
            .map(|line| ansi_to_line(&truncate_ansi(line, text_area.width as usize)))
            .collect();
        frame.render_widget(Paragraph::new(lines), text_area);
    }

    let style = Style::default().fg(Color::DarkGray);
    for y in 1..=area.height as usize {
        for x in 1..=area.width as usize {
            if !borders[y][x] {
                continue;
            }
            let symbol = border_symbol(
                borders[y - 1][x],
                borders[y + 1][x],
                borders[y][x - 1],
                borders[y][x + 1],
            );
            let position = (area.x + x as u16 - 1, area.y + y as u16 - 1);
            frame.buffer_mut()[position]
                .set_symbol(symbol)
                .set_style(style);
        }
    }
}

/// The line-drawing character joining the neighbours that are also borders.
fn border_symbol(up: bool, down: bool, left: bool, right: bool) -> &'static str {
    match (up, down, left, right) {
        (true, true, true, true) => "┼",
        (true, true, true, false) => "┤",
        (true, true, false, true) => "├",
        (true, false, true, true) => "┴",
        (false, true, true, true) => "┬",
        (true, false, true, false) => "┘",
        (true, false, false, true) => "└",
        (false, true, true, false) => "┐",
        (false, true, false, true) => "┌",
        (false, false, _, _) => "─",
        _ => "│",
    }
}

fn card_title_style(selected: bool, current_attached: bool, colors: CardColors) -> Style {
    if selected {
        Style::default()
            .fg(colors.selected)
            .add_modifier(Modifier::BOLD)
    } else if current_attached {
        Style::default()
            .fg(colors.attached)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(colors.inactive)
            .add_modifier(Modifier::BOLD)
    }
}

fn card_border_style(
    selected: bool,
    current_attached: bool,
    agent_status: Option<AgentStatus>,
    colors: CardColors,
) -> Style {
    if selected {
        Style::default()
            .fg(colors.selected)
            .add_modifier(Modifier::BOLD)
    } else if current_attached {
        Style::default().fg(colors.attached)
    } else if let Some(status) = agent_status {
        Style::default().fg(agent_status_color(status, colors))
    } else {
        Style::default().fg(Color::DarkGray)
    }
}

fn session_status_span(attached: bool) -> Span<'static> {
    if attached {
        Span::styled(
            " attached ",
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Span::styled(" detached ", Style::default().fg(Color::DarkGray))
    }
}

fn footer_hint_line(
    search_query: Option<&str>,
    vim_keys: bool,
    editing: bool,
    layout: LayoutMode,
) -> Line<'static> {
    let (arrows, vim_moves) = match layout {
        LayoutMode::Grid => ("↑/↓/←/→", "hjkl"),
        LayoutMode::List => ("↑/↓", "j/k"),
    };
    match (vim_keys, editing, search_query) {
        // Vim SEARCH mode: typing filters; Esc commits it as a filter and
        // drops into NORMAL mode instead of discarding it.
        (true, true, Some(query)) => Line::from(vec![
            Span::styled(format!("Search: {query}"), Style::default().fg(Color::Cyan)),
            hint_text(" · type to filter · "),
            hint_key("Backspace"),
            hint_text(" to edit · "),
            hint_key("Enter"),
            hint_text(" to switch · "),
            hint_key("Esc"),
            hint_text(" to browse results"),
        ]),
        // Vim NORMAL mode with a filter committed from SEARCH mode: hjkl
        // still moves over the filtered results; Esc clears the filter
        // (a second Esc then quits, same as `q` always does in one).
        (true, false, Some(query)) => Line::from(vec![
            Span::styled(format!("Filter: {query}"), Style::default().fg(Color::Cyan)),
            hint_text(" · "),
            hint_key(vim_moves),
            hint_text(" to move · "),
            hint_key("/"),
            hint_text(" to edit · "),
            hint_key("Enter"),
            hint_text(" to switch · "),
            hint_key("Esc"),
            hint_text(" to clear · "),
            hint_key("q"),
            hint_text(" to quit"),
        ]),
        // Vim NORMAL mode: hjkl/arrows move, `/` searches.
        (true, _, None) => Line::from(vec![
            hint_key(vim_moves),
            hint_text(" to move · "),
            hint_key("/"),
            hint_text(" to search · "),
            hint_key("Enter"),
            hint_text(" to switch · "),
            hint_key("q/Esc"),
            hint_text(" to quit"),
        ]),
        (false, _, Some(query)) => Line::from(vec![
            Span::styled(format!("Search: {query}"), Style::default().fg(Color::Cyan)),
            hint_text(" · type to filter · "),
            hint_key("Backspace"),
            hint_text(" to edit · "),
            hint_key(arrows),
            hint_text(" to move · "),
            hint_key("Enter"),
            hint_text(" to switch · "),
            hint_key("Esc"),
            hint_text(" to clear"),
        ]),
        (false, _, None) => Line::from(vec![
            hint_text("type to filter · "),
            hint_key(arrows),
            hint_text(" to move · "),
            hint_key("Enter"),
            hint_text(" to switch · "),
            hint_key("Esc/Ctrl-C"),
            hint_text(" to quit"),
        ]),
    }
}

fn hint_key(value: &'static str) -> Span<'static> {
    Span::styled(
        value,
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
    )
}

fn hint_text(value: &'static str) -> Span<'static> {
    Span::styled(value, Style::default().fg(Color::DarkGray))
}

pub fn calculate_grid(
    area: Rect,
    item_count: usize,
    min_card_width: Option<u16>,
    forced_columns: Option<usize>,
) -> GridLayout {
    if item_count == 0 || area.width == 0 || area.height == 0 {
        return GridLayout {
            columns: 1,
            rows: 0,
            cards: Vec::new(),
        };
    }

    let columns = forced_columns
        .unwrap_or_else(|| calculate_automatic_columns(area, item_count, min_card_width))
        .min(item_count)
        .min(u16::MAX as usize)
        .max(1);
    let rows = item_count.div_ceil(columns);
    let total_gap_width = CARD_GAP.saturating_mul(columns.saturating_sub(1) as u16);
    let usable_width = area
        .width
        .saturating_sub(total_gap_width)
        .max(columns as u16);
    let base_card_width = usable_width / columns as u16;
    let extra_width = usable_width % columns as u16;
    let total_gap_height = CARD_GAP.saturating_mul(rows.saturating_sub(1) as u16);
    let usable_height = area
        .height
        .saturating_sub(total_gap_height)
        .max(rows as u16);
    let base_card_height = usable_height / rows as u16;
    let extra_height = usable_height % rows as u16;

    let mut cards = Vec::with_capacity(item_count);
    for index in 0..item_count {
        let col = index % columns;
        let row = index / columns;
        let card_width = base_card_width + u16::from((col as u16) < extra_width);
        let card_height = base_card_height + u16::from((row as u16) < extra_height);
        let x_offset = (0..col)
            .map(|previous_col| base_card_width + u16::from((previous_col as u16) < extra_width))
            .sum::<u16>()
            + CARD_GAP.saturating_mul(col as u16);
        let y_offset = (0..row)
            .map(|previous_row| base_card_height + u16::from((previous_row as u16) < extra_height))
            .sum::<u16>()
            + CARD_GAP.saturating_mul(row as u16);
        cards.push(Rect::new(
            area.x + x_offset,
            area.y + y_offset,
            card_width,
            card_height,
        ));
    }

    GridLayout {
        columns,
        rows,
        cards,
    }
}

fn calculate_automatic_columns(
    area: Rect,
    item_count: usize,
    min_card_width: Option<u16>,
) -> usize {
    if let Some(min_card_width) = min_card_width {
        return (area.width.saturating_add(CARD_GAP)
            / min_card_width.max(1).saturating_add(CARD_GAP))
        .max(1) as usize;
    }

    (1..=item_count.min(u16::MAX as usize))
        .min_by_key(|columns| {
            let rows = item_count.div_ceil(*columns);
            let empty_slots = columns.saturating_mul(rows).saturating_sub(item_count);
            let single_axis_penalty = usize::from(item_count > 2 && (*columns == 1 || rows == 1));
            let card_width = area
                .width
                .saturating_sub(CARD_GAP.saturating_mul(columns.saturating_sub(1) as u16))
                .checked_div(*columns as u16)
                .unwrap_or(area.width);
            let card_height = area
                .height
                .saturating_sub(CARD_GAP.saturating_mul(rows.saturating_sub(1) as u16))
                .checked_div(rows as u16)
                .unwrap_or(area.height);

            let aspect_penalty = u32::from(card_width)
                .saturating_mul(10)
                .abs_diff(u32::from(card_height).saturating_mul(16));
            let area = u32::from(card_width) * u32::from(card_height);
            (
                single_axis_penalty,
                empty_slots,
                aspect_penalty,
                std::cmp::Reverse(area),
            )
        })
        .unwrap_or(1)
}

fn render_centered_message(frame: &mut Frame<'_>, area: Rect, message: &str) {
    let paragraph = Paragraph::new(message)
        .style(Style::default().fg(Color::Gray))
        .alignment(ratatui::layout::Alignment::Center)
        .wrap(Wrap { trim: true });
    frame.render_widget(paragraph, area);
}

fn truncate(value: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }

    let mut output = String::new();
    for ch in value.chars() {
        output.push(ch);
        // Terminal columns, not characters: CJK and emoji take two.
        if Span::raw(output.as_str()).width() > max_width {
            output.pop();
            break;
        }
    }
    output
}

fn truncate_ansi(value: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }

    let mut output = String::new();
    let mut visible_width = 0;
    let mut chars = value.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' && chars.peek() == Some(&'[') {
            output.push(ch);
            output.push(chars.next().unwrap());
            for next in chars.by_ref() {
                output.push(next);
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
            continue;
        }

        if visible_width == max_width {
            break;
        }

        output.push(ch);
        visible_width += 1;
    }

    output
}

fn ansi_to_line(value: &str) -> Line<'static> {
    let mut spans = Vec::new();
    let mut buffer = String::new();
    let mut style = Style::default();
    let mut chars = value.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            let mut sequence = String::new();
            let mut is_sgr = false;
            for next in chars.by_ref() {
                if next == 'm' {
                    is_sgr = true;
                    break;
                }
                if ('@'..='~').contains(&next) {
                    break;
                }
                sequence.push(next);
            }

            if is_sgr {
                flush_span(&mut spans, &mut buffer, style);
                apply_sgr(&sequence, &mut style);
            }
        } else {
            buffer.push(ch);
        }
    }

    flush_span(&mut spans, &mut buffer, style);
    Line::from(spans)
}

fn flush_span(spans: &mut Vec<Span<'static>>, buffer: &mut String, style: Style) {
    if !buffer.is_empty() {
        spans.push(Span::styled(std::mem::take(buffer), style));
    }
}

fn apply_sgr(sequence: &str, style: &mut Style) {
    let params: Vec<u16> = if sequence.is_empty() {
        vec![0]
    } else {
        sequence
            .split(';')
            .map(|part| part.parse::<u16>().unwrap_or(0))
            .collect()
    };
    let mut index = 0;

    while index < params.len() {
        match params[index] {
            0 => *style = Style::default(),
            1 => *style = style.add_modifier(Modifier::BOLD),
            3 => *style = style.add_modifier(Modifier::ITALIC),
            4 => *style = style.add_modifier(Modifier::UNDERLINED),
            22 => *style = style.remove_modifier(Modifier::BOLD),
            23 => *style = style.remove_modifier(Modifier::ITALIC),
            24 => *style = style.remove_modifier(Modifier::UNDERLINED),
            30..=37 => *style = style.fg(ansi_color(params[index] - 30, false)),
            39 => style.fg = None,
            40..=47 => *style = style.bg(ansi_color(params[index] - 40, false)),
            49 => style.bg = None,
            90..=97 => *style = style.fg(ansi_color(params[index] - 90, true)),
            100..=107 => *style = style.bg(ansi_color(params[index] - 100, true)),
            38 | 48 => {
                let is_fg = params[index] == 38;
                if params.get(index + 1) == Some(&5) {
                    if let Some(color) = params
                        .get(index + 2)
                        .and_then(|value| u8::try_from(*value).ok())
                    {
                        if is_fg {
                            *style = style.fg(Color::Indexed(color));
                        } else {
                            *style = style.bg(Color::Indexed(color));
                        }
                    }
                    index += 2;
                } else if params.get(index + 1) == Some(&2) {
                    let rgb = params.get(index + 2..index + 5).and_then(|values| {
                        values
                            .iter()
                            .map(|value| u8::try_from(*value).ok())
                            .collect::<Option<Vec<_>>>()
                    });
                    if let Some(rgb) = rgb {
                        let color = Color::Rgb(rgb[0], rgb[1], rgb[2]);
                        if is_fg {
                            *style = style.fg(color);
                        } else {
                            *style = style.bg(color);
                        }
                    }
                    index += 4;
                }
            }
            _ => {}
        }
        index += 1;
    }
}

fn ansi_color(index: u16, bright: bool) -> Color {
    match (index, bright) {
        (0, false) => Color::Black,
        (1, false) => Color::Red,
        (2, false) => Color::Green,
        (3, false) => Color::Yellow,
        (4, false) => Color::Blue,
        (5, false) => Color::Magenta,
        (6, false) => Color::Cyan,
        (7, false) => Color::Gray,
        (0, true) => Color::DarkGray,
        (1, true) => Color::LightRed,
        (2, true) => Color::LightGreen,
        (3, true) => Color::LightYellow,
        (4, true) => Color::LightBlue,
        (5, true) => Color::LightMagenta,
        (6, true) => Color::LightCyan,
        (7, true) => Color::White,
        _ => Color::Reset,
    }
}

#[cfg(test)]
mod tests {
    use ratatui::layout::Rect;

    use crate::model::PanePreview;

    use super::*;

    #[test]
    fn grid_fits_default_cards_to_available_screen_space() {
        let grid = calculate_grid(Rect::new(0, 0, 100, 30), 8, None, None);

        assert_eq!(grid.columns, 4);
        assert_eq!(grid.rows, 2);
        assert_eq!(grid.cards.len(), 8);
        assert_eq!(grid.cards[0].width, 24);
        assert_eq!(grid.cards[0].height, 14);
        assert_eq!(grid.cards[3].x + grid.cards[3].width, 100);
    }

    #[test]
    fn grid_keeps_wide_screens_balanced_by_default() {
        let grid = calculate_grid(Rect::new(0, 0, 240, 60), 9, None, None);

        assert_eq!(grid.columns, 3);
        assert_eq!(grid.rows, 3);
        assert!(grid.cards[0].width > grid.cards[0].height);
    }

    #[test]
    fn grid_prefers_complete_rows_when_space_is_available() {
        let grid = calculate_grid(Rect::new(0, 0, 240, 60), 6, None, None);

        assert_eq!(grid.columns, 3);
        assert_eq!(grid.rows, 2);
        assert_eq!(grid.cards.len(), 6);
        assert_eq!(grid.cards[5].x + grid.cards[5].width, 240);
    }

    #[test]
    fn grid_prefers_fewer_empty_slots_when_rows_cannot_be_complete() {
        let grid = calculate_grid(Rect::new(0, 0, 240, 60), 7, None, None);

        assert_eq!(grid.columns, 4);
        assert_eq!(grid.rows, 2);
        assert_eq!(grid.cards.len(), 7);
    }

    #[test]
    fn thumbnail_width_uses_as_many_min_width_columns_as_fit() {
        let grid = calculate_grid(Rect::new(0, 0, 100, 30), 6, Some(MIN_CARD_WIDTH), None);

        assert_eq!(grid.columns, 3);
        assert_eq!(grid.rows, 2);
        assert_eq!(grid.cards.len(), 6);
        assert!(grid.cards[0].width >= MIN_CARD_WIDTH);
    }

    #[test]
    fn grid_always_has_one_column_for_narrow_terminals() {
        let grid = calculate_grid(Rect::new(0, 0, 20, 30), 2, None, None);

        assert_eq!(grid.columns, 1);
        assert_eq!(grid.rows, 2);
        assert_eq!(grid.cards.len(), 2);
    }

    #[test]
    fn custom_min_card_width_makes_automatic_cards_larger() {
        let grid = calculate_grid(Rect::new(0, 0, 100, 30), 6, Some(50), None);

        assert_eq!(grid.columns, 1);
        assert_eq!(grid.cards[0].width, 100);
    }

    #[test]
    fn forced_columns_override_automatic_width_calculation() {
        let grid = calculate_grid(Rect::new(0, 0, 100, 30), 6, Some(50), Some(3));

        assert_eq!(grid.columns, 3);
        assert_eq!(grid.rows, 2);
    }

    #[test]
    fn attached_status_is_highlighted() {
        let span = session_status_span(true);

        assert_eq!(span.content, " attached ");
        assert_eq!(span.style.fg, Some(Color::Green));
        assert!(span.style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn detached_status_stays_muted() {
        let span = session_status_span(false);

        assert_eq!(span.content, " detached ");
        assert_eq!(span.style.fg, Some(Color::DarkGray));
        assert!(!span.style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn selected_session_title_is_yellow_and_bold() {
        let style = card_title_style(true, false, CardColors::default());

        assert_eq!(style.fg, Some(Color::Yellow));
        assert!(style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn current_attached_session_title_is_green_and_bold() {
        let style = card_title_style(false, true, CardColors::default());

        assert_eq!(style.fg, Some(Color::Green));
        assert!(style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn other_session_titles_are_white_and_bold() {
        let style = card_title_style(false, false, CardColors::default());

        assert_eq!(style.fg, Some(Color::White));
        assert!(style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn current_attached_session_border_is_green_when_not_selected() {
        let style = card_border_style(false, true, None, CardColors::default());

        assert_eq!(style.fg, Some(Color::Green));
        assert!(!style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn selected_session_border_stays_yellow_and_bold() {
        let style = card_border_style(true, true, None, CardColors::default());

        assert_eq!(style.fg, Some(Color::Yellow));
        assert!(style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn custom_colors_override_card_styles() {
        let colors = CardColors {
            selected: Color::Magenta,
            attached: Color::Blue,
            inactive: Color::Cyan,
            attention: Color::Red,
            waiting: Color::LightYellow,
            working: Color::LightCyan,
        };

        assert_eq!(
            card_title_style(true, false, colors).fg,
            Some(Color::Magenta)
        );
        assert_eq!(
            card_border_style(true, false, None, colors).fg,
            Some(Color::Magenta)
        );
        assert_eq!(card_title_style(false, true, colors).fg, Some(Color::Blue));
        assert_eq!(
            card_border_style(false, true, None, colors).fg,
            Some(Color::Blue)
        );
        assert_eq!(card_title_style(false, false, colors).fg, Some(Color::Cyan));
        // Unselected, unattached, no-agent border stays dimmed regardless of
        // the configured color.
        assert_eq!(
            card_border_style(false, false, None, colors).fg,
            Some(Color::DarkGray)
        );
    }

    #[test]
    fn agent_status_colors_take_priority_over_dimmed_default_border() {
        let colors = CardColors::default();

        assert_eq!(
            card_border_style(false, false, Some(AgentStatus::Attention), colors).fg,
            Some(colors.attention)
        );
        assert_eq!(
            card_border_style(false, false, Some(AgentStatus::Waiting), colors).fg,
            Some(colors.waiting)
        );
        assert_eq!(
            card_border_style(false, false, Some(AgentStatus::Working), colors).fg,
            Some(colors.working)
        );
    }

    #[test]
    fn selection_and_attachment_still_outrank_agent_status_color() {
        let colors = CardColors::default();

        assert_eq!(
            card_border_style(true, false, Some(AgentStatus::Attention), colors).fg,
            Some(colors.selected)
        );
        assert_eq!(
            card_border_style(false, true, Some(AgentStatus::Attention), colors).fg,
            Some(colors.attached)
        );
    }

    #[test]
    fn single_pane_agent_status_renders_a_plain_label() {
        let mut session = test_session("dev");
        session.agent_status = Some(AgentStatus::Waiting);
        session.agent_pane_counts = crate::model::AgentPaneCounts {
            waiting: 1,
            ..Default::default()
        };

        assert_eq!(
            agent_status_label(&session),
            Some("⏳ awaiting reply".to_string())
        );
    }

    #[test]
    fn multi_pane_agent_status_spells_out_the_worst_status_and_counts_the_rest() {
        let mut session = test_session("dev");
        session.agent_status = Some(AgentStatus::Attention);
        session.agent_pane_counts = crate::model::AgentPaneCounts {
            working: 1,
            waiting: 2,
            attention: 1,
        };

        assert_eq!(
            agent_status_label(&session),
            Some("‼ needs you · ⏳2 · ⚙1".to_string())
        );
    }

    #[test]
    fn multi_pane_agent_status_shows_a_count_on_the_worst_status_too_when_it_has_more_than_one() {
        let mut session = test_session("dev");
        session.agent_status = Some(AgentStatus::Attention);
        session.agent_pane_counts = crate::model::AgentPaneCounts {
            working: 0,
            waiting: 1,
            attention: 2,
        };

        assert_eq!(
            agent_status_label(&session),
            Some("‼2 needs you · ⏳1".to_string())
        );
    }

    #[test]
    fn no_agent_pane_status_renders_no_label() {
        let session = test_session("dev");

        assert_eq!(agent_status_label(&session), None);
    }

    fn test_session(name: &str) -> Session {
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

    fn rendered_list(app: &mut App, width: u16, height: u16) -> String {
        app.layout = LayoutMode::List;
        let backend = ratatui::backend::TestBackend::new(width, height);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render(frame, app, CardColors::default(), None, None))
            .unwrap();
        terminal.backend().to_string()
    }

    fn session_with_preview(name: &str, preview: &str) -> Session {
        let mut session = test_session(name);
        session.preview = vec![preview.to_string()];
        session
    }

    #[test]
    fn list_previews_only_the_selected_session_and_follows_it() {
        let mut app = App::new(
            vec![
                session_with_preview("one", "first output"),
                session_with_preview("two", "second output"),
            ],
            None,
        );

        let text = rendered_list(&mut app, 100, 20);
        assert!(text.contains("▸ one"));
        assert!(text.contains("first output"));
        assert!(!text.contains("second output"));

        app.move_down(1);
        let text = rendered_list(&mut app, 100, 20);
        assert!(text.contains("▸ two"));
        assert!(text.contains("second output"));
        assert!(!text.contains("first output"));
    }

    fn pane(left: u16, top: u16, width: u16, height: u16, text: &str) -> PanePreview {
        PanePreview {
            left,
            top,
            width,
            height,
            lines: vec![text.to_string()],
        }
    }

    #[test]
    fn list_draws_every_pane_of_a_split_window() {
        let session = session_with_preview("one", "only the active pane");
        let mut app = App::new(vec![session], None);
        app.window_preview = Some(WindowPreview {
            session_id: app.sessions[0].id.clone(),
            width: 200,
            height: 50,
            panes: vec![
                pane(0, 0, 100, 50, "left"),
                pane(101, 0, 99, 25, "upper"),
                pane(101, 26, 99, 24, "lower"),
            ],
        });

        let text = rendered_list(&mut app, 100, 20);
        for expected in ["left", "upper", "lower", "├──"] {
            assert!(text.contains(expected), "{expected} missing from:\n{text}");
        }
        assert!(!text.contains("only the active pane"));

        // One belonging to another session must never show.
        app.window_preview.as_mut().unwrap().session_id = "$other".to_string();
        assert!(rendered_list(&mut app, 100, 20).contains("only the active pane"));
    }

    #[test]
    fn panes_survive_any_terminal_size() {
        let mut app = App::new(vec![test_session("one")], None);
        app.window_preview = Some(WindowPreview {
            session_id: app.sessions[0].id.clone(),
            width: 40,
            height: 12,
            panes: (0..10).map(|i| pane(i * 4, 0, 3, 12, "text")).collect(),
        });

        for width in 1..120 {
            for height in [1, 4, 5, 6, 7, 8, 12, 60] {
                rendered_list(&mut app, width, height);
            }
        }
    }

    #[test]
    fn list_drops_the_preview_on_narrow_terminals() {
        let mut app = App::new(vec![session_with_preview("one", "first output")], None);

        let text = rendered_list(&mut app, 40, 20);

        assert!(text.contains("▸ one"));
        assert!(!text.contains("first output"));
    }

    #[test]
    fn list_keeps_the_selection_visible_when_it_overflows() {
        let sessions = (0..50)
            .map(|index| test_session(&format!("session-{index}")))
            .collect();
        let mut app = App::new(sessions, None);

        for selected in [0, 25, 49] {
            app.selected_index = selected;
            let text = rendered_list(&mut app, 100, 12);
            assert!(text.contains(&format!("▸ session-{selected} ")));
        }
    }

    #[test]
    fn list_row_truncates_the_name_before_the_agent_badge() {
        let mut session = test_session("a-very-long-session-name");
        session.agent_status = Some(AgentStatus::Waiting);

        let row = list_row(&session, false, false, CardColors::default(), 16);

        assert_eq!(row.width(), 16);
        assert!(row.spans.last().unwrap().content.contains('⏳'));
    }

    #[test]
    fn list_row_keeps_the_badge_in_place_beside_a_double_width_name() {
        let mut session = test_session(&"界".repeat(20));
        session.agent_status = Some(AgentStatus::Waiting);

        let row = list_row(&session, false, false, CardColors::default(), 16);

        assert_eq!(row.width(), 16);
    }

    #[test]
    fn list_footer_only_offers_vertical_movement() {
        let default = footer_hint_line(None, false, false, LayoutMode::List).to_string();
        let vim = footer_hint_line(None, true, false, LayoutMode::List).to_string();

        assert!(default.contains("↑/↓ to move"));
        assert!(vim.contains("j/k to move"));
    }

    #[test]
    fn footer_highlights_shortcuts_only() {
        let line = footer_hint_line(None, false, false, LayoutMode::Grid);

        let shortcut_spans: Vec<&Span<'_>> = line
            .spans
            .iter()
            .filter(|span| span.style.fg == Some(Color::Yellow))
            .collect();
        let shortcut_text: Vec<&str> = shortcut_spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();

        assert_eq!(shortcut_text, vec!["↑/↓/←/→", "Enter", "Esc/Ctrl-C"]);
        assert!(
            shortcut_spans
                .iter()
                .all(|span| span.style.add_modifier.contains(Modifier::BOLD))
        );
        assert!(
            line.spans
                .iter()
                .filter(|span| span.style.fg != Some(Color::Yellow))
                .all(|span| span.style.fg == Some(Color::DarkGray))
        );
    }

    #[test]
    fn search_footer_highlights_search_shortcuts() {
        let line = footer_hint_line(Some("api"), false, true, LayoutMode::Grid);

        let shortcut_text: Vec<&str> = line
            .spans
            .iter()
            .filter(|span| span.style.fg == Some(Color::Yellow))
            .map(|span| span.content.as_ref())
            .collect();

        assert_eq!(shortcut_text, vec!["Backspace", "↑/↓/←/→", "Enter", "Esc"]);
        assert_eq!(line.spans[0].content, "Search: api");
        assert_eq!(line.spans[0].style.fg, Some(Color::Cyan));
    }

    #[test]
    fn vim_normal_footer_highlights_vim_shortcuts() {
        let line = footer_hint_line(None, true, false, LayoutMode::Grid);

        let shortcut_text: Vec<&str> = line
            .spans
            .iter()
            .filter(|span| span.style.fg == Some(Color::Yellow))
            .map(|span| span.content.as_ref())
            .collect();

        assert_eq!(shortcut_text, vec!["hjkl", "/", "Enter", "q/Esc"]);
    }

    #[test]
    fn vim_search_footer_offers_return_to_normal() {
        let line = footer_hint_line(Some("api"), true, true, LayoutMode::Grid);

        let shortcut_text: Vec<&str> = line
            .spans
            .iter()
            .filter(|span| span.style.fg == Some(Color::Yellow))
            .map(|span| span.content.as_ref())
            .collect();

        assert_eq!(shortcut_text, vec!["Backspace", "Enter", "Esc"]);
        assert_eq!(line.spans[0].content, "Search: api");
    }

    #[test]
    fn vim_normal_footer_with_committed_filter_offers_clear_and_edit() {
        let line = footer_hint_line(Some("api"), true, false, LayoutMode::Grid);

        let shortcut_text: Vec<&str> = line
            .spans
            .iter()
            .filter(|span| span.style.fg == Some(Color::Yellow))
            .map(|span| span.content.as_ref())
            .collect();

        assert_eq!(shortcut_text, vec!["hjkl", "/", "Enter", "Esc", "q"]);
        assert_eq!(line.spans[0].content, "Filter: api");
    }

    #[test]
    fn ansi_foreground_colors_become_styled_spans() {
        let line = ansi_to_line("plain \u{1b}[31mred\u{1b}[0m done");

        assert_eq!(line.spans.len(), 3);
        assert_eq!(line.spans[0].content, "plain ");
        assert_eq!(line.spans[0].style.fg, None);
        assert_eq!(line.spans[1].content, "red");
        assert_eq!(line.spans[1].style.fg, Some(Color::Red));
        assert_eq!(line.spans[2].content, " done");
        assert_eq!(line.spans[2].style.fg, None);
    }

    #[test]
    fn ansi_truncation_counts_only_visible_characters() {
        let truncated = truncate_ansi("\u{1b}[31mred\u{1b}[0m plain", 5);

        assert_eq!(truncated, "\u{1b}[31mred\u{1b}[0m p");
    }
}
