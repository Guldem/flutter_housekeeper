use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use anyhow::Result;
use ratatui::crossterm::event::{self, Event as TermEvent, KeyCode, KeyEventKind};

use crate::config::Config;
use crate::discover::{self, ScanError};
use crate::execute::{self, Event, Executor};
use crate::size::{self, Cancel, SizeEvent};
use crate::target::{SizeState, Target};

mod model;
mod render;

pub use model::{Model, Row, Status};

const TICK: Duration = Duration::from_millis(100);
const SPINNER: [char; 8] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧'];

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum Phase {
    Scanning,
    Select,
    Confirm,
    Running,
    Done,
}

pub struct Outcome {
    pub failures: usize,
    pub reclaimed: u64,
}

enum ScanMessage {
    ProjectFound,
    Done {
        targets: Vec<Target>,
        errors: Vec<ScanError>,
    },
}

pub struct App {
    config: Config,
    executor: Arc<Executor>,
    model: Model,
    phase: Phase,
    cursor: usize,
    scanned: usize,
    errors: Vec<ScanError>,
    editing_filter: bool,
    popup: Option<String>,
    tick: usize,
    quit: bool,
    pending_jobs: usize,
    total_jobs: usize,
    scan_rx: Option<Receiver<ScanMessage>>,
    clean_rx: Option<Receiver<Event>>,
    size_rx: Option<Receiver<SizeEvent>>,
    cancel: Arc<Cancel>,
}

impl App {
    pub fn new(config: Config, executor: Executor, global: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let scan_config = config.clone();

        std::thread::spawn(move || {
            let mut targets = Vec::new();
            let mut projects = Vec::new();

            let errors = discover::scan_into(&scan_config.scan_root, &scan_config.exclude, |p| {
                let _ = tx.send(ScanMessage::ProjectFound);
                projects.push(p);
            });

            for project in &projects {
                targets.extend(discover::artifacts::for_project(
                    project,
                    &scan_config.scan_root,
                    &projects,
                ));
            }
            targets.extend(discover::artifacts::orphans(
                &scan_config.scan_root,
                &projects,
                &scan_config.exclude,
            ));

            if global {
                let locations = discover::global::Locations::detect();
                targets.extend(discover::global::discover(
                    &locations,
                    &scan_config.usage_roots,
                    scan_config.include_pub_cache,
                ));
            }

            let _ = tx.send(ScanMessage::Done { targets, errors });
        });

        Self {
            config,
            executor: Arc::new(executor),
            model: Model::new(Vec::new()),
            phase: Phase::Scanning,
            cursor: 0,
            scanned: 0,
            errors: Vec::new(),
            editing_filter: false,
            popup: None,
            tick: 0,
            quit: false,
            pending_jobs: 0,
            total_jobs: 0,
            scan_rx: Some(rx),
            clean_rx: None,
            size_rx: None,
            cancel: Arc::new(Cancel::default()),
        }
    }

    pub fn run(mut self) -> Result<Outcome> {
        let mut terminal = ratatui::init();

        let result = (|| -> Result<()> {
            while !self.quit {
                self.drain_scan();
                self.drain_sizes();
                self.drain_clean();
                terminal.draw(|frame| render::draw(frame, &self))?;
                self.handle_input()?;
                self.tick = self.tick.wrapping_add(1);
            }
            Ok(())
        })();

        self.cancel.cancel();
        ratatui::restore();
        result?;

        Ok(Outcome {
            failures: self.model.failed_count(),
            reclaimed: self.model.reclaimed_bytes(),
        })
    }

    // -- background results -----------------------------------------------

    fn drain_scan(&mut self) {
        let Some(rx) = &self.scan_rx else { return };
        let mut finished = None;

        for message in rx.try_iter() {
            match message {
                ScanMessage::ProjectFound => self.scanned += 1,
                ScanMessage::Done { targets, errors } => {
                    self.errors = errors;
                    finished = Some(targets);
                }
            }
        }

        let Some(targets) = finished else { return };
        self.scan_rx = None;
        self.model = Model::new(targets);
        self.phase = Phase::Select;
        self.start_sizing();
        self.clamp_cursor();
    }

    fn start_sizing(&mut self) {
        let jobs: Vec<(usize, Vec<PathBuf>)> = self
            .model
            .targets
            .iter()
            .enumerate()
            .map(|(i, t)| (i, t.size_paths.clone()))
            .collect();

        if jobs.is_empty() {
            return;
        }

        let (tx, rx) = mpsc::channel();
        self.size_rx = Some(rx);
        let cancel = Arc::clone(&self.cancel);

        std::thread::spawn(move || {
            size::measure_all(jobs, 6, cancel, tx);
        });
    }

    fn drain_sizes(&mut self) {
        let Some(rx) = &self.size_rx else { return };
        let mut disconnected = false;

        loop {
            match rx.try_recv() {
                Ok(event) => {
                    self.model.targets[event.index].size = match event.bytes {
                        Some(bytes) => SizeState::Known(bytes),
                        None => SizeState::Failed,
                    };
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }

        if disconnected {
            self.size_rx = None;
        }
    }

    fn drain_clean(&mut self) {
        let Some(rx) = &self.clean_rx else { return };

        for event in rx.try_iter() {
            match event {
                Event::Started(i) => self.model.status[i] = Status::Running,
                Event::Finished(i, result) => {
                    self.model.status[i] = match result {
                        Ok(()) => Status::Done,
                        Err(message) => Status::Failed(message),
                    };
                    self.model.selected[i] = false;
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
        let jobs: Vec<(usize, Target)> = self
            .model
            .selected_indices()
            .into_iter()
            .map(|i| (i, self.model.targets[i].clone()))
            .collect();

        if jobs.is_empty() {
            self.phase = Phase::Select;
            return;
        }

        let (tx, rx) = mpsc::channel();
        self.total_jobs = jobs.len();
        self.pending_jobs = jobs.len();
        self.clean_rx = Some(rx);
        self.phase = Phase::Running;
        self.editing_filter = false;
        self.model.filter.clear();

        let concurrency = self.config.concurrency;
        let executor = Arc::clone(&self.executor);

        std::thread::spawn(move || {
            execute::reclaim_all(jobs, concurrency, &executor, tx);
        });
    }

    // -- input ------------------------------------------------------------

    fn handle_input(&mut self) -> Result<()> {
        if !event::poll(TICK)? {
            return Ok(());
        }
        let TermEvent::Key(key) = event::read()? else {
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
                    self.model.filter.clear();
                    self.editing_filter = false;
                }
                KeyCode::Enter => self.editing_filter = false,
                KeyCode::Backspace => {
                    self.model.filter.pop();
                }
                KeyCode::Char(c) => self.model.filter.push(c),
                _ => {}
            }
            self.clamp_cursor();
            return Ok(());
        }

        if self.phase == Phase::Confirm {
            match key.code {
                KeyCode::Char('y') | KeyCode::Enter => self.start_cleaning(),
                _ => self.phase = Phase::Select,
            }
            return Ok(());
        }

        match key.code {
            KeyCode::Char('q') | KeyCode::Esc if self.phase != Phase::Running => self.quit = true,
            KeyCode::Down | KeyCode::Char('j') => self.move_cursor(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_cursor(-1),
            KeyCode::Char('/') if self.phase == Phase::Select => self.editing_filter = true,
            KeyCode::Char(' ') if self.phase == Phase::Select => self.toggle_current(),
            KeyCode::Char('a') if self.phase == Phase::Select => self.model.set_all_visible(true),
            KeyCode::Char('n') if self.phase == Phase::Select => self.model.set_all_visible(false),
            KeyCode::Left if self.phase == Phase::Select => self.collapse(true),
            KeyCode::Right if self.phase == Phase::Select => self.collapse(false),
            KeyCode::Enter if self.phase == Phase::Select => self.request_confirmation(),
            KeyCode::Enter if self.phase == Phase::Done => self.show_error(),
            _ => {}
        }

        Ok(())
    }

    fn request_confirmation(&mut self) {
        if !self.model.selected_indices().is_empty() {
            self.phase = Phase::Confirm;
        }
    }

    fn toggle_current(&mut self) {
        if let Some(row) = self.current_row() {
            self.model.toggle(row);
        }
    }

    fn collapse(&mut self, collapsed: bool) {
        if let Some(row) = self.current_row() {
            self.model.toggle_collapse(row, collapsed);
            self.clamp_cursor();
        }
    }

    fn move_cursor(&mut self, delta: isize) {
        let rows = self.model.rows();
        if rows.is_empty() {
            return;
        }
        let next = (self.cursor as isize + delta).clamp(0, rows.len() as isize - 1);
        self.cursor = next as usize;
    }

    fn clamp_cursor(&mut self) {
        let len = self.model.rows().len();
        self.cursor = self.cursor.min(len.saturating_sub(1));
    }

    fn show_error(&mut self) {
        if let Some(Row::Target(i)) = self.current_row()
            && let Status::Failed(message) = &self.model.status[i]
        {
            self.popup = Some(format!(
                "{}\n\n{message}",
                self.model.targets[i].path.display()
            ));
        }
    }

    // -- queries used by the renderer -------------------------------------

    pub fn current_row(&self) -> Option<Row> {
        self.model.rows().get(self.cursor).copied()
    }

    pub fn model(&self) -> &Model {
        &self.model
    }
    pub fn config(&self) -> &Config {
        &self.config
    }
    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn scanned(&self) -> usize {
        self.scanned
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
    pub fn total_jobs(&self) -> usize {
        self.total_jobs
    }
    pub fn sizing(&self) -> bool {
        self.size_rx.is_some()
    }
    pub fn spinner(&self) -> char {
        SPINNER[(self.tick / 2) % SPINNER.len()]
    }
}
