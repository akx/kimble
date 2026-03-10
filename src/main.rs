mod game;
mod ui;

use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
    ExecutableCommand,
};
use ratatui::prelude::*;
use std::io::stdout;
use std::time::Duration;
use ui::App;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    enable_raw_mode()?;
    stdout().execute(EnterAlternateScreen)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout()))?;

    let mut app = App::new();
    let result = run_app(&mut terminal, &mut app);

    disable_raw_mode()?;
    stdout().execute(LeaveAlternateScreen)?;

    result
}

fn run_app<B: Backend>(
    terminal: &mut Terminal<B>,
    app: &mut App,
) -> Result<(), Box<dyn std::error::Error>>
where
    B::Error: 'static,
{
    loop {
        terminal.draw(|f| ui::draw(f, app))?;

        if event::poll(Duration::from_millis(50))?
            && let Event::Key(key) = event::read()? {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                    KeyCode::Left => {
                        if app.selected_player > 0 {
                            app.selected_player -= 1;
                        }
                    }
                    KeyCode::Right => {
                        if app.selected_player < 3 {
                            app.selected_player += 1;
                        }
                    }
                    KeyCode::Up => {
                        let p = app.selected_player;
                        if app.aggressiveness[p] < 100 {
                            app.aggressiveness[p] = (app.aggressiveness[p] + 5).min(100);
                        }
                    }
                    KeyCode::Down => {
                        let p = app.selected_player;
                        if app.aggressiveness[p] > 0 {
                            app.aggressiveness[p] = app.aggressiveness[p].saturating_sub(5);
                        }
                    }
                    KeyCode::Enter => {
                        app.toggle_simulations();
                    }
                    KeyCode::Char('c') => {
                        app.clear_results();
                    }
                    _ => {}
                }
            }

        app.poll_results();
    }
}
