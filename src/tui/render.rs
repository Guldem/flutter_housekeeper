use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};

use super::{App, Phase, Status};

pub fn draw(frame: &mut Frame, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(frame.area());

    frame.render_widget(header(app), chunks[0]);
    draw_list(frame, app, chunks[1]);
    frame.render_widget(footer(app), chunks[2]);

    if let Some(message) = app.popup() {
        draw_popup(frame, message);
    }
}

fn header(app: &App) -> Paragraph<'_> {
    let root = app.root().display().to_string();
    let line = match app.phase() {
        Phase::Scanning => format!(
            "{} scanning… {} found  —  {root}",
            app.spinner(),
            app.rows().len()
        ),
        Phase::Select => format!(
            "{} projects · {} dirty · {} selected  —  {root}",
            app.rows().len(),
            app.dirty_count(),
            app.selected_count()
        ),
        Phase::Running => format!(
            "{} cleaning  {}/{}",
            app.spinner(),
            app.finished_count(),
            app.job_count()
        ),
        Phase::Done => format!(
            "done  —  {} cleaned, {} failed",
            app.job_count() - app.failed_count(),
            app.failed_count()
        ),
    };

    Paragraph::new(line).style(Style::default().add_modifier(Modifier::BOLD))
}

fn draw_list(frame: &mut Frame, app: &App, area: Rect) {
    let visible = app.visible();

    if visible.is_empty() {
        let message = if app.phase() == &Phase::Scanning {
            "scanning…"
        } else if app.rows().is_empty() {
            "No Flutter projects found."
        } else {
            "No projects match the filter."
        };
        frame.render_widget(
            Paragraph::new(message).block(Block::default().borders(Borders::ALL)),
            area,
        );
        return;
    }

    let width = area.width.saturating_sub(24) as usize;
    let items: Vec<ListItem> = visible
        .iter()
        .map(|&i| {
            let row = &app.rows()[i];
            let (marker, style) = status_style(row, app);
            let checkbox = if row.selected { "[x]" } else { "[ ]" };
            let path = row.project.display_path(app.root());
            let path = truncate(&path, width);

            ListItem::new(Line::from(vec![
                Span::raw(format!("{checkbox} ")),
                Span::styled(format!("{marker:<9}"), style),
                Span::raw(path),
            ]))
        })
        .collect();

    let selected = visible.iter().position(|&i| i == app.cursor());
    let mut state = ListState::default();
    state.select(selected);

    let list = List::new(items)
        .block(Block::default().borders(Borders::ALL))
        .highlight_symbol("› ")
        .highlight_style(Style::default().add_modifier(Modifier::BOLD));

    frame.render_stateful_widget(list, area, &mut state);
}

fn status_style(row: &super::Row, app: &App) -> (String, Style) {
    match &row.status {
        Status::Running => (
            format!("{} clean", app.spinner()),
            Style::default().fg(Color::Yellow),
        ),
        Status::Done => ("✓ done".into(), Style::default().fg(Color::Green)),
        Status::Failed(_) => ("✗ failed".into(), Style::default().fg(Color::Red)),
        Status::Idle if row.project.dirty => {
            ("dirty".into(), Style::default().fg(Color::Cyan))
        }
        Status::Idle => (
            "clean".into(),
            Style::default().add_modifier(Modifier::DIM),
        ),
    }
}

fn footer(app: &App) -> Paragraph<'_> {
    if app.editing_filter() {
        return Paragraph::new(format!("/{}", app.filter()))
            .style(Style::default().fg(Color::Cyan));
    }

    let keys = match app.phase() {
        Phase::Scanning => "scanning…  q quit",
        Phase::Select => "↑↓ move · space toggle · a all · n none · / filter · enter clean · q quit",
        Phase::Running => "cleaning… please wait",
        Phase::Done => "enter view error · q quit",
    };

    let mut line = keys.to_string();
    if app.scan_errors() > 0 {
        line.push_str(&format!("   ({} scan errors)", app.scan_errors()));
    }

    Paragraph::new(line).style(Style::default().add_modifier(Modifier::DIM))
}

fn draw_popup(frame: &mut Frame, message: &str) {
    let area = centered(frame.area(), 70, 50);
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(message)
            .wrap(Wrap { trim: false })
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(" error — press any key ")
                    .style(Style::default().fg(Color::Red)),
            ),
        area,
    );
}

fn centered(area: Rect, percent_x: u16, percent_y: u16) -> Rect {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vertical[1])[1]
}

/// Keeps the tail of a path, which is the part that identifies the project.
fn truncate(text: &str, width: usize) -> String {
    if width == 0 || text.chars().count() <= width {
        return text.to_string();
    }
    let keep = width.saturating_sub(1);
    let start = text.chars().count() - keep;
    format!("…{}", text.chars().skip(start).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::truncate;

    #[test]
    fn leaves_short_paths_alone() {
        assert_eq!(truncate("apps/one", 20), "apps/one");
    }

    #[test]
    fn keeps_the_tail_of_long_paths() {
        assert_eq!(truncate("a/very/long/path/app", 6), "…h/app");
    }

    #[test]
    fn handles_zero_width() {
        assert_eq!(truncate("app", 0), "app");
    }
}
