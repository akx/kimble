use crate::game::{SharedStats, Simulator, NUM_PLAYERS};
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Bar, BarChart, BarGroup, Block, Borders, Paragraph, Wrap},
    Frame,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

const PLAYER_COLORS: [Color; 4] = [Color::Red, Color::Blue, Color::Green, Color::Yellow];
const PLAYER_NAMES: [&str; 4] = ["Red", "Blue", "Green", "Yellow"];
const BATCH_SIZE: usize = 4000;

pub struct App {
    pub aggressiveness: [u8; NUM_PLAYERS],
    pub selected_player: usize,
    pub running: bool,
    // Snapshot values read from shared atomics
    pub wins: [u64; NUM_PLAYERS],
    pub total_eats: [u64; NUM_PLAYERS],
    pub total_eaten: [u64; NUM_PLAYERS],
    pub total_turns: u64,
    pub games_played: u64,
    pub games_per_sec: f64,
    shared: Option<Arc<SharedStats>>,
    stop_flag: Option<Arc<AtomicBool>>,
    rate_last_time: Instant,
    rate_last_count: u64,
}

impl App {
    pub fn new() -> Self {
        Self {
            aggressiveness: [50, 50, 50, 50],
            selected_player: 0,
            running: false,
            wins: [0; NUM_PLAYERS],
            total_eats: [0; NUM_PLAYERS],
            total_eaten: [0; NUM_PLAYERS],
            total_turns: 0,
            games_played: 0,
            games_per_sec: 0.0,
            shared: None,
            stop_flag: None,
            rate_last_time: Instant::now(),
            rate_last_count: 0,
        }
    }

    pub fn clear_results(&mut self) {
        self.stop_simulations();
        self.wins = [0; NUM_PLAYERS];
        self.total_eats = [0; NUM_PLAYERS];
        self.total_eaten = [0; NUM_PLAYERS];
        self.total_turns = 0;
        self.games_played = 0;
        self.games_per_sec = 0.0;
    }

    pub fn stop_simulations(&mut self) {
        if let Some(ref flag) = self.stop_flag {
            flag.store(true, Ordering::Relaxed);
        }
        // Final snapshot
        self.snapshot();
        self.running = false;
        self.shared = None;
        self.stop_flag = None;
    }

    pub fn start_simulations(&mut self) {
        self.running = true;
        self.rate_last_time = Instant::now();
        self.rate_last_count = self.games_played;

        let stats = Arc::new(SharedStats::new());
        // Pre-load with existing counts so resume works
        stats
            .games
            .store(self.games_played, Ordering::Relaxed);
        stats.turns.store(self.total_turns, Ordering::Relaxed);
        for p in 0..NUM_PLAYERS {
            stats.wins[p].store(self.wins[p], Ordering::Relaxed);
            stats.eats[p].store(self.total_eats[p], Ordering::Relaxed);
            stats.eaten[p].store(self.total_eaten[p], Ordering::Relaxed);
        }

        let stop = Arc::new(AtomicBool::new(false));
        let aggro = self.aggressiveness;
        let num_threads = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(8);

        for _ in 0..num_threads {
            let stop = Arc::clone(&stop);
            let stats = Arc::clone(&stats);
            thread::spawn(move || {
                let mut sim = Simulator::new();
                while !stop.load(Ordering::Relaxed) {
                    sim.simulate_batch(BATCH_SIZE, &aggro, &stats);
                }
            });
        }

        self.shared = Some(stats);
        self.stop_flag = Some(stop);
    }

    pub fn toggle_simulations(&mut self) {
        if self.running {
            self.stop_simulations();
        } else {
            self.start_simulations();
        }
    }

    fn snapshot(&mut self) {
        if let Some(ref stats) = self.shared {
            self.games_played = stats.games.load(Ordering::Relaxed);
            self.total_turns = stats.turns.load(Ordering::Relaxed);
            for p in 0..NUM_PLAYERS {
                self.wins[p] = stats.wins[p].load(Ordering::Relaxed);
                self.total_eats[p] = stats.eats[p].load(Ordering::Relaxed);
                self.total_eaten[p] = stats.eaten[p].load(Ordering::Relaxed);
            }
        }
    }

    pub fn poll_results(&mut self) {
        self.snapshot();

        let now = Instant::now();
        let elapsed = now.duration_since(self.rate_last_time).as_secs_f64();
        if elapsed >= 0.5 {
            let delta = self.games_played.saturating_sub(self.rate_last_count);
            self.games_per_sec = delta as f64 / elapsed;
            self.rate_last_time = now;
            self.rate_last_count = self.games_played;
        }
    }
}

pub fn draw(f: &mut Frame, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .margin(1)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(7),
            Constraint::Length(3),
            Constraint::Min(10),
        ])
        .split(f.area());

    let title = Paragraph::new(Line::from(vec![
        Span::styled(
            " KIMBLE SIMULATOR ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" — Does being aggressive actually help?"),
    ]))
    .block(Block::default().borders(Borders::ALL));
    f.render_widget(title, chunks[0]);

    draw_sliders(f, app, chunks[1]);
    draw_controls(f, app, chunks[2]);
    draw_results(f, app, chunks[3]);
}

fn draw_sliders(f: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .title(" Aggressiveness (↑/↓ adjust, ←/→ select player) ")
        .borders(Borders::ALL);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(25),
            Constraint::Percentage(25),
            Constraint::Percentage(25),
            Constraint::Percentage(25),
        ])
        .split(inner);

    for (i, col) in cols.iter().enumerate() {
        let selected = i == app.selected_player;
        let color = PLAYER_COLORS[i];
        let val = app.aggressiveness[i];

        let slider_area = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(1),
            ])
            .split(*col);

        let name_style = if selected {
            Style::default()
                .fg(color)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            Style::default().fg(color)
        };

        let name = Paragraph::new(Line::from(Span::styled(
            format!("  {} (P{})", PLAYER_NAMES[i], i + 1),
            name_style,
        )));
        f.render_widget(name, slider_area[0]);

        let gauge = ratatui::widgets::Gauge::default()
            .gauge_style(Style::default().fg(color).bg(Color::DarkGray))
            .ratio(val as f64 / 100.0)
            .label(format!("{}%", val));
        f.render_widget(gauge, slider_area[1]);

        let label = Paragraph::new(Line::from(Span::styled(
            if val == 0 {
                "  Pacifist".to_string()
            } else if val == 100 {
                "  Always eats".to_string()
            } else {
                format!("  {}% eat chance", val)
            },
            Style::default().fg(Color::Gray),
        )));
        f.render_widget(label, slider_area[2]);
    }
}

fn format_rate(gps: f64) -> String {
    if gps >= 1_000_000.0 {
        format!("{:.1}M games/s", gps / 1_000_000.0)
    } else if gps >= 1_000.0 {
        format!("{:.1}K games/s", gps / 1_000.0)
    } else {
        format!("{:.0} games/s", gps)
    }
}

fn draw_controls(f: &mut Frame, app: &App, area: Rect) {
    if app.running {
        let p = Paragraph::new(format!(
            " Simulating... {} games  ({})  [Enter] Stop  [Q] Quit",
            app.games_played,
            format_rate(app.games_per_sec),
        ))
        .block(Block::default().borders(Borders::ALL))
        .style(Style::default().fg(Color::Cyan));
        f.render_widget(p, area);
    } else {
        let msg = if app.games_played > 0 {
            " [Enter] Resume  [C] Clear results  [Q] Quit "
        } else {
            " [Enter] Start simulation  [Q] Quit "
        };
        let p = Paragraph::new(msg)
            .block(Block::default().borders(Borders::ALL))
            .style(Style::default().fg(Color::White));
        f.render_widget(p, area);
    }
}

fn draw_results(f: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .title(" Results ")
        .borders(Borders::ALL);

    if app.games_played == 0 {
        let p = Paragraph::new("\n  Press [Enter] to run simulations and see results.")
            .block(block)
            .style(Style::default().fg(Color::DarkGray));
        f.render_widget(p, area);
        return;
    }

    let inner = block.inner(area);
    f.render_widget(block, area);

    let result_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(5),
        ])
        .split(inner);

    let gp = app.games_played as f64;
    let avg_turns = app.total_turns as f64 / gp;
    let summary = Paragraph::new(Line::from(vec![
        Span::styled(
            format!(" {} games simulated", app.games_played),
            Style::default().fg(Color::White),
        ),
        Span::raw("  |  "),
        Span::styled(
            format!("Avg {:.1} turns/game", avg_turns),
            Style::default().fg(Color::Gray),
        ),
    ]));
    f.render_widget(summary, result_layout[0]);

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(result_layout[1]);

    let mut lines = Vec::new();
    lines.push(Line::from(Span::styled(
        " Player      Win%   Eats  Eaten  Aggro",
        Style::default()
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(""));

    for i in 0..NUM_PLAYERS {
        let win_pct = app.wins[i] as f64 / gp * 100.0;
        let avg_eats = app.total_eats[i] as f64 / gp;
        let avg_eaten = app.total_eaten[i] as f64 / gp;

        lines.push(Line::from(vec![
            Span::styled(
                format!(" {:7}", PLAYER_NAMES[i]),
                Style::default().fg(PLAYER_COLORS[i]),
            ),
            Span::styled(
                format!(
                    "  {:5.1}%  {:5.2}  {:5.2}   {:3}%",
                    win_pct, avg_eats, avg_eaten, app.aggressiveness[i]
                ),
                Style::default().fg(Color::White),
            ),
        ]));
    }

    let best = (0..NUM_PLAYERS).max_by_key(|&i| app.wins[i]).unwrap();
    let worst = (0..NUM_PLAYERS).min_by_key(|&i| app.wins[i]).unwrap();
    let best_pct = app.wins[best] as f64 / gp * 100.0;
    let worst_pct = app.wins[worst] as f64 / gp * 100.0;

    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled(" Best: ", Style::default().fg(Color::Gray)),
        Span::styled(
            format!("{} ({:.1}%)", PLAYER_NAMES[best], best_pct),
            Style::default()
                .fg(PLAYER_COLORS[best])
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  Δ = {:.2}pp", best_pct - worst_pct),
            Style::default().fg(Color::Gray),
        ),
    ]));

    let stats = Paragraph::new(lines).wrap(Wrap { trim: false });
    f.render_widget(stats, cols[0]);

    let bars: Vec<Bar> = (0..NUM_PLAYERS)
        .map(|i| {
            let win_permille = (app.wins[i] as f64 / gp * 1000.0) as u64;
            Bar::default()
                .value(win_permille)
                .label(Line::from(PLAYER_NAMES[i]))
                .style(Style::default().fg(PLAYER_COLORS[i]))
                .text_value(format!("{:.1}%", app.wins[i] as f64 / gp * 100.0))
        })
        .collect();

    let chart = BarChart::default()
        .block(Block::default().title(" Win Rate ").borders(Borders::ALL))
        .data(BarGroup::default().bars(&bars))
        .bar_width(7)
        .bar_gap(2)
        .max(1000);

    f.render_widget(chart, cols[1]);
}
