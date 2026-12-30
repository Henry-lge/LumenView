//! Shows live charts from an MT5 broker in the browser.

use std::process::ExitCode;

use lexopt::prelude::*;
use lumenview::{Run, ai, run};
use lumenview_core::{App, Options, move_config_dir};

const HELP: &str = "\
LumenView shows live charts directly from the MT5 server of your broker in the browser.

Usage: lumenview [options]

  --port <n>     fixed port on 127.0.0.1, otherwise a free one
  --no-browser   do not open the browser, only print the link
  --no-env       do not use MT5_SERVER, MT5_LOGIN and MT5_PASSWORD from the
                 environment and from .env
  --ai-port <n>  port of the access for an AI (MCP) on 127.0.0.1, otherwise 47615
  --no-ai        no access for an AI
  --help         this help
";

fn options() -> Result<Option<Run>, lexopt::Error> {
    let mut run = Run {
        port: 0,
        browser: true,
        env: true,
        ai: Some(ai::Options { port: ai::PORT, dir: None }),
        telegram: None,
        calendar: None,
        market: None,
        capital: None,
    };
    let mut args = lexopt::Parser::from_env();
    while let Some(arg) = args.next()? {
        match arg {
            Long("port") => run.port = args.value()?.parse()?,
            Long("no-browser") => run.browser = false,
            Long("no-env") => run.env = false,
            Long("ai-port") => run.ai = Some(ai::Options { port: args.value()?.parse()?, dir: None }),
            Long("no-ai") => run.ai = None,
            Long("help") | Short('h') => return Ok(None),
            _ => return Err(arg.unexpected()),
        }
    }
    Ok(Some(run))
}

fn main() -> ExitCode {
    let options = match options() {
        Ok(Some(o)) => o,
        Ok(None) => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("Error: {e}\n\n{HELP}");
            return ExitCode::FAILURE;
        }
    };
    match start(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn start(mut options: Run) -> Result<(), Box<dyn std::error::Error>> {
    let dir = move_config_dir().ok_or("the folder for settings is unknown")?;
    if let Some(ai) = &mut options.ai {
        ai.dir = Some(dir.clone());
    }
    // Few threads: each brings its own memory pool, and there is little to do.
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let app = {
        let _guard = runtime.enter();
        App::new(Options { config_dir: Some(dir), ..Options::default() })?
    };
    let done = runtime.block_on(run(app.clone(), options));
    lumenview::end(runtime, Some(&app));
    Ok(done?)
}
