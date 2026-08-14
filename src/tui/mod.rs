use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use anyhow::Result;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind};

use crate::clean::{self, CleanEvent, ProcessRunner};
use crate::project::Project;
use crate::scan::{self, ScanError};

mod render;

const TICK: Duration = Duration::from_millis(100);
const SPINNER: [char; 8] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧'];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Idle,
    Running,
    Done,
    Failed(String),
}

pub struct Row {
    pub project: Project,
    pub selected: bool,
    pub status: Status,
}

#[derive(PartialEq, Eq)]
pub enum Phase {
    Scanning,
    Select,
    Running,
    Done,
}

/// What the caller should do once the TUI exits.
pub struct Outcome {
    pub failures: usize,
}

pub struct App {
    root: PathBuf,
    rows: Vec<Row>,
    errors: Vec<ScanError>,
    phase: Phase,
    cursor: usize,
    filter: String,
    editing_filter: bool,
    popup: Option<String>,
    tick: usize,
    quit: bool,
    flutter_bin: String,
    concurrency: usize,
    scan_rx: Option<Receiver<ScanMessage>>,
    clean_rx: Option<Receiver<CleanEvent>>,
    /// Jobs handed to the cleaner, and how many are still outstanding.
    total_jobs: usize,
    pending_jobs: usize,
}

enum ScanMessage {
    Found(Box<Project>),
    Done(Vec<ScanError>),
}

impl App {
    pub fn new(root: PathBuf, excludes: Vec<String>, flutter_bin: String, concurrency: usize) -> Self {
        let (tx, rx) = mpsc::channel();
        let scan_root = root.clone();

        std::thread::spawn(move || {
            let errors = scan::scan_into(&scan_root, &excludes, |p| {
                let _ = tx.send(ScanMessage::Found(Box::new(p)));
            });
            let _ = tx.send(ScanMessage::Done(errors));
        });

        Self {
            root,
            rows: Vec::new(),
            errors: Vec::new(),
            phase: Phase::Scanning,
            cursor: 0,
            filter: String::new(),
            editing_filter: false,
            popup: None,
            tick: 0,
            quit: false,
            flutter_bin,
            concurrency,
            scan_rx: Some(rx),
            clean_rx: None,
            total_jobs: 0,
            pending_jobs: 0,
        }
    }

    pub fn run(mut self) -> Result<Outcome> {
        let mut terminal = ratatui::init();

        let result = (|| -> Result<()> {
            while !self.quit {
                self.drain_scan();
                self.drain_clean();
                terminal.draw(|frame| render::draw(frame, &self))?;
                self.handle_input()?;
                self.tick = self.tick.wrapping_add(1);
            }
            Ok(())
        })();

        ratatui::restore();
        result?;

        Ok(Outcome {
            failures: self
                .rows
                .iter()
                .filter(|r| matches!(r.status, Status::Failed(_)))
                .count(),
        })
    }

    // -- state updates ----------------------------------------------------

    fn drain_scan(&mut self) {
        let Some(rx) = &self.scan_rx else { return };

        let mut finished = false;
        for message in rx.try_iter() {
            match message {
                ScanMessage::Found(project) => self.rows.push(Row {
                    selected: false,
                    status: Status::Idle,
                    project: *project,
                }),
                ScanMessage::Done(errors) => {
                    self.errors = errors;
                    finished = true;
                }
            }
        }

        if finished {
            self.rows
                .sort_by(|a, b| a.project.name.to_lowercase().cmp(&b.project.name.to_lowercase()));
            self.scan_rx = None;
            self.phase = Phase::Select;
        }
    }

    fn drain_clean(&mut self) {
        let Some(rx) = &self.clean_rx else { return };

        for event in rx.try_iter() {
            match event {
                CleanEvent::Started(i) => self.rows[i].status = Status::Running,
                CleanEvent::Finished(i, result) => {
                    self.rows[i].status = match result {
                        Ok(()) => {
                            self.rows[i].project.dirty = false;
                            Status::Done
                        }
                        Err(message) => Status::Failed(message),
                    };
                    self.rows[i].selected = false;
                    self.pending_jobs = self.pending_jobs.saturating_sub(1);
                }
            }
        }

        if self.pending_jobs == 0 {
            self.clean_rx = None;
            self.phase = Phase::Done;
        }
    }

    fn start_cleaning(&mut self) {
        let jobs: Vec<(usize, Project)> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.selected)
            .map(|(i, r)| (i, r.project.clone()))
            .collect();

        if jobs.is_empty() {
            return;
        }

        let (tx, rx) = mpsc::channel();
        self.total_jobs = jobs.len();
        self.pending_jobs = jobs.len();
        self.clean_rx = Some(rx);
        self.phase = Phase::Running;
        self.editing_filter = false;
        self.filter.clear();

        let concurrency = self.concurrency;
        let flutter_bin = self.flutter_bin.clone();
        std::thread::spawn(move || {
            clean::clean_all(jobs, concurrency, &flutter_bin, Arc::new(ProcessRunner), tx);
        });
    }

    // -- input ------------------------------------------------------------

    fn handle_input(&mut self) -> Result<()> {
        if !event::poll(TICK)? {
            return Ok(());
        }
        let Event::Key(key) = event::read()? else {
            return Ok(());
        };
        if key.kind != KeyEventKind::Press {
            return Ok(());
        }

        if self.popup.is_some() {
            self.popup = None;
            return Ok(());
        }

        if self.editing_filter {
            match key.code {
                KeyCode::Esc => {
                    self.filter.clear();
                    self.editing_filter = false;
                }
                KeyCode::Enter => self.editing_filter = false,
                KeyCode::Backspace => {
                    self.filter.pop();
                }
                KeyCode::Char(c) => self.filter.push(c),
                _ => {}
            }
            self.clamp_cursor();
            return Ok(());
        }

        match key.code {
            KeyCode::Char('q') | KeyCode::Esc if self.phase != Phase::Running => self.quit = true,
            KeyCode::Down | KeyCode::Char('j') => self.move_cursor(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_cursor(-1),
            KeyCode::Char('/') if self.phase == Phase::Select => self.editing_filter = true,
            KeyCode::Char(' ') if self.phase == Phase::Select => self.toggle_current(),
            KeyCode::Char('a') if self.phase == Phase::Select => self.select_all_dirty(true),
            KeyCode::Char('n') if self.phase == Phase::Select => self.select_all_dirty(false),
            KeyCode::Enter if self.phase == Phase::Select => self.start_cleaning(),
            KeyCode::Enter if self.phase == Phase::Done => self.show_error(),
            _ => {}
        }

        Ok(())
    }

    fn move_cursor(&mut self, delta: isize) {
        let visible = self.visible();
        if visible.is_empty() {
            return;
        }
        let current = visible.iter().position(|&i| i == self.cursor).unwrap_or(0) as isize;
        let next = (current + delta).clamp(0, visible.len() as isize - 1) as usize;
        self.cursor = visible[next];
    }

    fn toggle_current(&mut self) {
        if let Some(row) = self.rows.get_mut(self.cursor)
            && row.project.dirty
        {
            row.selected = !row.selected;
        }
    }

    fn select_all_dirty(&mut self, selected: bool) {
        for i in self.visible() {
            if self.rows[i].project.dirty {
                self.rows[i].selected = selected;
            }
        }
    }

    fn show_error(&mut self) {
        if let Some(Row { status: Status::Failed(message), project, .. }) = self.rows.get(self.cursor) {
            self.popup = Some(format!("{}\n\n{message}", project.path.display()));
        }
    }

    fn clamp_cursor(&mut self) {
        let visible = self.visible();
        if !visible.contains(&self.cursor) {
            self.cursor = visible.first().copied().unwrap_or(0);
        }
    }

    // -- queries used by the renderer -------------------------------------

    /// Indices of rows matching the current filter.
    pub fn visible(&self) -> Vec<usize> {
        let needle = self.filter.to_lowercase();
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, r)| needle.is_empty() || r.project.name.to_lowercase().contains(&needle))
            .map(|(i, _)| i)
            .collect()
    }

    pub fn spinner(&self) -> char {
        SPINNER[(self.tick / 2) % SPINNER.len()]
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }
    pub fn root(&self) -> &PathBuf {
        &self.root
    }
    pub fn phase(&self) -> &Phase {
        &self.phase
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn filter(&self) -> &str {
        &self.filter
    }
    pub fn editing_filter(&self) -> bool {
        self.editing_filter
    }
    pub fn popup(&self) -> Option<&String> {
        self.popup.as_ref()
    }
    pub fn scan_errors(&self) -> usize {
        self.errors.len()
    }

    pub fn selected_count(&self) -> usize {
        self.rows.iter().filter(|r| r.selected).count()
    }
    pub fn dirty_count(&self) -> usize {
        self.rows.iter().filter(|r| r.project.dirty).count()
    }
    pub fn finished_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| matches!(r.status, Status::Done | Status::Failed(_)))
            .count()
    }
    pub fn job_count(&self) -> usize {
        self.total_jobs
    }
    pub fn failed_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| matches!(r.status, Status::Failed(_)))
            .count()
    }
}
