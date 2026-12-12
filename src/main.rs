mod display;
mod update;
mod update_state;
#[cfg(windows)]
mod windows;

use serde_json::{Value, json};
use std::{
    env,
    io::{self, IsTerminal},
    path::Path,
    process::ExitCode,
};
use wspackager::{Error, Options, absolute, run};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const TOOL: &str = "@softcreatr/wspackager";
const HELP: &str = "Usage: wspackager [options]

Build a WoltLab Suite package from package.xml.

Options:
  -V, --version              output the version number
      --pip <name=file>      set a default filename for a custom PIP (repeatable)
  -s, --source [value]       package source directory (default: current directory)
  -d, --destination [value]  output directory or .tar, .tar.gz or .tgz file
      --json                 output machine-readable JSON
  -q, --quiet                omit normal output
      --check-update         check the latest public GitHub release
      --update               download and verify the latest stable version
      --auto-update MODE     on, off or status (standalone installs)
  -h, --help                 display help";

#[derive(Default)]
struct Cli {
    options: Options,
    json: bool,
    quiet: bool,
}

fn argument_error(code: &str, message: impl Into<String>) -> Error {
    Error {
        name: "CommanderError",
        code: Some(format!("commander.{code}")),
        message: message.into(),
        meta: Value::Null,
    }
}

impl Cli {
    fn parse(&mut self, args: &[String]) -> Result<Option<&'static str>, Error> {
        self.json = args
            .iter()
            .take_while(|a| *a != "--")
            .any(|a| a == "--json");
        let mut args = args.iter().map(String::as_str).peekable();
        while let Some(arg) = args.next() {
            let (flag, attached) = if arg.starts_with("--") {
                arg.split_once('=')
                    .map_or((arg, None), |(k, v)| (k, Some(v)))
            } else if arg.len() > 2 && (arg.starts_with("-s") || arg.starts_with("-d")) {
                (&arg[..2], Some(&arg[2..]))
            } else {
                (arg, None)
            };
            match flag {
                "-h" | "--help" if attached.is_none() => return Ok(Some(HELP)),
                "-V" | "--version" if attached.is_none() => return Ok(Some(VERSION)),
                "--json" if attached.is_none() => {}
                "-q" | "--quiet" if attached.is_none() => self.quiet = true,
                "-s" | "--source" | "-d" | "--destination" => {
                    let path = attached
                        .or_else(|| args.next_if(|s| !s.starts_with('-')))
                        .unwrap_or(".");
                    let resolved = absolute(Path::new(path))?;
                    if matches!(flag, "-s" | "--source") {
                        self.options.source = resolved;
                    } else {
                        self.options.destination = resolved;
                    }
                }
                "--pip" => {
                    let arg = attached.or_else(|| args.next()).ok_or_else(|| {
                        argument_error(
                            "optionMissingArgument",
                            "error: option '--pip <name=file>' argument missing",
                        )
                    })?;
                    let Some((name, file)) = arg
                        .split_once('=')
                        .filter(|(k, v)| !k.is_empty() && !v.is_empty() && !v.contains('='))
                    else {
                        return Err(argument_error(
                            "invalidArgument",
                            format!(
                                "error: option '--pip <name=file>' argument '{arg}' is invalid. Invalid --pip value. Expected format: name=file"
                            ),
                        ));
                    };
                    self.options.pips.insert(name.into(), file.into());
                }
                "--" if args.peek().is_none() => break,
                _ if arg.starts_with('-') && arg != "--" => {
                    return Err(argument_error(
                        "unknownOption",
                        format!("error: unknown option '{arg}'"),
                    ));
                }
                _ => {
                    return Err(argument_error(
                        "excessArguments",
                        "error: too many arguments. Expected 0 arguments.",
                    ));
                }
            }
        }
        Ok(None)
    }

    fn execute(&mut self, args: &[String]) -> Result<(), Error> {
        self.options.source = env::current_dir()?;
        self.options.destination = self.options.source.clone();
        let mut color = io::stdout().is_terminal() && env::var_os("NO_COLOR").is_none();
        let api = args == ["--api"];
        if api {
            // Private stdin protocol avoids shell quoting, command-line length limits
            // and ambiguities for paths or PIP values containing '='.
            self.json = true;
            let request: Value =
                serde_json::from_reader(io::stdin().lock()).map_err(io::Error::other)?;
            self.quiet = request["quiet"].as_bool().unwrap_or(false);
            color = request["color"].as_bool().unwrap_or(false);
            self.options = serde_json::from_value(request).map_err(io::Error::other)?;
        } else if let Some(output) = self.parse(args)? {
            println!("{output}");
            return Ok(());
        }
        if !self.json && !self.quiet {
            print!("{}", display::header(&self.options.source, color));
        }
        let build = run(&self.options)?;
        if api {
            let log = if self.quiet {
                String::new()
            } else {
                display::summary(&build, color)
            };
            println!("{}", json!({"result":build.result,"log":log}));
        } else if self.json {
            let mut payload = self.context();
            payload["ok"] = json!(true);
            payload["result"] = json!(build.result);
            println!("{payload:#}");
        } else if !self.quiet {
            print!("{}", display::summary(&build, color));
        }
        if !self.json && !self.quiet {
            update::background();
        }
        Ok(())
    }

    fn context(&self) -> Value {
        json!({"tool":{"name": TOOL, "version": VERSION}, "source": self.options.source, "destination": self.options.destination})
    }
}

fn main() -> ExitCode {
    let args = env::args().skip(1).collect::<Vec<_>>();
    #[cfg(windows)]
    if let Some(result) = windows::command(&args) {
        return status(result);
    }
    if let Some(result) = update::command(&args) {
        return status(result);
    }
    let mut cli = Cli::default();
    if let Err(err) = cli.execute(&args) {
        if cli.json {
            let mut payload = cli.context();
            payload["ok"] = json!(false);
            payload["error"] = json!(err);
            eprintln!("{payload:#}");
        } else {
            eprintln!("{err}");
        }
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn status(result: io::Result<String>) -> ExitCode {
    match result {
        Ok(message) => {
            if !message.is_empty() {
                println!("{message}");
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            // Explorer may already have detached the console.
            use std::io::Write;
            let _ = writeln!(io::stderr(), "{err}");
            ExitCode::FAILURE
        }
    }
}
