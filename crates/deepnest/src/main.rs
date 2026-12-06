//! `deepnest` — the binary.
//!
//! The order of the steps is the design: **config, then token, then the port.** A config that
//! does not parse stops startup before anything is written, so a typo never leaves a token file
//! behind that suggests a run happened. The port comes last because taking it is the admission —
//! the second instance is refused at the bind, after its own token has been read (not minted),
//! and it exits reporting the address of the instance that already owns the port instead of
//! pretending to start. What that order settles is when the port is **taken**; which port is
//! wanted is read with the rest of the command line, before anything is written, so a typo in
//! `$DEEPNEST_PORT` is a usage error rather than a start that minted a token and then failed.
//!
//! **4270 is the port, and it is the only one anyone has to know.** `$DEEPNEST_PORT` moves this
//! run elsewhere, and it exists for two callers who cannot use the fixed one: a test suite that
//! would otherwise have to ask a person to close their own deepnest, and a second instance
//! somebody wants beside the first. It does not weaken the rule it works around — the single
//! instance admission is still the bind, and the bind is still exclusive, on whichever port was
//! asked for.
//!
//! **A start ends by opening the panel in the desktop's browser** ([`deepnest::open`]): the
//! README's first sentence is "one double-click, one page in your browser", and this is the half of
//! it a terminal cannot do by itself. It comes after the banner, so every line this run has to say
//! about itself is on screen before the desktop is asked; a second start opens the address it found
//! already running, because a second double-click is a person asking for that page; and it goes
//! through a seam whose switch is `--no-open`, so the end-to-end tests do not open a window on the
//! machine running them. A browser that will not take the URL is one line on stderr, not a failed
//! start — the panel is this program's whole interface and the address is printed either way.
//!
//! **On macOS the run also has an icon in the menu bar** ([`deepnest::menubar`]). The bundle
//! declares itself a background app, which takes the Dock icon away, and an app with neither a Dock
//! icon nor a window is one with nowhere on the desktop to click: closing the tab would leave a
//! server running that only an address on a terminal nobody is looking at can reach. The item opens
//! the panel again and asks for the same stop the panel's quit row asks, and the wait below hands
//! its run loop a slice each time it looks for that request. It is installed only when this run was
//! allowed to touch the desktop, because `--no-open` is what the end-to-end tests pass and a test
//! must not leave an icon in the menu bar of the machine running it.
//!
//! The one piece of state this process owns beyond the port is the **supervisor**: the apps it
//! started. It is built here, it lives as long as the process, and it is **run down on the way
//! out**: a stop request sets a flag ([`deepnest::stop`]), and the thread that waited on that flag
//! stops the listener and then every app, in that order, because requests are what start apps. So
//! nothing this process started outlives it — unless it is killed with `SIGKILL`, which no handler
//! can hear, and that is said rather than discovered. The sequence is this crate's, beside the
//! supervisor it runs down: the gateway serves the door and knows nothing about apps.

use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;

use deepnest::config::{self, ConfigError};
use deepnest::open::{Desktop, Opening};
use deepnest::router::Lifecycle;
use deepnest::server::{self, BindError, Server, ServerOptions, StartError};
use deepnest::stop;
use deepnest::token::{self, TokenError};
use deepnest::{home, prepare};

const USAGE: &str = "\
deepnest — local-first app generator

Usage:
  deepnest                start deepnest, serve http://127.0.0.1:4270/, and open it
  deepnest --no-open      start deepnest and print the address without opening anything
  deepnest --help         this text
  deepnest --version      print the version

Configuration — $DEEPNEST_HOME/config.toml (default ~/.deepnest/config.toml):

  [llm]
  base_url = \"https://api.deepseek.com\"
  api_key  = \"sk-...\"
  model    = \"deepseek-flash\"

  A missing config is not an error: deepnest starts, and the panel reports the model
  endpoint as unconfigured. A config that does not parse stops startup, so a typo is
  reported where it is instead of at the first request.

Environment:
  DEEPNEST_HOME   relocate the deepnest home (default ~/.deepnest)
  DEEPNEST_PORT   listen somewhere other than 4270 (default 4270; 0 asks the operating system
                  for a free port). For a second instance beside the first, and for the tests,
                  which must not need a person to close theirs first. The single-instance rule
                  is the exclusive bind, on whichever port is chosen.
";

/// The variable that moves this run off the design's port.
const PORT_VAR: &str = "DEEPNEST_PORT";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure { code, message }) => {
            let _ = writeln!(std::io::stderr(), "deepnest: {message}");
            ExitCode::from(code)
        }
    }
}

struct Failure {
    code: u8,
    message: String,
}

impl Failure {
    fn new(code: u8, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

fn run() -> Result<(), Failure> {
    match arguments(std::env::args().skip(1))? {
        Action::Run(opening) => serve(opening),
        Action::Help => {
            print!("{USAGE}");
            Ok(())
        }
        Action::Version => {
            println!("deepnest {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Run(Opening),
    Help,
    Version,
}

/// What this command line asks for.
///
/// The arguments are taken as an iterator rather than read from the process, so that what a flag
/// means is a test of this function instead of a test that has to start a program.
fn arguments<I>(arguments: I) -> Result<Action, Failure>
where
    I: IntoIterator<Item = String>,
{
    let mut action = Action::Run(Opening::Browser);
    for argument in arguments {
        match argument.as_str() {
            "--help" | "-h" => action = Action::Help,
            "--version" | "-V" => action = Action::Version,
            // Kept as its own flag rather than folded into the action because it is not one: a
            // person can ask for help and also not want a window, and what they get is the help.
            "--no-open" => {
                if let Action::Run(_) = action {
                    action = Action::Run(Opening::Never);
                }
            }
            other => {
                return Err(Failure::new(
                    2,
                    format!("unknown argument `{other}` — try `deepnest --help`"),
                ))
            }
        }
    }
    Ok(action)
}

fn serve(opening: Opening) -> Result<(), Failure> {
    // First, before the home is prepared and before a token is minted: which port this run wants is
    // a command-line fact, and a bad one is a usage error — the kind that must not leave a token
    // file behind that suggests a start happened.
    let port_value = std::env::var(PORT_VAR).ok();
    let port = port_from_env(port_value.as_deref())?;

    let home = home().ok_or_else(|| {
        Failure::new(
            1,
            "cannot find a home directory: neither $DEEPNEST_HOME nor $HOME/$USERPROFILE is set",
        )
    })?;
    prepare(&home)
        .map_err(|error| Failure::new(1, format!("cannot prepare {}: {error}", home.display())))?;

    let config_path = home.join(config::FILE_NAME);
    let config = config::load(&config_path).map_err(config_failure)?;
    if config.is_none() {
        // First run. Not a warning to be silenced by writing a stub config the user did not
        // choose: the panel is where the endpoint gets collected.
        let _ = writeln!(
            std::io::stderr(),
            "deepnest: no config at {} — starting with the model endpoint unconfigured",
            config_path.display()
        );
    }

    let token_path = home.join(token::FILE_NAME);
    let token = token::ensure(&token_path).map_err(token_failure)?;

    // Where apps live. It is not created here: an install with no apps yet has no `apps/`
    // directory, and the listing reports that as "none yet" rather than as a fault.
    let apps_dir = deepnest_apps::apps_dir(&home);

    // The supervisor and the listener are the two things a stop has to run down, so the request is
    // listened for before either exists: a Ctrl-C that arrives while the port is being taken must
    // not end the process with an app already running behind it. A process that cannot listen is
    // still a process worth starting — the panel is this program's whole interface — so this is one
    // line and not a failed start; what it costs is the ending this build had before: the operating
    // system ends everything at once, apps included.
    if let Err(error) = stop::listen() {
        eprintln!(
            "deepnest: {error} — a stop request will end the process with its apps still running"
        );
    }

    // The supervisor owns every app process this run starts. Built before the port is taken so
    // that a refused second instance has started nothing, and shared rather than moved because
    // the HTTP worker answers state questions from another thread.
    // The tickets this process mints, one set shared by the supervisor that issues them and the
    // router that checks them. Created before the supervisor so a start has somewhere to mint into.
    let tickets = deepnest::ticket::Tickets::new();
    // Where an app is told deepnest lives. Filled in once the port is actually taken, because
    // `$DEEPNEST_PORT=0` means the operating system picked it and only the listener knows which —
    // and it is read per start, so an app started after this point always sees the real one.
    let address = Arc::new(std::sync::Mutex::new(String::new()));
    let supervisor = Arc::new(deepnest_apps::Supervisor::new().with_env({
        let tickets = tickets.clone();
        let address = Arc::clone(&address);
        Box::new(move |slug: &deepnest_apps::Slug| {
            let base = address.lock().map(|base| base.clone()).unwrap_or_default();
            deepnest::ticket::environment(tickets.mint(slug.as_str()), &base, slug.as_str())
        })
    }));

    let options = ServerOptions {
        port,
        token: Some(token),
        token_path: Some(token_path.clone()),
        model: config.as_ref().map(|config| config.model().to_string()),
        apps_dir: Some(apps_dir.clone()),
        lifecycle: Some(Lifecycle::new(Arc::clone(&supervisor), home.clone())),
        config_path: Some(config_path.clone()),
        tickets: Some(tickets),
        ..Default::default()
    };

    let running = match server::start(options) {
        Ok(server) => server,
        // The second instance is not an error. It says where the first one is and leaves — and it
        // opens that address, because a second double-click is a person asking for the page that is
        // already being served, and answering it with a line of text on a terminal nobody is looking
        // at is how the second click comes to look like nothing happened.
        Err(StartError::Bind(BindError::InUse { addr, .. })) => {
            let url = format!("http://{addr}/");
            println!("deepnest is already running: {url}");
            report(opening.show(&Desktop, &url), &url);
            return Ok(());
        }
        Err(error) => return Err(Failure::new(1, error.to_string())),
    };

    // Before any app can be started: a request is what starts one, and requests arrive from the
    // listener that just came up.
    if let Ok(mut base) = address.lock() {
        *base = format!("http://127.0.0.1:{}", running.port());
    }

    println!(
        "deepnest {} listening on {}",
        env!("CARGO_PKG_VERSION"),
        running.url()
    );
    println!("  config:    {}", config_path.display());
    println!("  token:     {} (mode 0600)", token_path.display());
    println!("  apps:      {}", apps_dir.display());
    println!(
        "  logs:      {}",
        home.join(deepnest_apps::LOGS_DIR).display()
    );

    // The toolchain directory is read only here, after the port: the bind is the single-instance
    // admission, so by this point no other deepnest can be filling a staging directory, and what is
    // under `toolchain/` is from a run that already ended. Sweeping before the bind would let a
    // second instance delete the staging directory the first one is writing.
    match deepnest_packaging::sweep(&home) {
        Ok(removed) => {
            for path in removed {
                eprintln!(
                    "deepnest: removed a leftover from an interrupted unpack: {}",
                    path.display()
                );
            }
        }
        // A toolchain directory that cannot be read is worth saying and not worth stopping for: the
        // panel is where a user finds out what is wrong, and refusing to start takes the panel away.
        Err(error) => eprintln!("deepnest: cannot inspect the toolchain directory: {error}"),
    }
    let toolchain = deepnest_packaging::status(
        &home,
        deepnest_packaging::VERSION,
        deepnest_packaging::PAYLOAD,
    )
    .map(|status| status.to_string())
    .unwrap_or_else(|error| format!("cannot be read: {error}"));
    println!("  toolchain: {toolchain}");

    let _ = std::io::stdout().flush();

    // Everything this run had to say about itself is printed and flushed, so the address is on
    // screen before the desktop is asked for a window. The listener is already accepting by now:
    // `server::start` returned above, so the page a browser lands on is served rather than raced.
    report(opening.show(&Desktop, &running.url()), &running.url());

    // The menu-bar item, where the platform has one, and installed here rather than earlier because
    // this is the first point at which the run is known to have started: an icon that appeared
    // before the port was taken would be an icon for a start that failed. `--no-open` is the switch
    // that keeps it out of a run that was told to touch nothing on the desktop.
    #[cfg(target_os = "macos")]
    let menubar = match opening {
        Opening::Browser => deepnest::menubar::Menubar::install(&running.url()),
        Opening::Never => None,
    };

    // The listener runs on its own thread; this one waits for the process to be asked to stop. The
    // wait is a poll of a flag, because a signal handler may not do more than record the request —
    // what it means is decided here, where taking a lock and joining a thread are allowed.
    //
    // On macOS the same poll also gives the application's run loop a slice, because the status item
    // is clicked through that queue: an item nobody pumps is an icon that shows and does nothing.
    // Where there is no item — another platform, a session with no window server — this is the wait
    // this binary had before, unchanged.
    #[cfg(target_os = "macos")]
    stop::wait_until(|| {
        if let Some(menubar) = &menubar {
            menubar.pump();
        }
        stop::asked()
    });
    #[cfg(not(target_os = "macos"))]
    stop::wait();

    // One line, because the terminal that pressed Ctrl-C is the only place anyone can see that the
    // request was heard: without it a stop that works and a crash look the same from outside.
    eprintln!("deepnest: stopping");

    // The listener first, then the apps: requests are what start apps, so the other order races a
    // request that has just started one. Afterwards the port is free and nothing this run started
    // is still running, so exiting `0` is the truth rather than a claim.
    stop::run_down(&mut Running {
        server: Some(running),
        supervisor,
    });
    Ok(())
}

/// What this process has to run down on the way out, in the order [`stop::run_down`] runs it down.
///
/// The listener is held as an `Option` because `Server::shutdown` consumes the server — "stopped"
/// is a state it cannot be used from again, which is the right type for it — and a [`stop::Rundown`]
/// is called through `&mut self`.
struct Running {
    server: Option<Server>,
    supervisor: Arc<deepnest_apps::Supervisor>,
}

impl stop::Rundown for Running {
    fn stop_serving(&mut self) {
        if let Some(server) = self.server.take() {
            server.shutdown();
        }
    }

    fn stop_apps(&self) {
        self.supervisor.stop_all();
    }
}

/// A browser that would not open is worth one line and not a failed start.
///
/// The panel is this program's whole interface, so taking the start away would take the interface
/// away too — and the address is printed in either case, which is the only thing a session with no
/// desktop can act on.
fn report(outcome: Result<(), deepnest::open::OpenError>, url: &str) {
    if let Err(error) = outcome {
        eprintln!("deepnest: the panel is at {url} — {error}");
    }
}

/// The port this run is asked to listen on, from `$DEEPNEST_PORT`.
///
/// Absent, empty and whitespace all mean the port the design fixes. Anything else has to be a port
/// number, and a value that is not one is refused **by name** rather than falling back to 4270: a
/// silent fallback would be a run that looks moved and is not, and the callers of this variable are
/// exactly the ones that cannot afford the difference — a test that believed it had moved off 4270
/// while the binary took it would blame the port's owner on the code, which is the failure this
/// variable exists to end.
///
/// `0` is a real answer, not a missing one: it asks the operating system to pick, and the banner
/// prints the port it picked.
fn port_from_env(value: Option<&str>) -> Result<u16, Failure> {
    let Some(text) = value.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(server::DEFAULT_PORT);
    };
    text.parse::<u16>().map_err(|_| {
        Failure::new(
            2,
            format!(
                "{PORT_VAR} must be a port number from 0 to {}, and `{text}` is not one — \
                 0 asks the operating system for a free port",
                u16::MAX
            ),
        )
    })
}

fn config_failure(error: ConfigError) -> Failure {
    Failure::new(1, explain_config(&error))
}

/// The message, plus what to do about it. A config error is the one failure a user can fix
/// themselves, so it is the one that gets a suggestion rather than only a diagnosis.
fn explain_config(error: &ConfigError) -> String {
    let hint = match error {
        ConfigError::Unparseable { .. } => {
            "\nthe file must have this shape:\n\n  [llm]\n  base_url = \"https://api.deepseek.com\"\n  api_key  = \"sk-...\"\n  model    = \"deepseek-flash\""
        }
        ConfigError::Unusable { .. } => {
            "\nfix the value and start again; nothing was started and no token was minted"
        }
        ConfigError::Unreadable { .. } => "\ncheck the file's permissions",
        // Startup only ever reads; a write failure comes from the panel's first-run form, which
        // reports it on the page rather than through this message.
        ConfigError::Unwritable { .. } => "\ncheck that the deepnest home is writable",
    };
    format!("{error}{hint}")
}

fn token_failure(error: TokenError) -> Failure {
    Failure::new(
        1,
        format!("{error}\ndeepnest cannot start without a control token"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What this command line asks for — the argument list an iterator would have produced.
    fn parse(given: &[&str]) -> Result<Action, Failure> {
        arguments(given.iter().map(|argument| argument.to_string()))
    }

    #[test]
    fn a_bare_start_opens_the_panel() {
        // The README's promise, at the only place it can be kept: no flag means a browser window.
        assert_eq!(parse(&[]).ok(), Some(Action::Run(Opening::Browser)));
    }

    #[test]
    fn the_no_open_flag_starts_without_opening_anything() {
        // What the end-to-end tests pass so that running the suite does not open a window on the
        // machine running it.
        assert_eq!(
            parse(&["--no-open"]).ok(),
            Some(Action::Run(Opening::Never))
        );
    }

    #[test]
    fn the_opening_flag_does_not_take_the_next_argument_with_it() {
        // It carries no value, so an argument after it is still read as one.
        assert_eq!(
            parse(&["--no-open", "--version"]).ok(),
            Some(Action::Version)
        );
    }

    #[test]
    fn asking_for_help_wins_over_not_wanting_a_window() {
        // Both orders, because "help and no window" is one request however it is spelled.
        for given in [["--no-open", "--help"], ["--help", "--no-open"]] {
            assert_eq!(
                parse(&given).ok(),
                Some(Action::Help),
                "{given:?} is a request for help"
            );
        }
    }

    #[test]
    fn an_unknown_argument_is_refused_by_name() {
        let failure = parse(&["--nope"]).expect_err("an unknown argument is refused");
        assert_eq!(failure.code, 2, "a command line error is a usage error");
        assert!(failure.message.contains("--nope"), "{}", failure.message);
    }

    #[test]
    fn the_usage_text_names_the_flag_that_stops_the_browser() {
        // The flag is the switch the e2e harness depends on, so it has to be discoverable without
        // reading the source.
        assert!(USAGE.contains("--no-open"), "{USAGE}");
        assert!(USAGE.contains("open"), "{USAGE}");
    }

    #[test]
    fn no_port_variable_means_the_port_the_design_fixes() {
        // The default is the product's: nothing a person does has to mention a port to get 4270.
        for absent in [None, Some(""), Some("   ")] {
            assert_eq!(
                port_from_env(absent).ok(),
                Some(server::DEFAULT_PORT),
                "{absent:?} is not a request for another port"
            );
        }
    }

    #[test]
    fn a_port_in_the_variable_is_the_port_this_run_wants() {
        assert_eq!(port_from_env(Some("5000")).ok(), Some(5000));
        // Padded is still a number a person typed.
        assert_eq!(port_from_env(Some(" 5100 ")).ok(), Some(5100));
        // And zero is an answer: the operating system picks, and the banner says which.
        assert_eq!(port_from_env(Some("0")).ok(), Some(0));
    }

    #[test]
    fn a_port_that_is_not_one_is_refused_by_name_and_not_fallen_back_on() {
        // The whole point: a run that looks moved must not silently be on 4270, because the caller
        // that sets this variable is the one that cannot have the fixed port.
        for bad in ["forty", "-1", "70000", "42.5", "4270ish"] {
            let failure = match port_from_env(Some(bad)) {
                Err(failure) => failure,
                Ok(port) => panic!("`{bad}` was read as a port: {port}"),
            };
            assert_eq!(failure.code, 2, "a bad variable is a usage error");
            assert!(
                failure.message.contains("DEEPNEST_PORT"),
                "{}",
                failure.message
            );
            assert!(failure.message.contains(bad), "{}", failure.message);
        }
    }

    #[test]
    fn the_usage_text_names_the_variable_that_moves_the_port() {
        assert!(USAGE.contains("DEEPNEST_PORT"), "{USAGE}");
        assert!(USAGE.contains("4270"), "{USAGE}");
    }

    #[test]
    fn a_stop_gives_the_port_back() {
        // What the next start depends on: the bind is the admission, so a stop that left the port
        // taken would make a restart report "already running" about a process that is gone. This is
        // the listener's half; the apps' half is `stop`'s own order test plus the end-to-end run,
        // which is the only place a real app process can be watched dying with its supervisor.
        let server = deepnest::server::start(ServerOptions {
            port: 0,
            ..Default::default()
        })
        .expect("a server on a port the operating system chooses");
        let addr = server.addr();

        let mut running = Running {
            server: Some(server),
            supervisor: Arc::new(deepnest_apps::Supervisor::new()),
        };
        stop::run_down(&mut running);

        let again = std::net::TcpListener::bind(addr)
            .expect("the port must be free once the process has run down");
        drop(again);
    }
}
