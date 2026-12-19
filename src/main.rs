use std::io;
use std::time::Duration;

use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyEventKind,
};
use crossterm::execute;
use crossterm::terminal::{self, EnterAlternateScreen, LeaveAlternateScreen};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

mod agent;
mod app;
mod chat;
mod config;
mod database;
mod logger;
mod mcp;
mod memory;
mod model_router;
mod skills;
mod tools;
mod ui;

fn main() -> io::Result<()> {
    // Muat konfigurasi; jika gagal pakai default agar aplikasi tetap bisa jalan.
    let config_path = config::config_path_from_env();
    let cfg = match config::Config::load(&config_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{}", e);
            eprintln!(
                "Menggunakan konfigurasi default. Edit {} lalu jalankan ulang.",
                config_path
            );
            let mut c = config::Config::default();
            c.normalize();
            c
        }
    };

    if let Err(e) = config::ensure_dirs(&cfg) {
        eprintln!("{}", e);
    }

    let mut app = app::App::new(cfg);

    // Siapkan terminal.
    terminal::enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableMouseCapture
    )?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    // Pulihkan terminal bila terjadi panic.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = terminal::disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            LeaveAlternateScreen,
            DisableBracketedPaste,
            DisableMouseCapture
        );
        default_hook(info);
    }));

    let result = run(&mut terminal, &mut app);

    // Simpan sesi otomatis sebelum keluar.
    app.auto_save();

    // Pulihkan terminal.
    terminal::disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableBracketedPaste,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;

    result
}

fn run(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut app::App,
) -> io::Result<()> {
    loop {
        terminal.draw(|f| ui::render(app, f))?;
        app.poll_events();

        if event::poll(Duration::from_millis(40))? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => app.handle_key(key),
                Event::Paste(text) => app.handle_paste(text),
                Event::Mouse(mouse) => app.handle_mouse(mouse),
                _ => {}
            }
        }

        if app.quit {
            break;
        }
    }
    Ok(())
}
