//! Vigie for Linux: processes, performance, services, connections, startup
//! apps and specifications, in French or English.

mod app;
mod history;
mod i18n;
mod linux;
mod lists;
mod performance;
mod preferences;
mod processes;
mod record;
mod sampler;
mod settings;
mod specs;
mod table;
mod theme;
mod usage;
mod widgets;

use i18n::Lang;
use sampler::{Page, Sampler};
use settings::Settings;
use std::process::ExitCode;

const HELP: &str = "\
Vigie, moniteur système pour Linux / system monitor for Linux

  vigie [--lang fr|en] [--page PAGE]
  vigie --specs            spécifications en Markdown / specifications as Markdown
  vigie --json             un relevé complet en JSON / one full reading as JSON
  vigie --version | --help

PAGE: processes performance services connections history startup specs
      settings about
";

/// Unlike `print!`, no panic when the reader (`| head`) has gone.
fn print(text: &str) -> ExitCode {
    use std::io::Write;
    match std::io::stdout().write_all(text.as_bytes()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn page(name: &str) -> Option<Page> {
    Some(match name {
        "processes" => Page::Processes,
        "performance" => Page::Performance,
        "services" => Page::Services,
        "connections" => Page::Connections,
        "history" => Page::History,
        "startup" => Page::Startup,
        "specs" => Page::Specs,
        "settings" => Page::Settings,
        "about" => Page::About,
        _ => return None,
    })
}

fn run() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut settings = Settings::load();
    let mut first = Page::Processes;
    let mut chosen = None;
    let (mut specs, mut json) = (false, false);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(print(HELP)),
            "--version" | "-V" => {
                return Ok(print(concat!("vigie ", env!("CARGO_PKG_VERSION"), "\n")));
            }
            "--specs" => specs = true,
            "--json" => json = true,
            "--lang" => {
                let tag = args.next().unwrap_or_default();
                chosen = Some(Lang::parse(&tag).ok_or("--lang fr|en")?);
            }
            "--page" => first = page(&args.next().unwrap_or_default()).ok_or(HELP)?,
            _ => return Err(format!("{arg}\n\n{HELP}").into()),
        }
    }
    if specs || json {
        let mut sampler = Sampler::new()?;
        if specs {
            let lang = chosen.or(settings.lang).unwrap_or_else(Lang::system);
            return Ok(print(&specs::markdown(&sampler.specs(lang), lang)));
        }
        // Rates and processor time need two readings.
        std::thread::sleep(std::time::Duration::from_secs(1));
        let text = serde_json::to_string_pretty(&sampler.snapshot())?;
        return Ok(print(&(text + "\n")));
    }
    // Asked for by name, the language is not asked for again.
    let ask = chosen.is_none() && (settings.lang.is_none() || settings.ask_lang);
    if chosen.is_some() {
        settings.lang = chosen;
    }
    app::run(settings, first, ask)?;
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    run().unwrap_or_else(|error| {
        eprintln!("vigie: {error}");
        ExitCode::FAILURE
    })
}
