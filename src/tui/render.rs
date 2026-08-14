use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};

use super::{App, Phase, Row, Status};
use crate::target::{Safety, Scope, SizeState, human_bytes};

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

    if app.phase() == Phase::Confirm {
        draw_confirm(frame, app);
    }
    if let Some(message) = app.popup() {
        draw_popup(frame, message);
    }
}

fn header(app: &App) -> Paragraph<'_> {
    let model = app.model();
    let sizing = if app.sizing() { "  (sizing…)" } else { "" };

    let line = match app.phase() {
        Phase::Scanning => format!(
            "{} scanning… {} projects found",
            app.spinner(),
            app.scanned()
        ),
        Phase::Select | Phase::Confirm => format!(
            "{} targets · {} reclaimable · {} selected{sizing}",
            model.targets.len(),
            human_bytes(model.total_bytes()),
            human_bytes(model.selected_bytes()),
        ),
        Phase::Running => format!(
            "{} reclaiming  {}/{}",
            app.spinner(),
            model.finished_count(),
            app.total_jobs()
        ),
        Phase::Done => format!(
            "done — {} reclaimed, {} failed",
            human_bytes(model.reclaimed_bytes()),
            model.failed_count()
        ),
    };

    Paragraph::new(line).style(Style::default().add_modifier(Modifier::BOLD))
}

fn draw_list(frame: &mut Frame, app: &App, area: Rect) {
    let model = app.model();
    let rows = model.rows();

    if rows.is_empty() {
        let message = match app.phase() {
            Phase::Scanning => "scanning…",
            _ if model.targets.is_empty() => "Nothing to clean. Everything is already tidy.",
            _ => "No targets match the filter.",
        };
        frame.render_widget(
            Paragraph::new(message).block(Block::default().borders(Borders::ALL)),
            area,
        );
        return;
    }

    let items: Vec<ListItem> = rows.iter().map(|&row| render_row(app, row)).collect();

    let mut state = ListState::default();
    state.select(Some(app.cursor().min(items.len().saturating_sub(1))));

    let list = List::new(items)
        .block(Block::default().borders(Borders::ALL))
        .highlight_symbol("› ")
        .highlight_style(Style::default().add_modifier(Modifier::BOLD));

    frame.render_stateful_widget(list, area, &mut state);
}

fn render_row(app: &App, row: Row) -> ListItem<'static> {
    let model = app.model();

    match row {
        Row::Header(g) => {
            let group = &model.groups[g];
            let (on, total) = model.group_selection(g);
            let checkbox = match on {
                0 => "[ ]",
                n if n == total && total > 0 => "[x]",
                _ => "[~]",
            };
            let arrow = if group.collapsed { "▸" } else { "▾" };
            let size = if model.group_sizing(g) {
                "…".to_string()
            } else {
                human_bytes(model.group_bytes(g))
            };

            ListItem::new(Line::from(vec![
                Span::raw(format!("{checkbox} {arrow} ")),
                Span::styled(
                    group.label.clone(),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  {size}"),
                    Style::default().fg(Color::DarkGray),
                ),
            ]))
        }
        Row::Target(i) => {
            let target = &model.targets[i];
            let (marker, style) = status_marker(app, i);
            let checkbox = if !target.safety.selectable() {
                "[-]"
            } else if model.selected[i] {
                "[x]"
            } else {
                "[ ]"
            };
            let size = match target.size {
                SizeState::Pending => "     …".to_string(),
                SizeState::Failed => "     ?".to_string(),
                SizeState::Known(b) => format!("{:>6}", human_bytes(b)),
            };

            let mut label = target.label.clone();
            if let Safety::InUse(reason) = &target.safety {
                label.push_str(&format!("  ({reason})"));
            }

            let label_style = match (&target.safety, target.scope) {
                (Safety::Safe, Scope::Orphan) => Style::default().fg(Color::Magenta),
                (Safety::Safe, _) => Style::default(),
                _ => Style::default().add_modifier(Modifier::DIM),
            };

            ListItem::new(Line::from(vec![
                Span::raw(format!("    {checkbox} ")),
                Span::styled(format!("{marker:<9}"), style),
                Span::styled(format!("{size}  "), Style::default().fg(Color::DarkGray)),
                Span::styled(label, label_style),
            ]))
        }
    }
}

fn status_marker(app: &App, index: usize) -> (String, Style) {
    match &app.model().status[index] {
        Status::Running => (
            format!("{} working", app.spinner()),
            Style::default().fg(Color::Yellow),
        ),
        Status::Done => ("✓ done".into(), Style::default().fg(Color::Green)),
        Status::Failed(_) => ("✗ failed".into(), Style::default().fg(Color::Red)),
        Status::Idle => (String::new(), Style::default()),
    }
}

fn footer(app: &App) -> Paragraph<'_> {
    if app.editing_filter() {
        return Paragraph::new(format!("/{}", app.model().filter))
            .style(Style::default().fg(Color::Cyan));
    }

    let keys = match app.phase() {
        Phase::Scanning => "scanning…  ·  q quit",
        Phase::Select => "↑↓ move · space toggle · ←→ fold · a all · n none · / filter · enter clean · q quit",
        Phase::Confirm => "y confirm · any other key cancel",
        Phase::Running => "working… please wait",
        Phase::Done => "enter view error · q quit",
    };

    let mut line = keys.to_string();
    if app.model().blocked_count() > 0 {
        line.push_str(&format!("   [{} protected]", app.model().blocked_count()));
    }
    if app.scan_errors() > 0 {
        line.push_str(&format!("   [{} scan errors]", app.scan_errors()));
    }
    if app.config().usage_roots_guessed {
        line.push_str("   [fvm checked against a guessed root — see config]");
    }

    Paragraph::new(line).style(Style::default().add_modifier(Modifier::DIM))
}

fn draw_confirm(frame: &mut Frame, app: &App) {
    let model = app.model();
    let indices = model.selected_indices();

    let mut lines = vec![
        Line::from(format!(
            "Reclaim {} from {} targets?",
            human_bytes(model.selected_bytes()),
            indices.len()
        )),
        Line::from(""),
    ];

    let deletions = indices
        .iter()
        .filter(|&&i| model.targets[i].action == crate::target::Action::Delete)
        .count();
    lines.push(Line::from(format!(
        "{deletions} deleted directly, {} via official tooling",
        indices.len() - deletions
    )));

    for &i in indices.iter().take(6) {
        lines.push(Line::from(format!(
            "  · {}  {}",
            model.targets[i].group, model.targets[i].label
        )));
    }
    if indices.len() > 6 {
        lines.push(Line::from(format!("  … and {} more", indices.len() - 6)));
    }

    lines.push(Line::from(""));
    lines.push(Line::from("This cannot be undone.  [y] confirm   [any] cancel"));

    let area = centered(frame.area(), 66, 55);
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: false }).block(
            Block::default()
                .borders(Borders::ALL)
                .title(" confirm ")
                .style(Style::default().fg(Color::Yellow)),
        ),
        area,
    );
}

fn draw_popup(frame: &mut Frame, message: &str) {
    let area = centered(frame.area(), 70, 50);
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(message).wrap(Wrap { trim: false }).block(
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
