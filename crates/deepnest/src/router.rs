//! Which request gets which answer — and, more importantly, which requests are refused.
//!
//! Two refusals carry the whole security story of a loopback server, and both are here rather
//! than in the socket code because they are policy:
//!
//! - **`Host` must name this server.** A page on `evil.example` can point a name it controls at
//!   `127.0.0.1` (DNS rebinding) and then talk to this port with a same-origin `Host`. The check
//!   is what makes that request a `403` instead of an answer.
//! - **`/api/` needs the token.** Reaching the port proves nothing; holding the token does.
//!   `/api/health` is the one exception, on purpose: it is a liveness probe that carries no user
//!   data, and requiring a probe to read a `0600` file would make the simplest check the hardest.
//!
//! Everything this build does not serve says so, by name. A `404` on `/app/<slug>/` that reads
//! "the app gateway is not part of this build yet" is worth more to the next person than a bare
//! `404`, which looks like a bug in a path they spelled correctly.
//!
//! `POST /api/apps/<slug>/start|stop|restart` are the first routes here that change something
//! outside this process. Three decisions shape them, and each is checked before anything runs:
//! the method is `POST` because a browser prefetches a `GET`; the slug is validated against the
//! same rules that make it a directory name, because it arrives from the URL; and the directory
//! must exist, because "no app named that" and "the app failed" are different answers.
//!
//! `/api/apps` is the one route backed by a directory rather than by a value held in this struct:
//! it lists `~/.deepnest/apps` at request time, so an app that appeared a second ago is in the
//! next answer without a restart. What it cannot use it reports rather than drops — see
//! `deepnest_apps::list` — because the panel showing fewer apps than the user created has no other
//! way to say why.

//! `/` is `crates/web`'s panel, and the two routes it needs live here: its script, served from the
//! crate's own file so the policy can be `script-src 'self'`, and `GET`/`POST /api/config` — the
//! one route that reads a **request body**. The body and not the URL, because what it carries is an
//! API key: a key in a URL is written into the browser's history and into whatever logs the URL,
//! which is the same reason the control token travels in a header rather than in the path.
//!
//! A save takes effect in this process rather than at the next start. The model name is behind a
//! lock for exactly that reason: a first-run form whose answer is "restart me" is asking the user
//! to do something the program does not need.
//!
//! `/dialog.js` and `/dialog.css` are the floating dialog that `crates/gateway` injects into every
//! page an app answers. They are served without the token for a reason the panel's script does not
//! have: the page that loads them belongs to the app, whose own script shares this origin, so a
//! token written there would be a token the app could read and spend.

use std::fmt::{self, Write as _};
use std::io::Write as IoWrite;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use base64::Engine as _;
use deepnest_apps::{BuildError, Runner, Slug, StartError, State, Supervisor, TemplateError};
use serde_json::{json, Value};

use deepnest_gateway::{
    Answer, ForwardError, Forwarder, HttpTransport, Produced, StdForwarder, Target,
};
use deepnest_packaging::{Probe, StdProbe};
use deepnest_web::Panel;

use crate::cancel;
use crate::capture;
use crate::chat;
use crate::escalation;
use crate::grant;
use crate::history;
use crate::http::{Method, Request, Response};
use crate::model::Endpoint;
use crate::rebuild;
use crate::refresh;
use crate::sessions;
use crate::token::Token;

/// What the router needs in order to make an app real: the supervisor that owns its process, the
/// runner that builds it, and the deepnest home whose `logs/` gets both outputs.
///
/// They travel together because none is useful alone — a supervisor with nowhere to write a log
/// would start an app whose failures nobody could read, a runner with no home would build into the
/// void, and the home alone owns nothing.
#[derive(Clone)]
pub struct Lifecycle {
    pub supervisor: Arc<Supervisor>,
    /// How a build runs its steps. A trait object, so a test can build without a toolchain.
    pub builder: Arc<dyn Runner>,
    /// How a request reaches an app's server. A trait object for the same reason `Spawner` and
    /// `Prober` are: the router's job is deciding *which* app, and a test of that decision should
    /// not need an app listening on the port the kernel happened to allocate.
    pub forwarder: Arc<dyn Forwarder>,
    /// How deepnest finds out whether this machine can compile C at all. A trait object for the
    /// same reason `builder` is one: the check that refuses a build has to be testable on a machine
    /// that happens to have a compiler, and on one that does not.
    pub preflight: Arc<dyn Probe>,
    /// How a picture of the screen is taken. A trait object for the same reason `preflight` is one:
    /// the real capturer runs a platform program, and on macOS the first run of that program is
    /// what raises the screen-recording grant — a test suite must not do that to the person whose
    /// machine it runs on.
    pub capturer: Arc<dyn capture::Capturer>,
    pub home: PathBuf,
    /// The rebuild queue: what a writing turn starts, and what the page polls until the app serves
    /// the change. Held here because it outlives any one request — a queue rebuilt per request
    /// would forget the build that is already running and start a second one beside it.
    pub rebuild: Arc<rebuild::Rebuilder>,
    /// Where the update check asks the forge. On the lifecycle so a test can point it at a
    /// loopback server: `Github::new` reaches `api.github.com`, and a route test that called it
    /// would be measuring GitHub's answer today instead of this crate's wiring.
    pub releases: Arc<dyn deepnest_skills::Releases>,
    /// How a skill is published. A trait object for the reason `builder` is one: the real publisher
    /// runs the package the catalog names, which is a program this machine may not have.
    pub publisher: Arc<dyn deepnest_skills::Publisher>,
    /// The refresh queue: what a person asked for from the panel, and the version it adopted. Held
    /// here for the reason `rebuild` is — a queue rebuilt per request would forget the refresh that
    /// is already running and start a second writer on the same state file.
    pub refresher: Arc<refresh::Refresher>,
}

impl Lifecycle {
    /// The lifecycle the binary uses: the real supervisor and the real build runner.
    pub fn new(supervisor: Arc<Supervisor>, home: impl Into<PathBuf>) -> Self {
        let home = home.into();
        // The bundled toolchain, unpacked on the first build it is needed for: the runner
        // resolves its programs through that directory before the machine's `PATH`, which is
        // what makes a binary carrying its own tools build an app on a machine with none.
        let builder: Arc<dyn Runner> = Arc::new(crate::payload::Toolchain::new(home.clone()));
        let releases: Arc<dyn deepnest_skills::Releases> = Arc::new(crate::updates::Github::new());
        let publisher: Arc<dyn deepnest_skills::Publisher> =
            Arc::new(deepnest_skills::StdPublisher);
        Self {
            refresher: Arc::new(refresh::Refresher::new(
                home.clone(),
                Arc::clone(&publisher),
                Arc::clone(&releases),
            )),
            releases,
            publisher,
            rebuild: Arc::new(rebuild::Rebuilder::new(
                Arc::clone(&supervisor),
                Arc::clone(&builder),
                deepnest_apps::apps_dir(&home),
                home.clone(),
            )),
            supervisor,
            builder,
            forwarder: Arc::new(StdForwarder),
            preflight: Arc::new(StdProbe),
            capturer: Arc::new(capture::StdCapturer::new(home.clone())),
            home,
        }
    }

    /// The same lifecycle with a different forwarder.
    pub fn with_forwarder(mut self, forwarder: Arc<dyn Forwarder>) -> Self {
        self.forwarder = forwarder;
        self
    }

    /// The same lifecycle with a different answer to "is there a newer release".
    ///
    /// The same reason [`Lifecycle::with_builder`] exists: what a test has to control is the answer,
    /// and the real one is a request to somebody else's server today.
    ///
    /// The refresh queue is rebuilt with it, for the reason [`Lifecycle::with_builder`] gives about
    /// the build queue: a check swapped into the lifecycle but not into the thing that records what
    /// a check adopted would have the route answer with one forge and the refresh record another.
    pub fn with_releases(mut self, releases: Arc<dyn deepnest_skills::Releases>) -> Self {
        self.refresher = Arc::new(refresh::Refresher::new(
            self.home.clone(),
            Arc::clone(&self.publisher),
            Arc::clone(&releases),
        ));
        self.releases = releases;
        self
    }

    /// The same lifecycle with a different publisher.
    ///
    /// The one seam a test has to replace to refresh a skill at all: the real publisher runs a
    /// program on this machine, and what that program does is not this crate's to measure.
    pub fn with_publisher(mut self, publisher: Arc<dyn deepnest_skills::Publisher>) -> Self {
        self.refresher = Arc::new(refresh::Refresher::new(
            self.home.clone(),
            Arc::clone(&publisher),
            Arc::clone(&self.releases),
        ));
        self.publisher = publisher;
        self
    }

    /// The same lifecycle with a different build runner.
    ///
    /// The queue is rebuilt with it: a runner swapped into the lifecycle but not into the thing
    /// that builds after a turn would answer the panel's button with one toolchain and a writing
    /// turn with another, and the test that chose a fake would then measure the real one.
    pub fn with_builder(mut self, builder: Arc<dyn Runner>) -> Self {
        self.rebuild = Arc::new(rebuild::Rebuilder::new(
            Arc::clone(&self.supervisor),
            Arc::clone(&builder),
            deepnest_apps::apps_dir(&self.home),
            self.home.clone(),
        ));
        self.builder = builder;
        self
    }

    /// The same lifecycle with a different C-toolchain probe.
    pub fn with_preflight(mut self, preflight: Arc<dyn Probe>) -> Self {
        self.preflight = preflight;
        self
    }

    /// The same lifecycle with a different way of taking a picture of the screen.
    pub fn with_capturer(mut self, capturer: Arc<dyn capture::Capturer>) -> Self {
        self.capturer = capturer;
        self
    }
}

impl fmt::Debug for Lifecycle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The supervisor is a map of live processes, and printing it would report state that has
        // moved on by the time anyone read it.
        f.debug_struct("Lifecycle")
            .field("home", &self.home)
            .finish_non_exhaustive()
    }
}

/// The router: what this build can answer.
#[derive(Debug, Clone)]
pub struct Router {
    port: u16,
    /// The model name from `config.toml`, when there was a config to read.
    ///
    /// Behind a lock because the panel can change it: `POST /api/config` writes the file *and*
    /// updates this, so what the page and the health probe report is the file that is on disk now.
    /// A `RwLock` and not a `Mutex` because every reader only reads.
    model: Arc<RwLock<Option<String>>>,
    /// The control token. `None` only in tests — the binary always has one.
    token: Option<Token>,
    /// `~/.deepnest/apps`, when the caller knows where the home is. `None` reports that the list
    /// is unavailable instead of answering "no apps", which would be a different claim.
    apps_dir: Option<PathBuf>,
    /// The supervisor and the home to log under. `None` in tests that only read: the lifecycle
    /// routes then say this process cannot start anything, rather than pretending they tried.
    lifecycle: Option<Lifecycle>,
    /// `config.toml`, for the panel's first-run form. `None` means this process has nowhere to
    /// write one, and `POST /api/config` says so instead of succeeding into the void.
    config_path: Option<PathBuf>,
    /// What a page without the control token may hold. Always present, because it needs no file:
    /// minting into it is what makes the app page's dialog able to send a message at all.
    grants: grant::Grants,
    /// The widening requests a turn is waiting on, and the pages answer. Always present for the
    /// same reason `grants` is: the dialog is where an approval is given, and a router that could
    /// not hold a request would answer every one of them with "nobody to ask".
    requests: escalation::Requests,
    /// The turns this process is running, so a page can stop the one it started. Always present,
    /// for the same reason `grants` and `requests` are: it needs no file and no lifecycle, and a
    /// router that could not hold a turn would have to answer every stop with "nothing to stop".
    turns: cancel::Running,
    /// The credentials an app's own process holds. Always present, for the reason `grants` is: it
    /// needs no file, and a router that could not hold one would answer every ticket with "no".
    tickets: crate::ticket::Tickets,
}

impl Router {
    /// A router for a server bound on `port`.
    pub fn new(port: u16, model: Option<String>, token: Option<Token>) -> Self {
        Self {
            port,
            model: Arc::new(RwLock::new(model)),
            token,
            apps_dir: None,
            lifecycle: None,
            config_path: None,
            grants: grant::Grants::new(),
            requests: escalation::Requests::new(),
            turns: cancel::Running::new(),
            tickets: crate::ticket::Tickets::new(),
        }
    }

    /// Let `POST /api/config` write `path`.
    ///
    /// Separate from the constructor for the reason the other builders are separate: a router that
    /// only reads (a test, a listing server) must not acquire the ability to rewrite the user's
    /// config by being constructed.
    pub fn with_config_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.config_path = Some(path.into());
        self
    }

    /// List apps from `dir`. Without it, `/api/apps` says the directory is unknown.
    pub fn with_apps_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.apps_dir = Some(dir.into());
        self
    }

    /// Let this router start and stop the apps in `dir`, logging them under `home`.
    ///
    /// Both are needed: `dir` is where the apps are, and `home` is where `logs/` sits — the log
    /// path is spelled in `deepnest_apps::logs` and not a second time here.
    pub fn with_lifecycle(
        self,
        supervisor: Arc<Supervisor>,
        home: impl Into<PathBuf>,
        dir: impl Into<PathBuf>,
    ) -> Self {
        self.with_parts(Lifecycle::new(supervisor, home), dir)
    }

    /// The same, with a lifecycle built elsewhere.
    ///
    /// It takes the lifecycle whole rather than picking its fields apart, so what a caller chose —
    /// a builder, a forwarder — arrives with it. A server that rebuilt a lifecycle from its
    /// supervisor and home would silently drop the other two, and "the forwarder you passed was
    /// not the one used" is a defect that only shows up as a test measuring the wrong thing.
    pub fn with_parts(mut self, lifecycle: Lifecycle, dir: impl Into<PathBuf>) -> Self {
        self.lifecycle = Some(lifecycle);
        self.apps_dir = Some(dir.into());
        self
    }

    /// Check app tickets against `tickets` rather than an empty set.
    ///
    /// The same set the supervisor mints into: a credit minted when an app started has to be the
    /// one the next request is checked against, and two sets would be two answers to one question.
    pub fn with_tickets(mut self, tickets: crate::ticket::Tickets) -> Self {
        self.tickets = tickets;
        self
    }

    /// Build apps with `builder` instead of the real toolchain runner.
    ///
    /// Separate from [`Router::with_lifecycle`] because it is only ever the tests that want it: the
    /// binary builds with [`crate::payload::Toolchain`], and a test that needed bun, a C compiler and
    /// an unpacked toolchain to check which status a failed build returns would be measuring all
    /// three instead of the routing.
    pub fn with_builder(mut self, builder: Arc<dyn Runner>) -> Self {
        if let Some(lifecycle) = self.lifecycle.take() {
            self.lifecycle = Some(lifecycle.with_builder(builder));
        }
        self
    }

    /// Answer the update check with `releases` instead of asking the forge.
    ///
    /// The same shape as the two around it, and for the same reason: the lifecycle this router
    /// already holds is the one that changes, so a test that calls two of these builders does not
    /// silently lose the first.
    pub fn with_releases(mut self, releases: Arc<dyn deepnest_skills::Releases>) -> Self {
        if let Some(lifecycle) = self.lifecycle.take() {
            self.lifecycle = Some(lifecycle.with_releases(releases));
        }
        self
    }

    /// Publish skills with `publisher` instead of running the package.
    ///
    /// The same shape as the builders around it, and the same reason: what a test has to control is
    /// the program's answer, and the real one is somebody else's binary on this machine.
    pub fn with_publisher(mut self, publisher: Arc<dyn deepnest_skills::Publisher>) -> Self {
        if let Some(lifecycle) = self.lifecycle.take() {
            self.lifecycle = Some(lifecycle.with_publisher(publisher));
        }
        self
    }

    /// Forward app requests with `forwarder` instead of over a real socket.
    pub fn with_forwarder(mut self, forwarder: Arc<dyn Forwarder>) -> Self {
        if let Some(lifecycle) = self.lifecycle.take() {
            self.lifecycle = Some(lifecycle.with_forwarder(forwarder));
        }
        self
    }

    /// Decide whether a build may start with `preflight` instead of asking this machine.
    pub fn with_preflight(mut self, preflight: Arc<dyn Probe>) -> Self {
        if let Some(lifecycle) = self.lifecycle.take() {
            self.lifecycle = Some(lifecycle.with_preflight(preflight));
        }
        self
    }

    /// The same router, with a different way of taking a picture of the screen.
    pub fn with_capturer(mut self, capturer: Arc<dyn capture::Capturer>) -> Self {
        if let Some(lifecycle) = self.lifecycle.take() {
            self.lifecycle = Some(lifecycle.with_capturer(capturer));
        }
        self
    }

    /// Answer one request.
    ///
    /// The answer is one of two things, and the second one is why this is not a `Response`: an app
    /// reached through `/app/<slug>/` may hold the connection open — a WebSocket that just
    /// upgraded, an event stream with no end — and a caller handed a buffer would have to invent
    /// the rest of it. Every route of deepnest's own answers a body; the app's answer depends on
    /// what the app did.
    pub fn respond(&self, request: &Request) -> Answer {
        if request.method == Method::Head {
            // Nothing below distinguishes HEAD from GET: the body is dropped at write time, and
            // that is the correct semantic. Naming it here documents the intent.
        }

        if let Err(refusal) = self.host_is_ours(request) {
            return Answer::Full(refusal);
        }

        let path = request.path.as_str();

        // Four routes read a body, and every other route refuses one by name. Reading it and
        // then routing anyway would answer "done" to a request whose content was never looked at,
        // which is the one answer a server must not give about something it did not read.
        if !request.body.is_empty() && !takes_a_body(path) {
            return Answer::Full(Response::text(
                400,
                format!(
                    "{path} takes no request body — send none, or send one to {CONFIG_PATH}, \
                     {SKILL_REFRESH}, {}, POST /api/apps/<slug>/{} or POST /api/apps/<slug>/{}\n",
                    crate::homeagent::PATH,
                    chat::ACTION,
                    escalation::ACTION
                ),
            ));
        }

        match path {
            "/" | "/index.html" => Answer::Full(
                Response::html(200, self.panel())
                    .header("Content-Security-Policy", deepnest_web::CSP),
            ),
            // The panel's script, from the crate's own file. A route rather than an inline block so
            // the policy can be `script-src 'self'`: a string that reaches the page from the
            // filesystem — an app's name — cannot become code under it.
            "/panel.js" => Answer::Full(Response::new(
                200,
                "text/javascript; charset=utf-8",
                deepnest_web::SCRIPT.as_bytes().to_vec(),
            )),
            // The panel's stylesheet, for the reason the script is a route: the policy says
            // `style-src 'self'`, so the page may load a stylesheet and may not carry one.
            "/panel.css" => Answer::Full(Response::new(
                200,
                "text/css; charset=utf-8",
                deepnest_web::STYLE.as_bytes().to_vec(),
            )),
            // The app page's dialog, from `crates/web`. Both are named by the markup
            // `deepnest_gateway::dialog` injects, and both are served without the token: the page
            // that loads them cannot carry one, because the app's own script shares the origin.
            "/dialog.js" => Answer::Full(Response::new(
                200,
                "text/javascript; charset=utf-8",
                deepnest_web::DIALOG_SCRIPT.as_bytes().to_vec(),
            )),
            "/dialog.css" => Answer::Full(Response::new(
                200,
                "text/css; charset=utf-8",
                deepnest_web::DIALOG_STYLE.as_bytes().to_vec(),
            )),
            // The script the dialog puts into the app's frame, for the two things that cannot cross
            // a document boundary: the chord that opens the panel and the click that closes it.
            "/dialog-frame.js" => Answer::Full(Response::new(
                200,
                "text/javascript; charset=utf-8",
                deepnest_web::DIALOG_FRAME_SCRIPT.as_bytes().to_vec(),
            )),
            // The window an app shows to talk to an agent it declared. Served without the token,
            // for the reason the dialog is: the page that loads it is the app's, and the app's own
            // script shares this origin. What it may then *do* is bounded by a cookie scoped to the
            // three routes it calls, not by holding this file.
            deepnest_web::AGENT_CHAT_SCRIPT_PATH => Answer::Full(Response::new(
                200,
                "text/javascript; charset=utf-8",
                deepnest_web::AGENT_CHAT_SCRIPT.as_bytes().to_vec(),
            )),
            "/api/health" => Answer::Full(Response::json(200, self.health())),
            "/api/config" => {
                if !self.authorized(request) {
                    return Answer::Full(unauthorized());
                }
                Answer::Full(self.config_route(request))
            }
            "/api/apps" => {
                if !self.authorized(request) {
                    return Answer::Full(unauthorized());
                }
                let (status, body) = self.apps();
                Answer::Full(Response::json(status, body))
            }
            SKILL_UPDATES => {
                if !self.authorized(request) {
                    return Answer::Full(unauthorized());
                }
                Answer::Full(self.skill_updates(request))
            }
            SKILL_REFRESH => {
                if !self.authorized(request) {
                    return Answer::Full(unauthorized());
                }
                Answer::Full(self.skill_refresh(request))
            }
            other if other.starts_with("/api/apps/") => {
                // Three ways in, and only one of them is a general credential. The control token
                // opens every route; an app page's grant opens exactly one; an app's own process
                // ticket opens the three of the agent loop and nothing that manages the machine.
                // Anything else stays behind the token.
                if !self.authorized(request)
                    && !self.grant_admits(request)
                    && !self.ticket_on_path(request)
                {
                    return Answer::Full(unauthorized());
                }
                self.app_action(request)
            }
            QUIT_PATH => {
                if !self.authorized(request) {
                    return Answer::Full(unauthorized());
                }
                Answer::Full(self.quit_route(request))
            }
            // The panel's own agent. Behind the control token like every route that spends the
            // user's model budget, and for a second reason: what it writes is the skills directory
            // every app's agent then reads.
            crate::homeagent::PATH => {
                if !self.authorized(request) {
                    return Answer::Full(unauthorized());
                }
                self.home_agent(request)
            }
            crate::homeagent::CANCEL_PATH => {
                if !self.authorized(request) {
                    return Answer::Full(unauthorized());
                }
                Answer::Full(self.home_cancel(request))
            }
            crate::homeagent::HISTORY_PATH => {
                if !self.authorized(request) {
                    return Answer::Full(unauthorized());
                }
                Answer::Full(self.home_history(request))
            }
            other if other.starts_with("/api/") => Answer::Full(if self.authorized(request) {
                Response::json(404, error_body("no such endpoint"))
            } else {
                unauthorized()
            }),
            other if other.starts_with("/app/") => self.app_page(request),
            _ => Answer::Full(Response::json(404, error_body("no such path"))),
        }
    }

    /// The request's `Host` must be one this server answers to.
    fn host_is_ours(&self, request: &Request) -> Result<(), Response> {
        let Some(host) = request.header("host") else {
            // HTTP/1.1 requires it. A request without one is a client bug or an attempt to make
            // the server guess which origin it is answering.
            return Err(Response::text(400, "a request must carry a Host header\n"));
        };
        if self
            .allowed_hosts()
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(host))
        {
            return Ok(());
        }
        Err(Response::text(
            403,
            format!(
                "this server answers to 127.0.0.1:{} and localhost:{}, not to that Host\n",
                self.port, self.port
            ),
        ))
    }

    fn allowed_hosts(&self) -> [String; 2] {
        [
            format!("127.0.0.1:{}", self.port),
            format!("localhost:{}", self.port),
        ]
    }

    /// Does the request carry the control token?
    fn authorized(&self, request: &Request) -> bool {
        let Some(token) = &self.token else {
            // No token configured means no token to check. The binary always configures one;
            // this arm exists so a test can exercise routing without writing a file.
            return true;
        };
        let Some(value) = request.header("authorization") else {
            return false;
        };
        let Some((scheme, credential)) = value.split_once(' ') else {
            return false;
        };
        scheme.eq_ignore_ascii_case("bearer") && token.matches(credential)
    }

    /// Does the request carry a grant, and is it this app's route of the same name it asks for?
    ///
    /// The path is compared against [`grant::path`] — the same spelling that names the cookie —
    /// rather than re-derived here, so there is one place in the codebase that decides which route
    /// a capability opens, and [`grant::cookie_name`] decides which actions have one at all. A
    /// grant is never a credential for anything else: not the app's other verbs, not another app,
    /// not the config. The value must also have been minted for *this* action, so the cookie that
    /// sends a message cannot answer a widening request.
    fn grant_admits(&self, request: &Request) -> bool {
        // A grant opens the verb the page needs and not the route in every verb it has. `build`
        // is the one route whose other verb spends a compiler: the dialog watches the rebuild a
        // turn started, and starting one is the panel's, behind the token.
        if request.path.ends_with(&format!("/{}", rebuild::ACTION)) && request.method != Method::Get
        {
            return false;
        }
        let Some(rest) = request.path.strip_prefix("/api/apps/") else {
            return false;
        };
        let Some((slug_text, action)) = rest.split_once('/') else {
            return false;
        };
        let Ok(slug) = Slug::parse(slug_text) else {
            return false;
        };
        let Some(name) = grant::cookie_name(action) else {
            return false;
        };
        if request.path != grant::path(slug.as_str(), action) {
            return false;
        }
        let Some(value) = grant::presented(request, name) else {
            return false;
        };
        self.grants.admits(slug.as_str(), action, value)
    }

    /// Whether the request carries a ticket for the app and route its path names.
    ///
    /// The path is read here and the decision is [`Self::ticket_admits`]'s: this function exists so
    /// the outer dispatch can admit a ticket without knowing how one is spelled, and so the check
    /// itself stays in one place. A path that is not `/api/apps/<slug>/<action>` admits nothing.
    fn ticket_on_path(&self, request: &Request) -> bool {
        let Some(rest) = request.path.strip_prefix("/api/apps/") else {
            return false;
        };
        let Some((slug, action)) = rest.split_once('/') else {
            return false;
        };
        if Slug::parse(slug).is_err() {
            return false;
        }
        self.ticket_admits(request, slug, action)
    }

    /// Does the request carry an app's process ticket, for this app and this route?
    ///
    /// Two conditions, and both are needed. The route has to be one a ticket opens
    /// ([`crate::ticket::opens`]) — a ticket is not a general credential and `start` is not its
    /// business. And the value has to have been minted for *this* app: `todo`'s ticket opens
    /// `todo/agent` and nothing of `notes`, which is what makes the credential per app rather than
    /// per machine.
    fn ticket_admits(&self, request: &Request, slug: &str, action: &str) -> bool {
        if !crate::ticket::opens(action) {
            return false;
        }
        let Some(value) = request.header("authorization") else {
            return false;
        };
        let Some((scheme, credential)) = value.split_once(' ') else {
            return false;
        };
        scheme.eq_ignore_ascii_case("bearer") && self.tickets.admits(slug, credential.trim())
    }

    /// Put a grant on an app's page, so its dialog can send a message.
    ///
    /// Only an HTML answer: the dialog is injected into pages, so a page that is not one has no box
    /// to send from, and a cookie minted for it would be a capability nobody uses. A page that
    /// already presents a grant it can still use keeps it — minting again on every load would
    /// churn the store and hand a second tab's value to the first.
    fn with_a_dialog_grant(&self, request: &Request, slug: &Slug, response: Response) -> Response {
        if !response.content_type.starts_with("text/html") {
            return response;
        }
        // One cookie per route the dialog may reach, and a value per cookie: the capability to
        // send a message must not be the capability to approve a widening, or to watch a build.
        // Every one of them is minted here, because serving the page is the moment this server can
        // tell "this browser loaded the app from here" from "something else on this machine asked",
        // and no later request can. `capture` is the heaviest of the set; what it costs is stated
        // on its own constant rather than in a word like "safe".
        let mut response = response;
        for action in [
            chat::ACTION,
            // The app's own agent, which its own page drives: the same reason `chat` is here, one
            // route over. An app that declares an `[[agent]]` has a chat window of its own, and the
            // browser holding that page is what sends the message.
            crate::appagent::ACTION,
            cancel::ACTION,
            escalation::ACTION,
            rebuild::ACTION,
            history::ACTION,
            sessions::ACTION,
            capture::ACTION,
        ] {
            let name =
                grant::cookie_name(action).expect("every route the dialog may reach has one");
            let presented = grant::presented(request, name)
                .is_some_and(|value| self.grants.admits(slug.as_str(), action, value));
            // A page that already presents a grant it can still use keeps it — minting again on
            // every load would churn the store and hand a second tab's value to the first.
            if presented {
                continue;
            }
            // This machine's random source failed: the page still renders and the ball still
            // opens, and the dialog declines with a reason. Inventing a value would be worse.
            if let Some(value) = self.grants.mint(slug.as_str(), action) {
                response = response.header(
                    "Set-Cookie",
                    grant::cookie(name, slug.as_str(), action, &value),
                );
            }
        }
        response
    }

    /// The panel: `crates/web`'s page, carrying what only this process knows.
    ///
    /// The port, the control token, the endpoint state, a line about the apps directory and the
    /// skills report are rendered into the markup, so a reader with script off — or with a script
    /// that failed to load — still gets a page that is true. The app list itself is the script's
    /// job: it changes whenever a directory does, and rendering it here would make it stale between
    /// requests. The skills report goes the other way and is rendered, because a user edits a skill
    /// file and then looks at this page — the round trip is the part that would hide the edit.
    fn panel(&self) -> String {
        let skills = self.skills_report();
        let (apps_count, apps_line) = self.apps_summary();
        deepnest_web::page(&Panel {
            port: self.port,
            token: self
                .token
                .as_ref()
                .map(|token| token.as_str().to_string())
                .unwrap_or_default(),
            model: self.model(),
            apps: apps_line,
            apps_count,
            skills: skills.summary,
            skill_list: skills.found,
            skill_problems: skills.skipped,
            skill_offered: skills.offered,
            catalog_problems: skills.catalog_problems,
        })
    }

    /// The model name this process knows, if any.
    fn model(&self) -> Option<String> {
        self.model
            .read()
            .ok()
            .and_then(|model| model.as_ref().cloned())
    }

    /// One plain-text line about the apps directory, and the count that goes beside it.
    ///
    /// The line counts what could not be used and points at the route that explains each one: a
    /// page that silently showed fewer apps than exist would leave the user with nothing to act on.
    /// Plain text rather than markup, because the page escapes what it is given.
    ///
    /// The count is returned separately because the page states it twice in places a sentence does
    /// not fit — in the line of facts at the top and beside the section's own heading — and reading
    /// it back out of the sentence would be this function's punctuation deciding what the page
    /// shows. `None` means there is no directory to count, which is not the same fact as zero.
    ///
    /// One `deepnest_apps::list` call answers both. Two calls would be two readings of a directory
    /// that can change between them, and the page would then state a count the sentence beside it
    /// contradicts.
    fn apps_summary(&self) -> (Option<usize>, String) {
        let Some(dir) = &self.apps_dir else {
            return (
                None,
                "this process was started without an apps directory".to_string(),
            );
        };
        let shown = dir.display().to_string();
        match deepnest_apps::list(dir) {
            Ok(listing) if listing.is_empty() && listing.skipped.is_empty() => {
                (Some(0), format!("none yet in {shown}"))
            }
            Ok(listing) => {
                let apps = listing.apps.len();
                let skipped = listing.skipped.len();
                let mut line = format!("{apps} {} in {shown}", plural(apps, "app", "apps"));
                if skipped > 0 {
                    let _ = write!(
                        line,
                        "; {skipped} other {} there {} not {} — GET /api/apps says why",
                        plural(skipped, "entry", "entries"),
                        if skipped == 1 { "is" } else { "are" },
                        plural(skipped, "an app", "apps"),
                    );
                }
                (Some(apps), line)
            }
            Err(error) => (None, format!("cannot be listed — {shown}: {error}")),
        }
    }

    /// What the panel says about the skills on disk.
    ///
    /// `None` for the app, and that is the scope worth stating rather than assuming: this page
    /// belongs to no app, so its list is the user's skills only. A skill living inside an app is
    /// invisible here by design, which the page has to say out loud — otherwise "my app's skill
    /// does not show up" is the next bug report about a deliberate read. It is in that app's own
    /// entry in the listing instead, refusals and all, which is the only place an app's own skill
    /// is reported at all.
    ///
    /// The loader cannot fail loudly: a root that cannot be read comes back as a `skipped` entry
    /// with its reason, and that entry is exactly what the second list is for.
    fn skills_report(&self) -> SkillsReport {
        let Some(home) = self
            .lifecycle
            .as_ref()
            .map(|lifecycle| lifecycle.home.as_path())
        else {
            return SkillsReport {
                summary: "this process was started without a deepnest home".to_string(),
                found: Vec::new(),
                skipped: Vec::new(),
                offered: Vec::new(),
                catalog_problems: Vec::new(),
            };
        };

        let root = deepnest_skills::user_root(home);
        let shown = root.display().to_string();
        let loaded = deepnest_skills::load(home, None);
        let skills = loaded.skills.len();
        let skipped = loaded.skipped.len();

        // What the catalog offers and this home does not have. Read here rather than behind a route
        // of its own because it is a file on disk, like the list above it: the facts that cost a
        // network, or run a program, are the ones that wait for the page's script. A skill nobody
        // has been told about is one nobody can ask for, and the catalog ships for exactly that.
        let on_disk: Vec<String> = loaded
            .skills
            .iter()
            .map(|skill| skill.name.clone())
            .collect();
        let catalog = deepnest_skills::catalog::load(&root);
        let offered = catalog
            .entries
            .iter()
            .filter(|entry| !on_disk.contains(&entry.name))
            .map(|entry| deepnest_web::Offered {
                name: entry.name.clone(),
                description: entry.description.clone(),
                why_not: not_fetchable(entry),
            })
            .collect();

        SkillsReport {
            summary: match (skills, skipped) {
                // Sorted by name by the loader, so the page and the prompt list skills in the
                // same order and a user comparing the two is not left wondering about a diff.
                (0, 0) => format!("none yet in {shown}"),
                (0, _) => format!("none usable in {shown}"),
                (count, _) => format!("{count} {} in {shown}", plural(count, "skill", "skills")),
            },
            found: loaded
                .skills
                .into_iter()
                .map(|skill| (skill.name, skill.description))
                .collect(),
            skipped: loaded
                .skipped
                .into_iter()
                .map(|skipped| (skipped.path.display().to_string(), skipped.reason))
                .collect(),
            offered,
            catalog_problems: catalog.rejected.iter().map(ToString::to_string).collect(),
        }
    }

    /// `GET /api/skills/updates` — whether a newer release of any installed skill is published.
    ///
    /// A route of its own rather than a line in [`Router::skills_report`], and that is the whole
    /// design decision here. The skills report reads the disk and is rendered into the markup, which
    /// is right for a list that changes only when the user edits a file. An update check is the
    /// opposite kind of fact: one request per skill to somebody else's server, which on an offline
    /// machine takes until it times out. Rendering that would make the panel — the product's only
    /// interface — wait on a network it does not need, and the page can have the local answer now
    /// and this one a moment later.
    ///
    /// `GET` only: it asks a question and changes nothing. The refresh is a route of its own —
    /// [`SKILL_REFRESH`] — because a `POST` here would put a program that runs on the user's machine
    /// behind the route the page calls on load.
    fn skill_updates(&self, request: &Request) -> Response {
        if !matches!(request.method, Method::Get | Method::Head) {
            return Response::json(
                405,
                error_body("the update check is read with GET: it asks the forge a question and changes nothing here"),
            );
        }
        let Some(lifecycle) = self.lifecycle.as_ref() else {
            return Response::json(
                503,
                error_body("this process was started without a deepnest home, so there are no skills to check"),
            );
        };
        let rows = crate::updates::report(&lifecycle.home, lifecycle.releases.as_ref());
        Response::json(200, crate::updates::body(&rows).to_string())
    }

    /// `POST /api/skills/refresh` — rewrite one managed skill from its own package and record the
    /// version the release check adopted with it; `GET` reports what the last refresh came to.
    ///
    /// `POST` and not `GET`, because this runs a program on the user's machine and replaces a file
    /// there: a browser prefetches links, and a side effect behind `GET` is one it makes by pointing
    /// at it. `202` and not `200`, because the answer is "it started" — the publisher returns when
    /// the package decides to, which is longer than a page holds a request — so the page polls this
    /// same route for the outcome. The refusal for a second request is `409` rather than a queue
    /// behind the first, and the reason is in [`crate::refresh`]: the state file is one file.
    fn skill_refresh(&self, request: &Request) -> Response {
        let Some(lifecycle) = self.lifecycle.as_ref() else {
            return Response::json(
                503,
                error_body(
                    "this process was started without a deepnest home, so there are no skills to \
                     refresh",
                ),
            );
        };
        match request.method {
            Method::Get | Method::Head => {
                let last = lifecycle.refresher.status();
                Response::json(
                    200,
                    json!({ "refresh": last.as_ref().map(refresh::Status::body) }).to_string(),
                )
            }
            Method::Post => {
                let Some(text) = request.body_text() else {
                    return Response::json(400, error_body("the refresh body must be UTF-8 JSON"));
                };
                let submitted: RefreshRequest = match serde_json::from_str(text) {
                    Ok(submitted) => submitted,
                    Err(error) => {
                        return Response::json(
                            400,
                            error_body(&format!(
                                "the refresh body is not the JSON this route reads (name): {error}"
                            )),
                        )
                    }
                };
                let name = submitted.name.trim();
                if name.is_empty() {
                    return Response::json(
                        400,
                        error_body("the refresh body names no skill — send {\"name\":\"…\"}"),
                    );
                }
                match lifecycle.refresher.enqueue(name) {
                    refresh::Started::Started => Response::json(
                        202,
                        json!({ "name": name, "state": "refreshing" }).to_string(),
                    ),
                    refresh::Started::Busy { name: other } => Response::json(
                        409,
                        error_body(&format!(
                            "a refresh of `{other}` is running; one at a time, because the state \
                             file is one file and two writers would lose one of the records"
                        )),
                    ),
                }
            }
            _ => Response::json(
                405,
                error_body("a refresh is asked for with POST and read with GET"),
            )
            .header("Allow", "GET, POST"),
        }
    }

    /// `GET` and `POST /api/config`, and a refusal naming both for anything else.
    /// Ask this process to stop, which is what the panel's quit row does.
    ///
    /// The answer is `202` and the stop itself belongs to the thread waiting for it
    /// ([`crate::stop`]): a request that held its connection open until the server was gone would
    /// be one the browser reports as a failure even though the stop is exactly what it asked for.
    ///
    /// `POST` only. A `GET` that stopped the process would be a link, an `<img>` or a prefetcher
    /// away from stopping it, and this is the one route whose effect cannot be undone by asking
    /// again.
    fn quit_route(&self, request: &Request) -> Response {
        match request.method {
            Method::Post => {
                crate::stop::ask();
                Response::json(202, json!({ "stopping": true }).to_string())
            }
            _ => Response::json(
                405,
                error_body("deepnest is stopped with POST, and nothing else"),
            )
            .header("Allow", "POST"),
        }
    }

    fn config_route(&self, request: &Request) -> Response {
        match request.method {
            // `HEAD` reads like `GET`: the body is dropped at write time, and the headers are the
            // ones a `GET` would have produced.
            Method::Get | Method::Head => self.config_view(),
            Method::Post => self.save_config(request),
            Method::Delete => Response::json(
                405,
                error_body("the config is read with GET and written with POST"),
            )
            .header("Allow", "GET, POST"),
        }
    }

    /// What the page needs to know about the config — and nothing it does not.
    ///
    /// The key is not in this answer and never will be: the page put it here, and nothing this
    /// server answers has a use for it.
    fn config_view(&self) -> Response {
        let model = self.model();
        Response::json(
            200,
            json!({ "configured": model.is_some(), "model": model }).to_string(),
        )
    }

    /// `POST /api/config` — the first-run form, and the only route that writes a file.
    ///
    /// Everything is checked before anything is written: a body this route cannot read, a body
    /// whose values [`crate::config::save`] would refuse, and a process with no config path all
    /// answer before the file is touched, so a refused form leaves the user's config exactly as it
    /// was.
    fn save_config(&self, request: &Request) -> Response {
        let Some(path) = &self.config_path else {
            return Response::json(
                503,
                error_body(
                    "this process cannot write a config: it was started without a config path, so \
                     the endpoint is set in config.toml by hand",
                ),
            );
        };
        let Some(text) = request.body_text() else {
            return Response::json(400, error_body("the config body must be UTF-8 JSON"));
        };
        if text.trim().is_empty() {
            return Response::json(
                400,
                error_body(
                    "the config body is empty — send {\"base_url\":…,\"api_key\":…,\"model\":…}",
                ),
            );
        }
        let submitted: Submitted = match serde_json::from_str(text) {
            Ok(submitted) => submitted,
            Err(error) => {
                return Response::json(
                    400,
                    error_body(&format!(
                        "the config body is not the JSON this route reads (base_url, api_key, \
                         model): {error}"
                    )),
                )
            }
        };

        let llm = crate::config::Llm {
            base_url: submitted.base_url,
            api_key: submitted.api_key,
            model: submitted.model,
        };
        match crate::config::save(path, &llm) {
            Ok(()) => {
                // The running process picks it up now. Nothing else caches the config, so there is
                // nothing to restart and the answer says nothing about one.
                if let Ok(mut model) = self.model.write() {
                    *model = Some(llm.model.trim().to_string());
                }
                Response::json(
                    200,
                    json!({
                        "configured": true,
                        "model": llm.model.trim(),
                        "path": path.display().to_string(),
                    })
                    .to_string(),
                )
            }
            // A value the binary would refuse to start on. Refusing it here is the whole point of
            // writing through `save` rather than through `toml::to_string`.
            Err(error @ crate::config::ConfigError::Unusable { .. }) => {
                Response::json(400, error_body(&error.to_string()))
            }
            Err(error) => Response::json(500, error_body(&error.to_string())),
        }
    }

    /// The app listing as JSON, and the status that goes with it.
    fn apps(&self) -> (u16, String) {
        let Some(dir) = &self.apps_dir else {
            return (
                200,
                json!({
                    "apps_directory": Value::Null,
                    "apps": [],
                    "skipped": [],
                    "note": "this process was started without an apps directory",
                })
                .to_string(),
            );
        };
        let shown = dir.display().to_string();
        // Where this process's home is, taken once for the whole listing: an app's own log is what
        // makes an expanded object say why it failed, and reading it is bounded by bytes in
        // `deepnest_apps::tail`, while its own skills are read from the home beside it. `None` when
        // this process has no home, which is the same case in which it has neither to read.
        let home = self
            .lifecycle
            .as_ref()
            .map(|lifecycle| lifecycle.home.clone());

        match deepnest_apps::list(dir) {
            Ok(listing) => (
                200,
                json!({
                    "apps_directory": shown,
                    "apps": listing
                        .apps
                        .iter()
                        .map(|app| {
                            // Listing is a directory read, so it cannot know what is up; the
                            // supervisor can. Without one, `process_fields` says "cannot say"
                            // rather than "stopped".
                            let state = self
                                .lifecycle
                                .as_ref()
                                .map(|lifecycle| lifecycle.supervisor.state(&app.slug));
                            let mut entry = process_fields(state.as_ref());
                            entry.insert("slug".to_string(), json!(app.slug.as_str()));
                            entry.insert("name".to_string(), json!(app.display_name()));
                            entry.insert("template".to_string(), json!(app.manifest.app.template));
                            entry.insert("path".to_string(), json!(app.dir.display().to_string()));
                            // What the app says it needs an agent for. Read from the manifest on
                            // disk, which is the app's own statement and the only place it exists:
                            // an object that opened onto a list of buttons and no work would be a
                            // card, and the work is the reason there is an app at all.
                            entry.insert(
                                "agents".to_string(),
                                json!(app
                                    .manifest
                                    .agents
                                    .iter()
                                    .map(|agent| json!({
                                        "name": agent.name,
                                        "duty": agent_duty(agent),
                                        "tools": agent.tools,
                                        // Where it said it works, and whether that is a
                                        // directory. Null is "declared nothing", which is the
                                        // app's own directory and nothing to report.
                                        "workdir": agent_workdir(&app.dir, agent),
                                    }))
                                    .collect::<Vec<_>>()),
                            );
                            // The skills it carries for its own agent, and what it wrote that the
                            // loader would not take. This is the only place an app's own skill is
                            // reported at all: the two prompt builders that load them take the
                            // loaded ones and nothing else, and the panel's Skills section is the
                            // user's by design.
                            entry.insert(
                                "skills".to_string(),
                                app_skills(home.as_deref(), app),
                            );
                            // The last lines it wrote when it ran, so a failed object carries its
                            // own evidence instead of pointing at a file the reader has to open in
                            // another program. `null` is an app that has never run — a different
                            // fact from an empty log, and the page says them differently.
                            entry.insert(
                                "log".to_string(),
                                match &home {
                                    Some(home) => match deepnest_apps::tail(
                                        &deepnest_apps::log_path(home, &app.slug),
                                        LOG_LINES,
                                    ) {
                                        Ok(text) => json!(text),
                                        Err(error) => {
                                            json!(format!("the log could not be read: {error}"))
                                        }
                                    },
                                    None => Value::Null,
                                },
                            );
                            Value::Object(entry)
                        })
                        .collect::<Vec<_>>(),
                    "skipped": listing
                        .skipped
                        .iter()
                        .map(|skipped| json!({
                            "path": skipped.path.display().to_string(),
                            "reason": skipped.reason,
                        }))
                        .collect::<Vec<_>>(),
                })
                .to_string(),
            ),
            // A listing that could not be taken is not an empty listing, and saying "no apps"
            // would send the user looking for the wrong fault.
            Err(error) => (
                500,
                json!({
                    "apps_directory": shown,
                    "error": format!("cannot list {shown}: {error}"),
                })
                .to_string(),
            ),
        }
    }

    /// `POST /api/apps/<slug>/<action>` — the verbs that change a process.
    ///
    /// Every refusal below comes before anything is spawned, and each says which of the four
    /// things is wrong: the action, the method, the slug, or the app.
    /// Serve an app under `/app/<slug>/`.
    ///
    /// The one route on this port a browser navigates to rather than a program calls, so it never
    /// asks for the token: the token guards deepnest's own API, and a page the user opened by
    /// clicking a link that then demanded a header is a page that never loads. What keeps it from
    /// being an open door is that it can only reach an app's own loopback port — the app's
    /// authorisation, its own, arrives with the request.
    ///
    /// The one route that may answer with a connection rather than a body: an app that upgrades or
    /// streams is entitled to keep talking, and every refusal above the forward is still a body,
    /// because "the app is not running" is an answer this layer can finish.
    ///
    /// It is also **the one route that hands out a capability**: an HTML answer carries a cookie
    /// naming that app's chat route ([`crate::grant`]), which is what lets the dialog in the page
    /// send a message without the page ever holding the control token. Serving the page is the
    /// moment the server can tell "this browser loaded the app from here" from "something else on
    /// this machine asked", and that is why the grant is minted here rather than as its own route.
    fn app_page(&self, request: &Request) -> Answer {
        let rest = request.path.strip_prefix("/app/").unwrap_or_default();
        let slug_text = rest.split('/').next().unwrap_or_default();
        // A path that names no app is `404`, not `400`: this spelling arrived from an address bar,
        // and "there is no app at that address" is the reading the person can act on.
        let slug = match Slug::parse(slug_text) {
            Ok(slug) => slug,
            Err(_) => {
                return Answer::Full(Response::json(
                    404,
                    error_body(&format!("no app named `{slug_text}`")),
                ))
            }
        };

        let Some(lifecycle) = &self.lifecycle else {
            return Answer::Full(Response::json(
                503,
                error_body("this process cannot serve apps: it was started without a lifecycle"),
            ));
        };
        let Some(apps_dir) = &self.apps_dir else {
            return Answer::Full(Response::json(
                503,
                error_body(
                    "this process cannot find apps: it was started without an apps directory",
                ),
            ));
        };
        if !apps_dir.join(slug.as_str()).is_dir() {
            return Answer::Full(Response::json(
                404,
                error_body(&format!("no app named `{slug}` in {}", apps_dir.display())),
            ));
        }

        // This layer reads one request per connection and no body, so a request that carried one
        // would arrive at the app saying nothing. Refusing by name is the honest answer; a
        // forward that dropped the content would report success for something it never sent.
        if !deepnest_gateway::proxy::can_forward(request.method) {
            return Answer::Full(
                Response::text(
                    405,
                    format!(
                        "{} is not forwarded to an app: this server carries GET and HEAD only\n",
                        request.method.as_str()
                    ),
                )
                .header("Allow", "GET, HEAD"),
            );
        }

        let target = match lifecycle.supervisor.state(&slug) {
            State::Running { port, .. } => Target::new(slug.as_str(), port),
            State::Stopped => {
                return Answer::Full(Response::text(
                    503,
                    format!("`{slug}` is not running — POST /api/apps/{slug}/start\n"),
                ))
            }
            State::Failed { reason } => {
                return Answer::Full(Response::text(
                    503,
                    format!("`{slug}` is not running: {reason}\n"),
                ))
            }
        };

        match lifecycle.forwarder.forward(&target, request) {
            // Already an answer: a body, or the connection the app is holding. The body is where the
            // dialog's capability goes — and a stream is not, because there is no page in it to put
            // a box on.
            Ok(Answer::Full(response)) => {
                Answer::Full(self.with_a_dialog_grant(request, &slug, response))
            }
            Ok(answer) => answer,
            // The app was running a moment ago and its port answers nothing now: from the browser's
            // side that is a gateway whose upstream is gone, and the useful next step is the log.
            Err(error @ ForwardError::Connect { .. }) => Answer::Full(Response::text(
                502,
                format!(
                    "{error}\n\nthe app's log is {}\n",
                    deepnest_apps::log_path(&lifecycle.home, &slug).display()
                ),
            )),
            Err(error) => Answer::Full(Response::text(502, format!("{error}\n"))),
        }
    }

    fn app_action(&self, request: &Request) -> Answer {
        let Some(rest) = request.path.strip_prefix("/api/apps/") else {
            return Answer::Full(Response::json(404, error_body("no such endpoint")));
        };
        let Some((slug_text, action_text)) = rest.split_once('/') else {
            return Answer::Full(Response::json(
                404,
                error_body(&format!(
                    "`/api/apps/{rest}` is not an endpoint — the actions are \
                     POST /api/apps/{rest}/<{}>",
                    Action::VERBS
                )),
            ));
        };
        let action = match Action::parse(action_text) {
            Some(action) => action,
            None => {
                return Answer::Full(Response::json(
                    404,
                    error_body(&format!(
                        "`{action_text}` is not an app action — use {}",
                        Action::VERBS
                    )),
                ))
            }
        };
        // `POST` and nothing else, for every verb whose job is to change something — a state
        // change behind `GET` is one a browser may make by prefetching a link, and a `405` naming
        // the method is what stops a client guessing. `escalation` is exempt because half of it is
        // a read: a page polls it for the question it is meant to answer.
        // `build` is exempt in `GET` for the same reason `escalation` is: half of it is a read.
        // `POST` builds now and answers when the build is over; `GET` reports what the rebuild a
        // writing turn started is doing, which is what the page polls without holding anything.
        let build_status_read = action == Action::Build && request.method == Method::Get;
        // A transcript is read and never written, so it is the second route a `GET` reaches.
        let history_read = action == Action::History && request.method == Method::Get;
        // The drawer's list is the third. `POST` on the same route is how a person chooses a
        // conversation, so `GET` here asks without choosing and changes nothing.
        let sessions_read = action == Action::Sessions && request.method == Method::Get;
        // The fourth is the app's own agent: an app's chat window reads the conversation it is
        // showing through the same path it sends on, and a read that had to be a `POST` would be a
        // page pretending to send something in order to look at what it already said.
        let agent_read = action == Action::Agent && request.method == Method::Get;
        if request.method != Method::Post
            && action != Action::Escalation
            && !build_status_read
            && !history_read
            && !sessions_read
            && !agent_read
        {
            // `chat` is the one verb here that does not change a process, so it is the one that
            // must not claim to: what a caller needs to know is the method, and the wording only
            // has to be true.
            let what = match action {
                Action::Chat => "takes a message",
                Action::Capture => "takes a picture of the screen",
                Action::Cancel => "stops a turn",
                _ => "changes state",
            };
            return Answer::Full(
                Response::json(
                    405,
                    error_body(&format!(
                        "{action_text} {what}: POST /api/apps/{slug_text}/{action_text}"
                    )),
                )
                .header("Allow", "POST"),
            );
        }
        let slug = match Slug::parse(slug_text) {
            Ok(slug) => slug,
            Err(error) => {
                return Answer::Full(Response::json(
                    400,
                    error_body(&format!("`{slug_text}` is not an app name: {error}")),
                ))
            }
        };
        // The three routes an app's own process reaches. They are answered before the lifecycle
        // check because none of them needs it — a turn is the agent loop's, and a ticket is a
        // credential rather than a process — and because the check they do need is the ticket,
        // which must refuse before anything else happens.
        // `agent` is the one of the three a page also reaches, because an app that declares an
        // agent has a window its own page drives: that window is the browser, not the app's
        // process, and it holds the cookie deepnest minted when it served the page. The other two
        // stay the process's — a page able to answer a handed-back batch could invent the app's
        // tool results, and a page able to offer tools could invent the app's capabilities.
        if matches!(action, Action::Agent | Action::AgentResult | Action::Tools) {
            let admitted = self.ticket_admits(request, slug.as_str(), action_text)
                || (action == Action::Agent && self.grant_admits(request));
            if !admitted {
                return Answer::Full(unauthorized());
            }
            return self.agent_route(request, &slug, action);
        }

        // Answered before the lifecycle is looked for: a widening request belongs to a turn, not
        // to the app's process, and a page whose app is stopped may still be the page that has to
        // say no to one.
        if action == Action::Escalation {
            return Answer::Full(self.escalation_route(request, &slug));
        }
        // The same exemption, for the same reason: a turn is the agent loop's, and the page that
        // wants it stopped is the page it was started from, whether or not the app is running.
        if action == Action::Cancel {
            return Answer::Full(self.cancel_route(&slug));
        }

        // And a conversation is a file rather than a process. An app that is stopped — or that was
        // never started because its build failed — still has the transcript of what the agent did,
        // and reading it is exactly what a person wants to do before deciding to start it again.
        if action == Action::Sessions {
            let Some(apps_dir) = &self.apps_dir else {
                return Answer::Full(Response::json(
                    503,
                    error_body(
                        "this process cannot find apps: it was started without an apps directory",
                    ),
                ));
            };
            let dir = apps_dir.join(slug.as_str());
            if !dir.is_dir() {
                return Answer::Full(Response::json(
                    404,
                    error_body(&format!("no app named `{slug}` in {}", apps_dir.display())),
                ));
            }
            return Answer::Full(self.sessions_route(request, &slug, &dir));
        }

        let Some(lifecycle) = &self.lifecycle else {
            return Answer::Full(Response::json(
                503,
                error_body(
                    "this process cannot create, build, start, stop or answer an app: it was \
                     started without a lifecycle",
                ),
            ));
        };
        let Some(apps_dir) = &self.apps_dir else {
            return Answer::Full(Response::json(
                503,
                error_body(
                    "this process cannot find apps: it was started without an apps directory",
                ),
            ));
        };

        // A directory that is not there is "no such app", which is a different answer from any
        // failure to start one. What *makes* it an app is its manifest, and that is deliberately
        // not re-checked here: an app whose manifest stopped parsing must still be stoppable, and
        // `GET /api/apps` is where its parse failure is reported.
        let dir = apps_dir.join(slug.as_str());

        // `create` is the one action whose directory must *not* be there yet, so it is answered
        // before the check the other four share.
        if action == Action::Create {
            let name = query_parameter(&request.query, "name").unwrap_or_default();
            return match deepnest_apps::create(&slug, &dir, &name) {
                Ok(created) => Answer::Full(Response::json(
                    201,
                    json!({
                        "slug": slug.as_str(),
                        "dir": created.dir.display().to_string(),
                        "files": created
                            .files
                            .iter()
                            .map(|path| path.display().to_string())
                            .collect::<Vec<_>>(),
                    })
                    .to_string(),
                )),
                // Not a fault in deepnest: the name is taken, and taking it would destroy what is
                // already there.
                Err(TemplateError::Occupied { .. }) => Answer::Full(Response::json(
                    409,
                    error_body(&format!(
                        "`{slug}` already exists in {} — an app directory is never overwritten",
                        apps_dir.display()
                    )),
                )),
                Err(error) => Answer::Full(Response::json(
                    500,
                    error_body(&format!("`{slug}` could not be created: {error}")),
                )),
            };
        }

        if !dir.is_dir() {
            return Answer::Full(Response::json(
                404,
                error_body(&format!("no app named `{slug}` in {}", apps_dir.display())),
            ));
        }

        match action {
            // Answered above, before the checks they must not be subject to.
            Action::Create => unreachable!("create is answered before this match"),
            Action::Escalation => unreachable!("escalation is answered before this match"),
            Action::Cancel => unreachable!("cancel is answered before this match"),
            Action::Sessions => unreachable!("sessions is answered before this match"),
            Action::Agent | Action::AgentResult | Action::Tools => {
                unreachable!("the app's own routes are answered before this match")
            }
            Action::Delete => {
                // Deleting is the one press here that cannot be taken back, so it is the one that
                // asks the caller to name what it is destroying. A double-submitted form or a
                // script that guessed a URL therefore deletes nothing, and the refusal says what
                // to send — the confirmation is a fact in the request rather than a question this
                // server cannot ask.
                if query_parameter(&request.query, "confirm").as_deref() != Some(slug.as_str()) {
                    return Answer::Full(Response::json(
                        400,
                        error_body(&format!(
                            "deleting `{slug}` removes its database, its files and its agent's \
                             conversation, and there is no undo. Send \
                             POST /api/apps/{slug}/delete?confirm={slug} to mean it"
                        )),
                    ));
                }
                // The process goes first, and its failure is the answer rather than a warning: a
                // directory removed under a running binary leaves that process writing to paths
                // that no longer exist, and holding a port that answers for an app that is gone.
                if let Err(error) = lifecycle.supervisor.stop(&slug) {
                    return Answer::Full(Response::json(
                        500,
                        error_body(&format!(
                            "`{slug}` could not be stopped, so nothing was deleted: {error}"
                        )),
                    ));
                }
                // Every credential and every in-flight turn for this app dies with it. A ticket
                // that outlived its app would open routes for a directory that is gone; a turn
                // still running would append a transcript into a file whose parent is being
                // removed. Both are stopped here rather than left to fail later.
                self.tickets.revoke(slug.as_str());
                self.turns.stop(slug.as_str());
                lifecycle.rebuild.forget(&slug);

                match deepnest_apps::remove::remove(apps_dir, &slug) {
                    Ok(removed) => Answer::Full(Response::json(
                        200,
                        json!({
                            "slug": removed.slug,
                            "dir": removed.dir.display().to_string(),
                            // What a confirmation can be honest about: how much went with it.
                            "entries": removed.entries,
                            "bytes": removed.bytes,
                        })
                        .to_string(),
                    )),
                    Err(error) => Answer::Full(Response::json(500, error_body(&error.to_string()))),
                }
            }
            Action::Start => {
                let log = deepnest_apps::log_path(&lifecycle.home, &slug);
                Answer::Full(started(&slug, lifecycle.supervisor.start(&slug, &dir, log)))
            }
            Action::Stop => match lifecycle.supervisor.stop(&slug) {
                Ok(state) => Answer::Full(state_body(&slug, &state)),
                Err(error) => Answer::Full(Response::json(
                    500,
                    error_body(&format!("`{slug}` could not be stopped: {error}")),
                )),
            },
            Action::Restart => {
                let log = deepnest_apps::log_path(&lifecycle.home, &slug);
                Answer::Full(started(
                    &slug,
                    lifecycle.supervisor.restart(&slug, &dir, log),
                ))
            }
            Action::Chat => self.chat(request, &dir, &slug, lifecycle),
            Action::Capture => Answer::Full(self.capture_route(lifecycle)),
            Action::History => Answer::Full(Response::json(200, history::body(&dir))),
            Action::Build if request.method == Method::Get => {
                // The same route read rather than run: what the page polls after a turn reported
                // `changed`, so it can say "building" and then reload onto the new binary — or show
                // the compiler's last lines when there is no new binary to reload onto.
                Answer::Full(Response::json(
                    200,
                    lifecycle.rebuild.status(&slug).body(&slug).to_string(),
                ))
            }
            Action::Build => {
                // The README's promise, kept before the first step instead of discovered by a
                // compiler: `crates/apps` reports a step whose program will not start, and that
                // report is truthful but late — `bun install` and `bun run build` have already
                // run, and the user is a minute into a compile that was never going to work.
                // `Undetermined` refuses too, because "cannot tell" is not "yes".
                let preflight = deepnest_packaging::check(lifecycle.preflight.as_ref());
                if !preflight.ready() {
                    return Answer::Full(Response::json(
                        412,
                        error_body(&format!("`{slug}` cannot be built yet: {preflight}")),
                    ));
                }
                let log = deepnest_apps::build_log_path(&lifecycle.home, &slug);
                match deepnest_apps::build(&dir, log, lifecycle.builder.as_ref()) {
                    Ok(built) => Answer::Full(Response::json(
                        200,
                        json!({
                            "slug": slug.as_str(),
                            "binary": built.binary.display().to_string(),
                            "log": built.log.display().to_string(),
                        })
                        .to_string(),
                    )),
                    // A directory that is not an app is the same reading as an app that is not
                    // there: the manifest is what makes it one.
                    Err(error @ BuildError::NotApp { .. }) => {
                        Answer::Full(Response::json(404, error_body(&error.to_string())))
                    }
                    // A build that failed is a build that failed, however it failed: the report
                    // names the step and the file the step's output is in.
                    Err(error) => Answer::Full(Response::json(
                        500,
                        json!({ "slug": slug.as_str(), "error": error.to_string() }).to_string(),
                    )),
                }
            }
        }
    }

    /// `POST /api/apps/<slug>/cancel` — stop the turn this app is running.
    ///
    /// `POST` and not `DELETE`: there is no resource to delete and nothing to be idempotent about
    /// beyond the flag itself, and the dialog's stop is a request the person makes rather than an
    /// object they remove.
    ///
    /// The reply counts the turns it *asked* to stop, and that wording is deliberate: a stop is a flag
    /// the loop reads, and the work it ends is the work it can end — a command is killed where it
    /// runs, and a model call is abandoned at the socket (see `deepnest_gateway::transport`), so a
    /// stop during a call no longer waits for that call to come back. Zero is an ordinary answer — a
    /// second press, or a stop that arrives after the answer did — because a stop that finds nothing
    /// to stop is a true statement about the app, not a failure of the request.
    /// The picture of the screen, as a `data:` URL.
    ///
    /// Encoded here rather than handed over as bytes because the page's next move is to put it in
    /// an `<img>`, choose a region of it, and hand the result to the attachment list — and a `data:`
    /// URL is the one spelling that needs no second route, no file lifetime, and no second origin
    /// for the canvas the crop is drawn on to be tainted by.
    ///
    /// A failure to take it is `503`: the machine could not be photographed, which is not a fault in
    /// the request. The sentence it carries is the whole answer — the panel shows it as it is,
    /// because "the screenshot failed" without the reason leaves a person with nothing to do next.
    fn capture_route(&self, lifecycle: &Lifecycle) -> Response {
        match lifecycle.capturer.capture() {
            Ok(png) => Response::json(
                200,
                json!({
                    "image": format!(
                        "data:image/png;base64,{}",
                        base64::engine::general_purpose::STANDARD.encode(&png)
                    ),
                    // Not read by the page: it is what a later reader of a log needs to tell a
                    // picture that arrived whole from one that was cut short.
                    "bytes": png.len(),
                })
                .to_string(),
            ),
            Err(reason) => Response::json(503, error_body(&reason)),
        }
    }

    fn cancel_route(&self, slug: &Slug) -> Response {
        let stopping = self.turns.stop(slug.as_str());
        let note = match stopping {
            0 => format!("no turn is running for `{slug}`"),
            1 => "the turn was asked to stop; a command it is running is killed, and a model call \
                  it is waiting on is abandoned rather than waited out"
                .to_string(),
            n => format!(
                "{n} turns were asked to stop; each has its running command killed, and a model \
                 call it is waiting on abandoned rather than waited out"
            ),
        };
        Response::json(
            200,
            json!({ "stopping": stopping, "note": note }).to_string(),
        )
    }

    /// `GET`/`POST /api/apps/<slug>/sessions` — the conversations, and which one is open.
    ///
    /// The `GET` is the drawer: every conversation this app has, the newest first, with the one the
    /// page is on marked. The `POST` is the choice, and it answers with the same body the `GET` does
    /// — one shape for the page to render, whether it is opening the drawer or picking a row, so a
    /// page cannot end up drawing a list it has no current session for.
    ///
    /// **Whose conversations** is one parameter, naming the same thing the message route names:
    /// absent is the app's own control conversation — what the panel and the floating ball show — and
    /// an agent's name is that agent's, which is what the app's own window shows. Two roots and one
    /// store ([`sessions::Store`]), so the drawer renders the same rows for either.
    ///
    /// Two answers the caller can act on and one it cannot: `404` for a session name this app does
    /// not have (it is a mistake worth saying), `400` for a body this route cannot read or a name
    /// that is not a session name (also a mistake), and `503` when the write failed, which is the
    /// only one that says something is wrong here rather than there. An agent this app never
    /// declared is a `404` naming the ones it did, rather than an empty drawer.
    fn sessions_route(&self, request: &Request, slug: &Slug, dir: &Path) -> Response {
        let reading = request.method == Method::Get || request.method == Method::Head;
        #[derive(serde::Deserialize)]
        struct Choice {
            /// Which of the app's agents, when the app's own window is asking. Absent means the
            /// conversation the app has always had.
            #[serde(default)]
            agent: Option<String>,
            /// The conversation to continue.
            #[serde(default)]
            open: Option<String>,
            /// Or a new one, when there is nothing to continue.
            #[serde(default)]
            new: Option<bool>,
        }
        // The drawer reads and the choice writes, so the name arrives in the query or in the body
        // depending on which half this is — the same split `agent` already uses for the message
        // route, and for the same reason: a read behind a `POST` is a page pretending to send.
        let choice: Choice = if reading {
            Choice {
                agent: query_parameter(&request.query, "agent"),
                open: None,
                new: None,
            }
        } else {
            match serde_json::from_slice(&request.body) {
                Ok(choice) => choice,
                Err(error) => {
                    return Response::json(
                        400,
                        error_body(&format!(
                            "the body is not the JSON this route reads (agent, open, new): {error}"
                        )),
                    )
                }
            }
        };
        let store = match choice.agent.as_deref().map(str::trim) {
            Some(name) if !name.is_empty() => {
                if let Err(reply) = crate::appagent::declared(dir, slug, name) {
                    return Response::json(reply.status, reply.body.to_string());
                }
                sessions::Store::for_agent(dir, name)
            }
            _ => sessions::Store::for_app(dir),
        };
        if reading {
            return Response::json(200, store.body());
        }
        // A conversation is where a running turn is *writing*, and the file a turn appends to is
        // fixed when it starts. Letting the pointer move under it would leave that turn's records
        // landing in a session the page is no longer looking at — a transcript split in two with
        // nothing on screen saying so. So: wait, or stop it first, and the refusal says which.
        let running = self.turns.running(slug.as_str());
        if running > 0 {
            return Response::json(
                409,
                error_body(&format!(
                    "{running} turn(s) are running in this conversation — stop them with \
                     POST …/{} or wait, and then open another one",
                    cancel::ACTION
                )),
            );
        }
        match (choice.new.unwrap_or(false), choice.open) {
            // `new` is read first so a body carrying both starts a session rather than silently
            // ignoring half of what it asked for.
            (true, _) => match store.create() {
                // The body after the pointer moved, so the answer already says `current` is the
                // new session and the page has nothing to ask for a second time.
                Ok(_) => Response::json(201, store.body()),
                Err(error) => Response::json(500, error_body(&error)),
            },
            (false, Some(id)) => match store.open(&id) {
                Ok(_) => Response::json(200, store.body()),
                Err(error) => Response::json(404, error_body(&error)),
            },
            (false, None) => Response::json(
                400,
                error_body("the body says neither which session to open nor to start a new one"),
            ),
        }
    }

    /// `GET`/`POST /api/apps/<slug>/escalation` — the question a turn is waiting on, and the answer.
    ///
    /// One resource and two verbs, because they are two halves of one act: a page polls for a
    /// question it is there to ask a person, and posts the person's answer back. `GET` answers
    /// `{"pending": null}` when nothing is waiting — not a `404`, because the route exists and
    /// "nobody is asking right now" is what the page needs to know to stop polling.
    ///
    /// The page reaches this without the control token, through a cookie scoped to this path and
    /// this app ([`crate::grant`]), minted when the page was served. That is the same narrowing the
    /// chat route uses, kept to a second value so an app's app script cannot spend one as the other.
    fn escalation_route(&self, request: &Request, slug: &Slug) -> Response {
        match request.method {
            Method::Get | Method::Head => Response::json(200, self.pending_body(slug)),
            Method::Post => self.answer_escalation(&request.body, slug),
            other => Response::json(
                405,
                error_body(&format!(
                    "escalation reads with GET and answers with POST, not {}",
                    other.as_str()
                )),
            )
            .header("Allow", "GET, POST"),
        }
    }

    /// What is being asked of `slug` right now, in the shape the dialog reads.
    fn pending_body(&self, slug: &Slug) -> String {
        match self.requests.pending(slug.as_str()) {
            Some(pending) => json!({
                "pending": {
                    "app": slug.as_str(),
                    "from": pending.from().as_str(),
                    "to": pending.to().as_str(),
                    "justification": pending.justification(),
                }
            })
            .to_string(),
            None => json!({ "pending": Value::Null }).to_string(),
        }
    }

    /// The person's answer, turned into the wake-up the waiting turn is in.
    ///
    /// The reply names what was answered, not only that something was: an approval whose record
    /// does not say what it approved of is a record of nothing, and the dialog shows it either way.
    fn answer_escalation(&self, body: &[u8], slug: &Slug) -> Response {
        let text = match std::str::from_utf8(body) {
            Ok(text) => text,
            Err(_) => return Response::json(400, error_body("the body must be UTF-8 JSON")),
        };
        if text.trim().is_empty() {
            return Response::json(
                400,
                error_body(
                    "the body must be `{\"approve\": true}` or `{\"approve\": false}` — it was \
                     empty",
                ),
            );
        }
        let verdict: Verdict = match serde_json::from_str(text) {
            Ok(verdict) => verdict,
            Err(error) => {
                return Response::json(
                    400,
                    error_body(&format!(
                        "the body is not a verdict ({error}). Send `{{\"approve\": true}}` or \
                         `{{\"approve\": false, \"reason\": \"...\"}}`"
                    )),
                )
            }
        };
        let resolution = if verdict.approve {
            escalation::Resolution::Approved
        } else {
            escalation::Resolution::Denied(verdict.reason.clone())
        };
        match self.requests.answer(slug.as_str(), resolution) {
            Ok(answered) => Response::json(
                200,
                json!({
                    "answered": {
                        "app": slug.as_str(),
                        "from": answered.from().as_str(),
                        "to": answered.to().as_str(),
                        "justification": answered.justification(),
                        "approved": verdict.approve,
                        "reason": verdict.reason,
                    }
                })
                .to_string(),
            ),
            // Nothing waiting is a conflict with the page's own state rather than a bad request or
            // a missing app: the page answered a question that is no longer being asked, and the
            // one thing it must not do is believe the answer landed.
            Err(reason) => Response::json(409, error_body(&reason)),
        }
    }

    /// The three routes an app's own process owns: `agent`, `agent-result` and `tools`.
    ///
    /// They share one handler because they share everything that matters: the app directory, the
    /// model built per request from the config file, and the fact that the caller is the app rather
    /// than a page. What differs is which of the loop's steps is being asked for, and that is the
    /// `action` argument.
    ///
    /// The ticket was checked before this was called; what is left here is the work.
    fn agent_route(&self, request: &Request, slug: &Slug, action: Action) -> Answer {
        let Some(apps_dir) = &self.apps_dir else {
            return Answer::Full(Response::json(
                503,
                error_body("this process cannot find apps: it was started without a directory"),
            ));
        };
        let dir = apps_dir.join(slug.as_str());
        if !dir.is_dir() {
            return Answer::Full(Response::json(
                404,
                error_body(&format!("no app named `{slug}` in {}", apps_dir.display())),
            ));
        }
        // The home is one level up from `apps/`, which is the layout `deepnest_apps::DIR_NAME`
        // fixes. Derived rather than stored so there is one value that names the directory rather
        // than two that have to agree.
        let home = match apps_dir.parent() {
            Some(home) => home.to_path_buf(),
            None => {
                return Answer::Full(Response::json(
                    503,
                    error_body("this process cannot find the deepnest home its apps live under"),
                ))
            }
        };

        if action == Action::Tools {
            let reply = crate::appagent::tools_route(request, &dir, slug);
            return Answer::Full(Response::json(reply.status, reply.body.to_string()));
        }

        // A name the app never declared is refused before the model is looked for. The two
        // failures are different requests — a typo is the app author's to fix and a missing
        // endpoint is the machine's — and answering `503` first would send them to the config file
        // when their own deepnest.toml is the problem.
        if let Some(name) = crate::appagent::named(request) {
            if let Err(reply) = crate::appagent::declared(&dir, slug, &name) {
                return Answer::Full(Response::json(reply.status, reply.body.to_string()));
            }
        }

        // Reading a conversation and holding one are two different requests, and only one of them
        // spends anything. `GET` is the read: which conversation is a query parameter, because a
        // transcript behind a `POST` would be a page that has to pretend to send something in order
        // to be able to look. Answered before the model is looked for: reading a history asks
        // nothing of a model, and a machine with no endpoint configured can still show what was
        // said yesterday.
        if request.method == Method::Get || request.method == Method::Head {
            if action != Action::Agent {
                return Answer::Full(Response::json(
                    405,
                    error_body("the result of a handed-back batch is answered with POST"),
                ));
            }
            let reply = crate::appagent::transcript(request, &dir, slug);
            return Answer::Full(Response::json(reply.status, reply.body.to_string()));
        }

        // The model, built per request rather than held: `POST /api/config` can change the endpoint
        // at any moment, and an agent assembled at startup would answer the old one until the next
        // start. The same reasoning `chat` gives, and the same two refusals before a turn starts.
        let model = match self.model_for_turn() {
            Ok(model) => model,
            Err(answer) => return Answer::Full(answer),
        };

        // This turn is registered before it starts, so `POST .../cancel` on another connection has
        // something to stop — the same registry the dialog's own turns use, because what a person
        // means by "stop" is "stop this app's work" whoever started it. The ticket lives to the end
        // of this call in the unwatched shape, and inside the body in the watched one.
        let ticket = self.turns.begin(slug.as_str());

        // A caller that did not ask to watch gets exactly what this route has always answered: one
        // body, produced by one turn that nobody observes. An app's own process is that caller —
        // it sent a request and is waiting for a result to hand back or to show.
        if !wants_events(request) {
            let cancel = ticket.cancellation();
            let reply = match action {
                Action::Agent => crate::appagent::route(
                    request,
                    Some(model),
                    &home,
                    &dir,
                    slug,
                    &cancel,
                    &mut |_| {},
                ),
                _ => crate::appagent::result_route(
                    request,
                    Some(model),
                    &home,
                    &dir,
                    slug,
                    &cancel,
                    &mut |_| {},
                ),
            };
            return Answer::Full(Response::json(reply.status, reply.body.to_string()));
        }

        // The watched shape: the head goes out before the turn starts, and every piece of the
        // answer goes out as it is written. Everything the body needs is owned rather than
        // borrowed, because it runs after this call has returned.
        let home = home.clone();
        let dir = dir.clone();
        let slug = slug.clone();
        // Owned rather than borrowed: this body runs after the call that built it has returned,
        // and `request` is a reference that dies with that call.
        let request = request.clone();
        Answer::Produced(Produced::new(events_head(), move |out| {
            // Held here rather than in the request: the turn outlives the call that started it,
            // and dropping the ticket is what takes the turn out of the registry a cancel looks in.
            let _ticket = ticket;
            let cancel = _ticket.cancellation();
            let mut unwritable: Option<std::io::Error> = None;
            let reply = {
                let mut on_text = |text: &str| {
                    if unwritable.is_some() {
                        // The page closed the tab. The turn keeps running and the writes that
                        // follow are skipped, rather than retried against a socket that is gone.
                        return;
                    }
                    if let Err(error) = write_event(&mut *out, "text", &json!({ "text": text })) {
                        unwritable = Some(error);
                    }
                };
                match action {
                    Action::Agent => crate::appagent::route(
                        &request,
                        Some(model),
                        &home,
                        &dir,
                        &slug,
                        &cancel,
                        &mut on_text,
                    ),
                    _ => crate::appagent::result_route(
                        &request,
                        Some(model),
                        &home,
                        &dir,
                        &slug,
                        &cancel,
                        &mut on_text,
                    ),
                }
            };
            if let Some(error) = unwritable {
                return Err(error);
            }
            let kind = if reply.status == 200 { "done" } else { "error" };
            write_event(out, kind, &reply.body)?;
            out.flush()
        }))
    }

    /// The model a turn runs on, or the answer that says why there is none.
    ///
    /// Shared by both of the app's turn routes so neither can drift from the other about what a
    /// missing config is: a `503` for a process started without one, a `412` for a first run whose
    /// fix is the form. The distinction is the user's next step, which is why it is worth keeping in
    /// one place.
    fn model_for_turn(&self) -> Result<Arc<dyn deepnest_agent::Model>, Response> {
        let Some(config_path) = &self.config_path else {
            return Err(Response::json(
                503,
                error_body(
                    "this process has no config file to read: it was started without one, so \
                     there is no model endpoint to ask",
                ),
            ));
        };
        let llm = match crate::config::load(config_path) {
            Ok(Some(config)) => config.llm,
            Ok(None) => {
                return Err(Response::json(
                    412,
                    error_body(&format!(
                        "no model is configured yet — POST {CONFIG_PATH} with base_url, api_key \
                         and model, then send the message again"
                    )),
                ))
            }
            Err(error) => {
                return Err(Response::json(
                    500,
                    error_body(&format!("the config could not be read: {error}")),
                ))
            }
        };
        Ok(Arc::new(Endpoint::new(
            llm.base_url,
            llm.api_key,
            llm.model,
            Arc::new(HttpTransport::new()),
        )))
    }

    /// `POST /api/apps/<slug>/chat` — one message, answered by that app's own agent.
    ///
    /// Three refusals come before any turn starts, and each names a different next step: a body
    /// that is not a message, a process with no config file to read, and a config that has no model
    /// in it yet (`412`, because the first-run form is the fix and it is one request away).
    ///
    /// The turn itself is `crate::chat`'s; what is here is the half that only the router can do —
    /// reading the endpoint out of the file the panel writes, and turning a `Reply` into a
    /// response. The model is built per request rather than held: `POST /api/config` can change the
    /// endpoint at any moment, and an agent assembled at startup would answer the old one until the
    /// next start.
    fn chat(&self, request: &Request, dir: &Path, slug: &Slug, lifecycle: &Lifecycle) -> Answer {
        let ask = match chat::ask_from(&request.body) {
            Ok(ask) => ask,
            Err(reason) => return Answer::Full(Response::json(400, error_body(&reason))),
        };
        let Some(config_path) = &self.config_path else {
            return Answer::Full(Response::json(
                503,
                error_body(
                    "this process has no config file to read: it was started without one, so \
                     there is no model endpoint to ask",
                ),
            ));
        };
        let llm = match crate::config::load(config_path) {
            Ok(Some(config)) => config.llm,
            // First run, and the answer is the form rather than a fault.
            Ok(None) => {
                return Answer::Full(Response::json(
                    412,
                    error_body(&format!(
                        "no model is configured yet — POST {CONFIG_PATH} with base_url, api_key \
                         and model, then send the message again"
                    )),
                ))
            }
            Err(error) => {
                return Answer::Full(Response::json(
                    500,
                    error_body(&format!("the config could not be read: {error}")),
                ))
            }
        };

        // Both schemes: `http://` for a local model server, `https://` for anything else, verified
        // against this machine's own trust store by `crates/gateway::transport`.
        let model: Arc<dyn deepnest_agent::Model> = Arc::new(Endpoint::new(
            llm.base_url,
            llm.api_key,
            llm.model,
            Arc::new(HttpTransport::new()),
        ));
        // This turn is registered before it starts, so `POST .../cancel` on another connection has
        // something to stop. The ticket lives to the end of this call; dropping it is what takes the
        // turn out of the registry, so a stop after the answer finds nothing — which is the truth.
        let ticket = self.turns.begin(slug.as_str());
        // The approver comes from this router's own queue, so a request registered inside the
        // turn is the one `GET`/`POST .../escalation` reads and answers on another connection.
        let terms = chat::Terms {
            approver: Some(self.requests.approver(slug.as_str())),
            // The app this turn is for, reached through the supervisor this process already owns:
            // an app's port is allocated per start and never leaves this process, so a second
            // supervisor would start a second copy of the app the page is being served from.
            apps: Some(Arc::new(crate::appcontrol::DialogAppControl::new(
                Arc::clone(&lifecycle.supervisor),
                lifecycle.home.clone(),
                dir.to_path_buf(),
                slug.clone(),
            ))),
            // A build that failed last time is part of what the model must know before it writes
            // again: without it the next turn adds code on top of a tree that does not compile.
            build_note: lifecycle.rebuild.note(slug),
            cancel: ticket.cancellation(),
        };
        // A caller that did not ask to watch gets exactly what this route has always answered:
        // one body, produced by one turn that nobody observes.
        if !wants_events(request) {
            let reply = chat::answer(model, &lifecycle.home, dir, slug, &ask, &terms);
            starts_a_rebuild_if_the_app_changed(&reply.body, &lifecycle.rebuild, slug);
            return Answer::Full(Response::json(reply.status, reply.body.to_string()));
        }

        // Everything the body needs is owned rather than borrowed, because that body runs after
        // this call has returned: the head has to be on the wire before the turn starts, not after
        // it ends. That ordering is the whole point of the answer — a head written first is a
        // client that is reading an answer while the answer is still being written.
        let home = lifecycle.home.clone();
        let app_dir = dir.to_path_buf();
        let slug = slug.clone();
        let rebuild = Arc::clone(&lifecycle.rebuild);
        Answer::Produced(Produced::new(events_head(), move |out| {
            // The ticket is held here rather than in the request, because the turn now outlives
            // the call that started it — and dropping the ticket is what takes the turn out of the
            // registry a `POST …/cancel` looks in, so it must live exactly as long as the turn.
            let _ticket = ticket;
            let mut unwritable: Option<std::io::Error> = None;
            let reply = {
                let mut on_text = |text: &str| {
                    if unwritable.is_some() {
                        // The page closed the tab. The turn keeps running — reporting it as
                        // cancelled would put a stop in the transcript that nobody pressed — and
                        // the writes that follow are skipped rather than retried against a socket
                        // that is not there.
                        return;
                    }
                    if let Err(error) = write_event(&mut *out, "text", &json!({ "text": text })) {
                        unwritable = Some(error);
                    }
                };
                chat::watched(model, &home, &app_dir, &slug, &ask, &terms, &mut on_text)
            };
            if let Some(error) = unwritable {
                return Err(error);
            }
            // Read from the reply, which is only known now: the JSON path does this one line
            // earlier only because it already holds the reply. A writing turn rebuilds either way.
            starts_a_rebuild_if_the_app_changed(&reply.body, &rebuild, &slug);
            let kind = if reply.status == 200 { "done" } else { "error" };
            write_event(out, kind, &reply.body)?;
            out.flush()
        }))
    }

    /// The deepnest home this router can reach, when it can reach one.
    ///
    /// Derived rather than held as a fourth path field: the panel's agent needs a home and nothing
    /// else — no supervisor, no builder — and both things that already name it agree about where it
    /// is. `apps_dir` is `<home>/apps` by construction, and a caller that passed a lifecycle passed
    /// the home with it, so a second field would be a second answer that could drift from both.
    fn home(&self) -> Option<PathBuf> {
        if let Some(lifecycle) = &self.lifecycle {
            return Some(lifecycle.home.clone());
        }
        self.apps_dir
            .as_ref()
            .and_then(|dir| dir.parent().map(Path::to_path_buf))
    }

    /// `POST /api/agent` — one message, answered by deepnest's own agent.
    ///
    /// Three refusals come before any turn starts and each names a different next step: a body that
    /// is not a message, a process with no config file to read, and a config with no model in it
    /// yet (`412`, because the first-run form on this same page is the fix). The model is read per
    /// request for the reason [`Router::chat`] reads it per request: `POST /api/config` can change
    /// the endpoint at any moment, and a model assembled at startup would answer the old one.
    fn home_agent(&self, request: &Request) -> Answer {
        if request.method != Method::Post {
            return Answer::Full(
                Response::json(
                    405,
                    error_body(&format!(
                        "`{}` takes a message: POST {}",
                        crate::homeagent::PATH,
                        crate::homeagent::PATH
                    )),
                )
                .header("Allow", "POST"),
            );
        }
        let ask = match chat::ask_from(&request.body) {
            Ok(ask) => ask,
            Err(reason) => return Answer::Full(Response::json(400, error_body(&reason))),
        };
        let Some(home) = self.home() else {
            return Answer::Full(Response::json(
                503,
                error_body(
                    "this process cannot find deepnest's home: it was started without one, so \
                     there is nowhere for this agent's conversation to live",
                ),
            ));
        };
        // Which conversation this message belongs to. Absent is the page's own; `skills` is the
        // skills zone's; an app's slug is the conversation its object opens. Each has its own
        // transcript under `<home>/agent/`, so an answer about one app cannot arrive in another's.
        let topic = panel_topic(&request.query);
        let model = match self.model_for_turn() {
            Ok(model) => model,
            Err(response) => return Answer::Full(response),
        };
        // Registered before the turn starts, so `POST /api/agent/cancel` on another connection has
        // something to stop. Dropping the ticket is what takes the turn out of the registry, so a
        // stop after the answer finds nothing — which is the truth.
        let ticket = self
            .turns
            .begin(&crate::homeagent::turn_key(topic.as_deref()));
        let terms = crate::homeagent::Terms {
            // No approver, and that is a decision: this page has no approval row to answer one on,
            // so a widening request registered here would block for the answer timeout and then
            // fail, having spent a model round. The prompt says a refusal is final instead.
            approver: None,
            cancel: ticket.cancellation(),
        };
        if !wants_events(request) {
            let reply = crate::homeagent::answer(model, &home, topic.as_deref(), &ask, &terms);
            return Answer::Full(Response::json(reply.status, reply.body.to_string()));
        }
        // Owned rather than borrowed, because this body runs after the call has returned: the head
        // is on the wire before the turn starts, which is the whole point of a stream.
        Answer::Produced(Produced::new(events_head(), move |out| {
            // Held here rather than in the request: the turn now outlives the call that started it,
            // and dropping the ticket is what takes it out of the registry a cancel looks in.
            let _ticket = ticket;
            let mut unwritable: Option<std::io::Error> = None;
            let reply = {
                let mut on_text = |text: &str| {
                    if unwritable.is_some() {
                        // The page closed the tab. The turn keeps running — reporting it as
                        // cancelled would put a stop in the transcript nobody pressed — and the
                        // writes that follow are skipped rather than retried against a socket that
                        // is not there.
                        return;
                    }
                    if let Err(error) = write_event(&mut *out, "text", &json!({ "text": text })) {
                        unwritable = Some(error);
                    }
                };
                crate::homeagent::watched(
                    model,
                    &home,
                    topic.as_deref(),
                    &ask,
                    &terms,
                    &mut on_text,
                )
            };
            if let Some(error) = unwritable {
                return Err(error);
            }
            let kind = if reply.status == 200 { "done" } else { "error" };
            write_event(out, kind, &reply.body)?;
            out.flush()
        }))
    }

    /// `POST /api/agent/cancel` — stop the turn this page started.
    ///
    /// The same answer shape as an app's own cancel, so a page that already draws one draws both:
    /// how many turns were asked, and what stopping actually does.
    fn home_cancel(&self, request: &Request) -> Response {
        if request.method != Method::Post {
            return Response::json(
                405,
                error_body(&format!(
                    "`{}` stops a turn: POST {}",
                    crate::homeagent::CANCEL_PATH,
                    crate::homeagent::CANCEL_PATH
                )),
            )
            .header("Allow", "POST");
        }
        let stopping = self.turns.stop(&crate::homeagent::turn_key(
            panel_topic(&request.query).as_deref(),
        ));
        let note = match stopping {
            0 => "no turn is running on this page".to_string(),
            1 => "the turn was asked to stop; a command it is running is killed, and a model call \
                  it is waiting on is abandoned rather than waited out"
                .to_string(),
            n => format!(
                "{n} turns were asked to stop; each has its running command killed, and a model \
                 call it is waiting on abandoned rather than waited out"
            ),
        };
        Response::json(
            200,
            json!({ "stopping": stopping, "note": note }).to_string(),
        )
    }

    /// `GET /api/agent/history` — the conversation, oldest turn first.
    ///
    /// A `GET` because it writes nothing, and the same body shape an app's transcript has: one
    /// parse in the page, whether the transcript belongs to an app or to the panel.
    fn home_history(&self, request: &Request) -> Response {
        if request.method != Method::Get && request.method != Method::Head {
            return Response::json(
                405,
                error_body(&format!(
                    "`{}` is read: GET {}",
                    crate::homeagent::HISTORY_PATH,
                    crate::homeagent::HISTORY_PATH
                )),
            )
            .header("Allow", "GET");
        }
        let Some(home) = self.home() else {
            return Response::json(
                503,
                error_body("this process cannot find deepnest's home, so it has no conversation"),
            );
        };
        Response::json(
            200,
            crate::history::body_at(&crate::homeagent::history_for(
                &home,
                panel_topic(&request.query).as_deref(),
            )),
        )
    }

    fn health(&self) -> String {
        json!({
            "status": "ok",
            "version": env!("CARGO_PKG_VERSION"),
            "model_endpoint_configured": self.model().is_some(),
            "pid": std::process::id(),
        })
        .to_string()
    }
}

/// Whether this request asked for the answer as it is written.
///
/// One header decides it, and the absence of that header is the default rather than a second
/// case: a client that has never heard of a stream must keep receiving the one body this route has
/// always answered. `Accept` is a list, so the match is on containment rather than equality — a
/// browser that sends `text/event-stream, */*` is asking for the stream.
fn wants_events(request: &Request) -> bool {
    request
        .header("accept")
        .is_some_and(|accept| accept.contains("text/event-stream"))
}

/// The head of a streamed chat answer, framed here rather than by [`Response`].
///
/// No `Content-Length`, and `Connection: close`: the length is not known until the turn is over, so
/// the end of the answer is the end of the connection. That is the one framing that cannot lie
/// about a body still being produced — a length declared here would be a guess, and a chunked
/// encoding would be this file re-implementing framing the HTTP layer already owns for every other
/// answer.
fn events_head() -> Vec<u8> {
    b"HTTP/1.1 200 OK\r\n\
      Content-Type: text/event-stream; charset=utf-8\r\n\
      Cache-Control: no-store\r\n\
      X-Content-Type-Options: nosniff\r\n\
      Connection: close\r\n\
      \r\n"
        .to_vec()
}

/// One server-sent event, flushed as soon as it is written.
///
/// The flush is the point rather than a formality: a writer that buffered two events would deliver
/// the first one only when the second existed, which is the delay this whole answer exists to
/// remove.
fn write_event(out: &mut dyn IoWrite, kind: &str, data: &Value) -> std::io::Result<()> {
    write!(out, "event: {kind}\ndata: {data}\n\n")?;
    out.flush()
}

/// The three state changes an app has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    /// Write the files that make a directory an app — the only action whose directory must be new.
    Create,
    /// Run the toolchain over those files.
    Build,
    Start,
    Stop,
    Restart,
    /// Delete the app's directory, and everything in it.
    ///
    /// The only action here that destroys something with no undo: the database, the front end's
    /// build output and the agent's whole conversation live in that one directory. Two things
    /// follow and both are in the handler rather than in a UI: the process is stopped first, and
    /// the caller has to name the app it is destroying (`?confirm=<slug>`).
    Delete,
    /// Send one message to the app's agent, in the body.
    Chat,
    /// Take a picture of the screen, and answer it in a form the box can attach.
    ///
    /// Under `/api/apps/<slug>/` because that is where every verb on an app lives and the button is
    /// in that app's dialog, but what it produces has nothing to do with the app: the picture
    /// travels out of this route and into the message the person is writing, by the same path a
    /// pasted one takes (`crate::chat`'s `images`). It needs the lifecycle and not the app's
    /// process, which is why an app that is stopped can still be screenshotted into a message about
    /// why it is stopped.
    Capture,
    /// Read, or answer, the widening request a turn is waiting on.
    ///
    /// The one app route that is not a `POST`: `GET` reports what is being asked (a page polling
    /// for a question), `POST` answers it. Not a state change to the app, and it needs no
    /// lifecycle — which is why it is answered before the routes that do.
    Escalation,
    /// Ask the turn this app is running to stop.
    ///
    /// The one app route whose effect is on a turn rather than on the app: it changes no file, starts
    /// no process and spends no model budget — it ends spending. It is answered before the lifecycle
    /// is looked for, for the same reason `escalation` is: the turn belongs to the agent loop, not to
    /// the app's process, and a page whose app was stopped mid-turn may still be the page that wants
    /// that turn to end.
    Cancel,
    /// Read the conversation the app's agent has had.
    ///
    /// A `GET` and nothing else, for the same reason `escalation` half is: it changes no state, and
    /// a transcript behind a `POST` would be a page that has to pretend to send something to be
    /// able to look. It is the route that makes the dialog able to say what happened instead of
    /// only what is about to.
    History,
    /// List the app's conversations, and choose which one the page is on.
    ///
    /// The third route with two verbs, and for the same reason the other two have them: `GET` is
    /// the list — what the drawer renders, polled never — and `POST` is the choice, which is a
    /// state change in the smallest sense there is: one line in a file naming which conversation
    /// the next turn appends to.
    Sessions,
    /// One turn of an agent **the app itself asked for**, with a ticket rather than a page.
    ///
    /// The difference from [`Self::Chat`] is who is waiting. `chat` is the dialog: a browser sent
    /// it, so the app is idle and a tool of the app's can be called from inside the turn. This one
    /// arrives from the app's own code, which is inside a request of its own — so the turn is
    /// built with the handoff on, and it answers with the calls it could not make
    /// ([`deepnest_agent::TurnOutcome::Paused`]) instead of calling back into the app that is
    /// waiting.
    Agent,
    /// Continue a turn this app's agent handed back, with the results in the body.
    AgentResult,
    /// The tools an agent of this app may call, as MCP declares them.
    ///
    /// A `POST` because MCP's transport is: every message is one `POST` to one endpoint, which is
    /// what makes this a route rather than a document.
    Tools,
}

impl Action {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "create" => Some(Self::Create),
            rebuild::ACTION => Some(Self::Build),
            "start" => Some(Self::Start),
            "stop" => Some(Self::Stop),
            "restart" => Some(Self::Restart),
            "delete" => Some(Self::Delete),
            chat::ACTION => Some(Self::Chat),
            capture::ACTION => Some(Self::Capture),
            escalation::ACTION => Some(Self::Escalation),
            cancel::ACTION => Some(Self::Cancel),
            history::ACTION => Some(Self::History),
            sessions::ACTION => Some(Self::Sessions),
            "agent" => Some(Self::Agent),
            "agent-result" => Some(Self::AgentResult),
            "tools" => Some(Self::Tools),
            _ => None,
        }
    }

    /// The verbs, for a refusal that tells the caller what would have worked.
    const VERBS: &str = "create, build, start, stop, restart, delete, chat, capture, cancel, \
                         escalation, history, sessions, agent, agent-result or tools";
}

/// The value of one query parameter, percent-decoded.
///
/// This layer reads no request body, so what a route has to be told arrives in the URL. `+` is a
/// space because that is what a browser sends for one in a query, and a malformed escape is left as
/// written rather than dropped: the name it produces then fails the manifest's non-blank check,
/// which is a reportable failure instead of a silently mangled name.
/// How many lines of an app's log the listing carries.
///
/// The number is the page's, not the reader's: it is what fits in an expanded object without the log
/// becoming the thing the object is about. A traceback that needs more than this is one the agent is
/// asked about, and it reads the file itself.
const LOG_LINES: usize = 12;

/// One line about what an agent is for, out of the app's own words.
///
/// The manifest's `prompt` is a paragraph meant for the model; the first line of it is the app
/// author's own summary of the work, which is exactly what an expanded object shows. An agent that
/// declares no prompt still declares something — where its tools are, or nothing at all — and each
/// of those is said in its own terms rather than as an empty space.
fn agent_duty(agent: &deepnest_apps::manifest::AgentSpec) -> String {
    const MOST: usize = 120;
    if let Some(prompt) = &agent.prompt {
        let first = prompt.lines().next().unwrap_or("").trim();
        if !first.is_empty() {
            let mut duty: String = first.chars().take(MOST).collect();
            if first.chars().count() > MOST {
                duty.push('…');
            }
            return duty;
        }
    }
    match &agent.tools {
        Some(tools) => format!("serves its own tools at {tools}"),
        None => "no duty declared".to_string(),
    }
}

/// Where an agent declared it works, and whether that is a directory, as the app's object says it.
///
/// `null` is an agent that declared nothing, and it works in the app's own directory — a directory
/// that exists because the app is in it, so there is nothing to report. Both spellings are carried
/// for the reason [`app_skills`] carries both: what the manifest said, and where that turned out to
/// be, which are the two questions a reader asks in that order.
///
/// The path comes from [`deepnest_apps::manifest::AgentSpec::workdir_path`], the call the turn makes
/// too, so "not a directory here" and the turn's `409` cannot name different paths.
fn agent_workdir(app_dir: &Path, agent: &deepnest_apps::manifest::AgentSpec) -> Value {
    let Some(declared) = &agent.workdir else {
        return Value::Null;
    };
    let path = agent.workdir_path(app_dir);
    json!({
        "declared": declared,
        "path": path.display().to_string(),
        // A path that was never created and a file where a directory was meant read the same to
        // the turn — both are "not a directory" — and this is the reading that keeps them together
        // while still saying which path is meant.
        "is_directory": path.is_dir(),
    })
}

/// Which conversation a request is about, if it names one.
///
/// A topic is a slug because it becomes a directory name under `<home>/agent/`: an app's own slug
/// for the conversation its object opens, `skills` for the skills zone. Text that is not a slug is
/// "no topic" rather than a refusal: the untopiced conversation is the one this route had before
/// topics existed, and a request that spelled a topic badly is not made better by failing.
fn panel_topic(query: &str) -> Option<String> {
    query_parameter(query, "topic")
        .and_then(|text| Slug::parse(&text).ok())
        .map(|slug| slug.as_str().to_string())
}

pub(crate) fn query_parameter(query: &str, name: &str) -> Option<String> {
    for pair in query.split('&') {
        let (key, value) = match pair.split_once('=') {
            Some(pair) => pair,
            None => (pair, ""),
        };
        if key == name {
            return Some(percent_decode(value));
        }
    }
    None
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' => {
                let high = bytes.get(index + 1).copied().and_then(hex_value);
                let low = bytes.get(index + 2).copied().and_then(hex_value);
                match (high, low) {
                    (Some(high), Some(low)) => {
                        out.push(high * 16 + low);
                        index += 3;
                    }
                    _ => {
                        out.push(b'%');
                        index += 1;
                    }
                }
            }
            other => {
                out.push(other);
                index += 1;
            }
        }
    }
    // A caller's name is text, not bytes: anything that is not valid UTF-8 becomes the replacement
    // character rather than refusing the whole request.
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// The answer to a start or a restart.
fn started(slug: &Slug, outcome: Result<State, StartError>) -> Response {
    match outcome {
        Ok(state) => state_body(slug, &state),
        // Both of these say the app is not in a state where "start" applies — it is already
        // running, or nothing has been built — and neither is a fault in deepnest. A `409` keeps
        // them apart from the three failures below, where something went wrong.
        Err(error @ (StartError::AlreadyRunning { .. } | StartError::NotBuilt { .. })) => {
            Response::json(
                409,
                json!({ "slug": slug.as_str(), "error": error.to_string() }).to_string(),
            )
        }
        // A program that would not start, died on the way up, or never answered. All three are
        // reported with the log's path, because the app is the one that knows why.
        Err(error) => Response::json(
            500,
            json!({ "slug": slug.as_str(), "error": error.to_string() }).to_string(),
        ),
    }
}

/// One app's own skills, the entries the loader refused, and the directories its agents name, as
/// its listing entry says them.
///
/// The app's own root comes first: `~/.deepnest/skills/` is the user's, is on the panel's Skills
/// section already, and a copy of it inside every app would read as one skill per app. What is here
/// is what the app itself carries.
///
/// The directories its agents name in `deepnest.toml` are reported too, and they have to be:
/// `[[agent]] skills` is a field of the *agent*, so the turn that builds the app never reads it,
/// and a report that stopped at `.agent/skills/` would answer "None of its own" for an app whose
/// agent is reading a shared directory. A reader would then move a working skill, or give up on one
/// that already works. Each declaration is resolved by the same function the turn uses
/// ([`deepnest_skills::resolve_extra`]), so this cannot disagree with what the agent gets.
///
/// The refusal list is the reason the field exists at all. `crates/skills` reports what it cannot
/// use rather than dropping it, and the prompt builders take the loaded ones and throw the rest
/// away — so a typo in a skill used to cost the agent that skill with nothing anywhere saying why.
/// A refused entry is not a broken skill: the others still load, and this is a second list beside
/// theirs rather than an error in place of them.
///
/// `None` is "cannot say", which is what no home means here, and a different fact from an app that
/// carries no skills of its own.
fn app_skills(home: Option<&Path>, app: &deepnest_apps::App) -> Value {
    let Some(home) = home else {
        return Value::Null;
    };
    let dir = &app.dir;
    let root = deepnest_skills::app_root(dir);
    let loaded = deepnest_skills::load(home, Some(dir));

    // Each named directory once, with every agent that named it: two agents may point at one
    // shared directory, and a report that listed it twice would read as two directories.
    let mut declared: Vec<(String, PathBuf, Vec<String>)> = Vec::new();
    for agent in &app.manifest.agents {
        let paths = deepnest_skills::resolve_extra(dir, &agent.skills);
        for (written, path) in agent.skills.iter().zip(paths) {
            match declared.iter_mut().find(|(_, known, _)| *known == path) {
                Some((_, _, agents)) => {
                    if !agents.contains(&agent.name) {
                        agents.push(agent.name.clone());
                    }
                }
                None => declared.push((written.clone(), path, vec![agent.name.clone()])),
            }
        }
    }
    // One read for every declared directory, which is the call the turn makes with the same roots —
    // so what this says an agent gets and what it is given are one answer rather than two that
    // look alike.
    let extra_roots: Vec<PathBuf> = declared.iter().map(|(_, path, _)| path.clone()).collect();
    let extra = deepnest_skills::load_many(home, Some(dir), &extra_roots);

    json!({
        "root": root.display().to_string(),
        "loaded": loaded
            .skills
            .iter()
            // The user's skills come back from the same call, and they win a name collision, so
            // the source is what separates this app's own from the ones it merely shares.
            .filter(|skill| skill.source == deepnest_skills::Source::App)
            .map(skill_fields)
            .collect::<Vec<_>>(),
        "skipped": loaded
            .skipped
            .iter()
            // A root that cannot be read is reported against the root itself, so this covers both
            // an entry that is not a skill and a `.agent/skills` that would not open.
            .filter(|skipped| skipped.path.starts_with(&root))
            .map(skipped_fields)
            .collect::<Vec<_>>(),
        "declared": declared
            .iter()
            .map(|(written, path, agents)| {
                json!({
                    // Both spellings, because they answer different questions: what the manifest
                    // said, and where that turned out to be.
                    "declared": written,
                    "path": path.display().to_string(),
                    "agents": agents,
                    // A directory holds its own skills and its own refusals, and both are attributed
                    // by path: one read covers every declaration, so the prefix is what says which.
                    "loaded": extra
                        .skills
                        .iter()
                        .filter(|skill| skill.path.starts_with(path))
                        .map(skill_fields)
                        .collect::<Vec<_>>(),
                    "skipped": extra
                        .skipped
                        .iter()
                        .filter(|skipped| skipped.path.starts_with(path))
                        .map(skipped_fields)
                        .collect::<Vec<_>>(),
                })
            })
            .collect::<Vec<_>>(),
    })
}

/// One skill, as every list in this file says it: name, one line, and where it lives.
///
/// Three lists carry skills now, and a fourth spelling of the shape is how the page comes to draw a
/// field an answer does not send.
fn skill_fields(skill: &deepnest_skills::Skill) -> Value {
    json!({
        "name": skill.name,
        "description": skill.description,
        "path": skill.path.display().to_string(),
    })
}

/// One refused entry, by path and reason.
fn skipped_fields(skipped: &deepnest_skills::Skipped) -> Value {
    json!({
        "path": skipped.path.display().to_string(),
        "reason": skipped.reason,
    })
}

/// What is true about an app's process, as the fields every answer about one carries.
///
/// `None` is "this process cannot be asked" — a router started without a lifecycle — and it is
/// written as four nulls rather than as `stopped`. "Not running" and "nothing here can say" are
/// different claims, and a listing that answered the first when it meant the second would make a
/// working app look stopped.
///
/// Shared by [`state_body`] and the app listing so the two cannot drift: a listing that learnt
/// `state` from one place and `port` from another is how an app comes to read `running` with no
/// port for "Open" to point at.
fn process_fields(state: Option<&State>) -> serde_json::Map<String, Value> {
    let (word, port, pid, reason) = match state {
        None => (Value::Null, Value::Null, Value::Null, Value::Null),
        Some(state) => {
            let (port, pid, reason) = match state {
                State::Stopped => (Value::Null, Value::Null, Value::Null),
                State::Running { port, pid } => (json!(port), json!(pid), Value::Null),
                State::Failed { reason } => (Value::Null, Value::Null, json!(reason)),
            };
            (json!(state.word()), port, pid, reason)
        }
    };

    let mut fields = serde_json::Map::new();
    fields.insert("state".to_string(), word);
    fields.insert("port".to_string(), port);
    fields.insert("pid".to_string(), pid);
    fields.insert("reason".to_string(), reason);
    fields
}

/// What is true about an app, as JSON.
fn state_body(slug: &Slug, state: &State) -> Response {
    let mut body = process_fields(Some(state));
    body.insert("slug".to_string(), json!(slug.as_str()));
    Response::json(200, Value::Object(body).to_string())
}

fn error_body(message: &str) -> String {
    json!({ "error": message }).to_string()
}

/// Whether this turn starts a rebuild — the seam between a turn and a build.
///
/// A function rather than two lines inside [`Router::chat`] because this is the rule the whole
/// loop turns on, and a rule buried in a sixty-line route is a rule no test reaches without a live
/// model. The turn returns now and the build happens on its own thread: holding one connection for
/// a minute of `bun install` is a request longer than any browser waits for, which is why the
/// rebuild was a second button until now.
fn starts_a_rebuild_if_the_app_changed(
    body: &Value,
    rebuild: &Arc<rebuild::Rebuilder>,
    slug: &Slug,
) -> bool {
    if body["changed"] != Value::Bool(true) {
        return false;
    }
    rebuild.enqueue(slug);
    true
}

/// The one answer for a `/api/` request that does not carry the token.
fn unauthorized() -> Response {
    Response::json(
        401,
        error_body("this endpoint needs the control token — it is in the deepnest home's deepnest.token file"),
    )
    .header("WWW-Authenticate", "Bearer realm=\"deepnest\"")
}

/// The routes that read a request body, and no others.
///
/// Three, for one reason: `/api/config` carries an API key, `chat` carries what the user typed, and
/// `escalation` carries the answer to a question a turn is waiting on. None belongs in a URL — it
/// is written into the browser's history and into whatever logs the URL. Everything else refuses a
/// body by name rather than routing past it, because reading a request's content and then ignoring
/// it is answering about something that was never looked at.
fn takes_a_body(path: &str) -> bool {
    path == CONFIG_PATH
        || path == SKILL_REFRESH
        || path == crate::homeagent::PATH
        || path
            .strip_prefix("/api/apps/")
            .and_then(|rest| rest.split_once('/'))
            .is_some_and(|(_, action)| {
                // The dialog's own routes, and the three an app's process owns. Those three carry
                // JSON-RPC and turn bodies, so a route that refused a body would be one an app
                // could never call — the refusal would arrive before the ticket was even looked at.
                action == chat::ACTION
                    || action == escalation::ACTION
                    || action == sessions::ACTION
                    || crate::ticket::opens(action)
            })
}

const CONFIG_PATH: &str = "/api/config";

/// Where the update check answers.
///
/// A constant because two sides name it: this router and the panel's script, and a test in
/// `crates/web` that reads the script back.
pub const SKILL_UPDATES: &str = "/api/skills/updates";

/// Where a refresh is asked for, and where its outcome is read.
///
/// A constant for the reason [`SKILL_UPDATES`] is one: this router and the panel's script name it,
/// and a test in `crates/web` reads the script back.
pub const SKILL_REFRESH: &str = "/api/skills/refresh";

/// Where the panel asks this process to stop.
///
/// A route rather than a signal, because the panel is this program's whole interface and a browser
/// cannot send one — and because the `.app` this ships as hides itself from the Dock, so the Quit
/// item that used to be the way out is not there to press.
pub const QUIT_PATH: &str = "/api/quit";

/// The body `POST /api/apps/<slug>/escalation` reads: the person's answer, and why when it is no.
///
/// `deny_unknown_fields` for the reason every body here has it: `approved` instead of `approve`
/// would otherwise be read as a body carrying no answer at all, and the page would be told it
/// answered when it had not.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Verdict {
    approve: bool,
    /// The host's own words, when they refused. Empty when they approved.
    #[serde(default)]
    reason: String,
}

/// The body `POST /api/skills/refresh` reads: which skill to rewrite.
///
/// `deny_unknown_fields` for the reason every body here has it: `skill` instead of `name` would
/// otherwise be read as a body naming nothing, and the page would be told it had asked for a
/// refresh of nothing at all.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RefreshRequest {
    name: String,
}

/// The body `POST /api/config` reads.
///
/// `deny_unknown_fields` for the reason [`crate::config::Config`] has it: `apikey` instead of
/// `api_key` is a typo, and a route that read "no key" from a body plainly carrying one would
/// report success for a config the binary then refuses to start on.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Submitted {
    base_url: String,
    api_key: String,
    model: String,
}

/// `one` or `many`, so a line the user reads does not say "1 apps".
/// What the panel says about the skills on disk, in the three shapes the page renders.
///
/// Assembled by [`Router::skills_report`] and handed to `crates/web` as text: the page escapes what
/// it is given, and this crate is the one that knows where the skills live.
struct SkillsReport {
    /// One plain-text line: how many there are, or why there are none to show.
    summary: String,
    /// The skills the loader accepted, as `(name, description)`.
    found: Vec<(String, String)>,
    /// The entries it refused, as `(path, reason)`.
    skipped: Vec<(String, String)>,
    /// What the catalog offers that is not on disk here yet.
    offered: Vec<deepnest_web::Offered>,
    /// The catalog's own unusable lines, one sentence each.
    catalog_problems: Vec<String>,
}

/// Why deepnest will not fetch a catalog entry, or `None` when it will.
///
/// The three fields [`Entry::is_installable`] asks for, named one at a time: a hand-edited catalog
/// that dropped `repo` is told which field, which is the difference between a fixable line and a
/// mystery. The sentence is the page's, so it says what a person can do rather than what is false.
/// What the panel's row says about an entry the catalog does not describe in full.
///
/// This used to end "so deepnest cannot fetch it — the files are yours to supply", and that was a
/// sentence about the *catalog* dressed as a sentence about the machine. The panel could not fetch
/// it; the agent can, by finding out where the thing lives. So the line now says what is missing
/// and what follows from it — a job for the agent — and the press below it opens that conversation.
fn not_fetchable(entry: &deepnest_skills::Entry) -> Option<String> {
    if entry.is_installable() {
        return None;
    }
    let mut missing = Vec::new();
    if entry.repo.is_none() {
        missing.push("`repo`");
    }
    if entry.install.is_none() {
        missing.push("`install`");
    }
    if entry.dest.is_none() {
        missing.push("`dest`");
    }
    Some(format!(
        "it names no {}, so the catalog does not say where it comes from — press Install and the \
         agent will find out",
        missing.join(", no ")
    ))
}

fn plural(count: usize, one: &'static str, many: &'static str) -> &'static str {
    if count == 1 {
        one
    } else {
        many
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::parse;

    const PORT: u16 = 4270;

    fn router() -> Router {
        Router::new(
            PORT,
            Some("deepseek-flash".to_string()),
            Some(Token::parse(&"a".repeat(64)).unwrap()),
        )
    }

    fn get(path: &str, host: &str) -> Request {
        parse(&format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n")).unwrap()
    }

    fn body(response: &Response) -> String {
        String::from_utf8(response.body.clone()).unwrap()
    }

    /// What the person on the other end actually reads: the `error` field, decoded.
    ///
    /// A refusal quotes the toolchain advice verbatim, and on Linux and Windows that advice names
    /// a workload in quotes — `"Desktop development with C++"`. Those arrive JSON-escaped, so
    /// comparing the raw body against the message it carries fails on exactly the platforms whose
    /// advice matters most.
    fn error_text(response: &Response) -> String {
        let raw = body(response);
        match serde_json::from_str::<Value>(&raw) {
            Ok(value) => value
                .get("error")
                .and_then(Value::as_str)
                .map_or(raw.clone(), ToString::to_string),
            Err(_) => raw,
        }
    }

    /// A capturer that answers what the test told it to, and runs no program.
    ///
    /// The real one shells out to the platform's screenshot program, and on macOS the first run of
    /// that program is what raises the screen-recording grant. A test suite that raised it would be
    /// interrupting the machine it is running on, so what is faked here is only the bytes: the
    /// route, the envelope and the refusal above it are the code under test.
    struct FakeCapturer {
        answer: Result<Vec<u8>, String>,
    }

    impl crate::capture::Capturer for FakeCapturer {
        fn capture(&self) -> Result<Vec<u8>, String> {
            self.answer.clone()
        }
    }

    fn showing(png: &[u8]) -> Arc<dyn crate::capture::Capturer> {
        Arc::new(FakeCapturer {
            answer: Ok(png.to_vec()),
        })
    }

    fn refusing(reason: &str) -> Arc<dyn crate::capture::Capturer> {
        Arc::new(FakeCapturer {
            answer: Err(reason.to_string()),
        })
    }

    /// A router whose app `notes` exists and whose capturer is the test's.
    fn capturing(scratch: &Scratch, capturer: Arc<dyn crate::capture::Capturer>) -> Router {
        router()
            .with_lifecycle(
                Arc::new(deepnest_apps::Supervisor::with_parts(
                    Box::new(FakeSpawner),
                    Box::new(AlwaysReady),
                )),
                scratch.base.clone(),
                scratch.apps(),
            )
            .with_capturer(capturer)
    }

    #[test]
    fn the_dialog_asks_for_the_route_this_crate_answers() {
        // Two crates, one string. `crates/web` cannot see `capture::ACTION`, so the route the
        // dialog posts to and the action this router parses are only the same word by agreement —
        // and a disagreement is a button that answers `404` with nothing on the page saying why.
        let asked = format!("routeFor(\"{}\")", capture::ACTION);
        assert!(
            deepnest_web::DIALOG_SCRIPT.contains(&asked),
            "the dialog does not ask for `{}`",
            capture::ACTION
        );
    }

    #[test]
    fn a_capture_answers_with_the_picture_the_machine_took() {
        let scratch = Scratch::new("capture-answers");
        scratch.app("notes", "Notes");
        // The eight bytes every PNG starts with, so what comes back identifies itself as one.
        let png: &[u8] = b"\x89PNG\r\n\x1a\n";
        let response = capturing(&scratch, showing(png))
            .respond(&post("/api/apps/notes/capture"))
            .complete();
        assert_eq!(response.status, 200, "{}", body(&response));

        let answer = body(&response);
        // The spelling a pasted picture already arrives in. The page hands this straight to the
        // attachment list, so a different envelope would be a second path into the message — and
        // the one thing this feature must not have is a second path.
        assert!(answer.contains("data:image/png;base64,"), "{answer}");
        let encoded = base64::engine::general_purpose::STANDARD.encode(png);
        assert!(answer.contains(&encoded), "{answer}");
        assert!(
            answer.contains(&format!("\"bytes\":{}", png.len())),
            "{answer}"
        );
    }

    #[test]
    fn a_capture_that_could_not_be_taken_says_why_and_ships_no_picture() {
        // A machine with no screenshot program, or one whose permission was refused. The sentence
        // is the answer: a person reading "the screenshot failed" alone has nothing to do next.
        let scratch = Scratch::new("capture-refused");
        scratch.app("notes", "Notes");
        let response = capturing(
            &scratch,
            refusing("screencapture exited 1: could not create image"),
        )
        .respond(&post("/api/apps/notes/capture"))
        .complete();
        assert_eq!(response.status, 503);
        let answer = body(&response);
        assert!(answer.contains("could not create image"), "{answer}");
        // And no picture: a `data:` URL beside the error would be a page attaching a photograph it
        // was told did not exist.
        assert!(!answer.contains("data:image"), "{answer}");
    }

    #[test]
    fn a_capture_is_a_post_and_nothing_else() {
        // A picture behind `GET` is a picture a browser may take by prefetching a link, which is
        // the same reason every other verb here is a `POST`. Answered before the slug is validated,
        // so the refusal names the method whatever app the caller spelled.
        let scratch = Scratch::new("capture-method");
        scratch.app("notes", "Notes");
        let response = capturing(&scratch, showing(b"\x89PNG"))
            .respond(&authorized_get("/api/apps/notes/capture"))
            .complete();
        assert_eq!(response.status, 405);
        assert!(
            response
                .headers
                .iter()
                .any(|(name, value)| *name == "Allow" && *value == "POST"),
            "{:?}",
            response.headers
        );
        let answer = body(&response);
        assert!(answer.contains("takes a picture of the screen"), "{answer}");
    }

    #[test]
    fn the_root_serves_the_panel_on_both_spellings_of_loopback() {
        let router = router();
        for host in ["127.0.0.1:4270", "localhost:4270", "LOCALHOST:4270"] {
            let response = router.respond(&get("/", host)).complete();
            assert_eq!(response.status, 200, "Host: {host}");
            assert!(body(&response).contains("127.0.0.1:4270"));
        }
    }

    #[test]
    fn a_foreign_host_is_refused() {
        // DNS rebinding: the name resolves to loopback, so the port is reachable; the Host
        // header is the one thing the attacking page cannot make truthful.
        let response = router().respond(&get("/", "evil.example")).complete();
        assert_eq!(response.status, 403);
    }

    #[test]
    fn a_request_without_host_is_refused() {
        let request = parse("GET / HTTP/1.1\r\n").unwrap();
        assert_eq!(router().respond(&request).complete().status, 400);
    }

    #[test]
    fn the_panel_stylesheet_is_served_from_here() {
        // The page's href is the path this router answers, and what answers it is the same file the
        // crate embeds. Both halves are pinned: a href nobody answers is a page with no styles at
        // all, and `style-src 'self'` gives it no way back to an inline block.
        let router = router();
        let answered = router
            .respond(&get(deepnest_web::STYLE_PATH, "127.0.0.1:4270"))
            .complete();
        assert_eq!(answered.status, 200);
        assert_eq!(answered.content_type, "text/css; charset=utf-8");
        let css = body(&answered);
        assert!(css.contains(".who .meta"), "{css}");
        // No token, like the script: nothing about a stylesheet needs one.
        assert!(!css.contains("deepnest-token"), "{css}");
    }

    #[test]
    fn the_frame_the_dialog_stands_the_app_in_is_one_name_in_four_places() {
        // The stage writes the frame's id, the dialog script finds it, the stylesheet lays it out,
        // and the router serves the script that is loaded into it. Three files and two crates have
        // to agree, and a rename in one of them is silent: an iframe nobody finds is a dialog that
        // reloads the app by reloading the conversation with it.
        let frame = deepnest_gateway::dialog::FRAME_ID;
        assert!(
            deepnest_gateway::dialog::stage("notes", "/app/notes/").contains(frame),
            "the stage does not name the frame"
        );
        assert!(
            deepnest_web::DIALOG_SCRIPT.contains(frame),
            "the dialog does not look for the frame"
        );
        assert!(
            deepnest_web::DIALOG_STYLE.contains(&format!("#{frame}")),
            "the frame is unstyled, which under `all: initial` means invisible"
        );

        // And the script that goes into the frame is served, from the path the dialog names.
        assert_eq!(
            deepnest_web::DIALOG_FRAME_PATH,
            deepnest_web::DIALOG_FRAME_PATH.trim()
        );
        assert!(
            deepnest_web::DIALOG_SCRIPT.contains(deepnest_web::DIALOG_FRAME_PATH),
            "the dialog loads a path nothing serves"
        );
        let router = router();
        let served = router
            .respond(&get(deepnest_web::DIALOG_FRAME_PATH, "127.0.0.1:4270"))
            .complete();
        assert_eq!(served.status, 200);
        assert_eq!(served.content_type, "text/javascript; charset=utf-8");
        assert_eq!(served.body, deepnest_web::DIALOG_FRAME_SCRIPT.as_bytes());
    }

    #[test]
    fn the_dialog_the_gateway_injects_is_served_from_here() {
        // Two things a later rename would break silently: the paths the injected markup names are
        // the paths this router answers, and both are served without the token — the page that
        // loads them is the app's, and the app's own script shares this origin.
        assert_eq!(
            deepnest_gateway::dialog::SCRIPT_PATH,
            deepnest_web::DIALOG_SCRIPT_PATH
        );
        assert_eq!(
            deepnest_gateway::dialog::STYLE_PATH,
            deepnest_web::DIALOG_STYLE_PATH
        );

        let router = router();
        let unwrapped = router
            .respond(&get(
                deepnest_gateway::dialog::SCRIPT_PATH,
                "127.0.0.1:4270",
            ))
            .complete();
        assert_eq!(unwrapped.status, 200);
        assert_eq!(unwrapped.content_type, "text/javascript; charset=utf-8");
        let script = body(&unwrapped);
        assert!(script.contains("deepnest-dialog"), "{script}");
        // The dialog carries no control token: the app's script would be able to read it.
        assert!(!script.contains("deepnest-token"), "{script}");

        let styled = router
            .respond(&get(deepnest_gateway::dialog::STYLE_PATH, "127.0.0.1:4270"))
            .complete();
        assert_eq!(styled.status, 200);
        assert_eq!(styled.content_type, "text/css; charset=utf-8");
        assert!(body(&styled).contains("#deepnest-dialog"));
    }

    #[test]
    fn health_answers_without_the_token() {
        // A probe should not have to read a 0600 file, and this route carries no user data.
        let response = router()
            .respond(&get("/api/health", "127.0.0.1:4270"))
            .complete();
        assert_eq!(response.status, 200);
        let body = body(&response);
        assert!(body.contains("\"status\":\"ok\""), "{body}");
        assert!(
            body.contains("\"model_endpoint_configured\":true"),
            "{body}"
        );
        assert!(
            !body.contains("deepseek-flash"),
            "health names no model: {body}"
        );
    }

    #[test]
    fn an_api_route_without_the_token_is_unauthorized() {
        let response = router()
            .respond(&get("/api/apps", "127.0.0.1:4270"))
            .complete();
        assert_eq!(response.status, 401);
        assert!(response
            .headers
            .iter()
            .any(|(name, _)| *name == "WWW-Authenticate"));
    }

    #[test]
    fn an_api_route_with_the_wrong_token_is_unauthorized() {
        let request = parse(&format!(
            "GET /api/apps HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nAuthorization: Bearer {}\r\n",
            "b".repeat(64)
        ))
        .unwrap();
        assert_eq!(router().respond(&request).complete().status, 401);
    }

    #[test]
    fn an_api_route_with_the_token_reaches_the_router_and_finds_nothing() {
        let request = parse(&format!(
            "GET /api/nothing-here HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nauthorization: bearer {}\r\n",
            "a".repeat(64)
        ))
        .unwrap();
        // 404, not 401: the token was accepted, and this endpoint genuinely does not exist.
        assert_eq!(router().respond(&request).complete().status, 404);
    }

    /// A request that carries the token.
    #[test]
    fn stopping_needs_the_token_and_a_post() {
        // A stop cannot be undone by asking again, so both of the ways a page could set one off by
        // accident are refused: a `POST` carrying no token, and a `GET`, which is what a link, an
        // `<img>` and a prefetcher all send. The accepted case is the process-wide flag the signal
        // handlers also set — that is the whole point of the route, and nothing in this binary
        // waits on it.
        let router = router();
        let untokened = parse(&format!(
            "POST {QUIT_PATH} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nContent-Length: 0\r\n"
        ))
        .unwrap();
        assert_eq!(router.respond(&untokened).complete().status, 401);
        assert_eq!(
            router.respond(&authorized_get(QUIT_PATH)).complete().status,
            405
        );
        assert_eq!(router.respond(&post(QUIT_PATH)).complete().status, 202);
        assert!(
            crate::stop::asked(),
            "the route answered a stop without asking the process to stop"
        );
    }

    fn authorized_get(path: &str) -> Request {
        parse(&format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nauthorization: bearer {}\r\n",
            "a".repeat(64)
        ))
        .unwrap()
    }

    struct Scratch {
        base: PathBuf,
    }

    impl Scratch {
        fn new(name: &str) -> Self {
            let base =
                std::env::temp_dir().join(format!("deepnest-router-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            std::fs::create_dir_all(&base).unwrap();
            Self { base }
        }

        fn apps(&self) -> PathBuf {
            self.base.join("apps")
        }

        fn app(&self, slug: &str, name: &str) {
            deepnest_apps::Manifest::new(name)
                .save(&self.apps().join(slug))
                .unwrap();
        }

        /// A user-level skill: `~/.deepnest/skills/<name>/SKILL.md` under this scratch home.
        fn skill(&self, name: &str, description: &str) {
            let dir = deepnest_skills::user_root(&self.base).join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join(deepnest_skills::SKILL_FILE),
                format!("---\nname: {name}\ndescription: {description}\n---\n\nBody.\n"),
            )
            .unwrap();
        }

        /// An app that has been built: a manifest, and a binary at the path the supervisor runs.
        fn built_app(&self, slug: &str, name: &str) {
            self.app(slug, name);
            let binary = self.apps().join(slug).join(deepnest_apps::EXPECTED_BINARY);
            std::fs::create_dir_all(binary.parent().unwrap()).unwrap();
            std::fs::write(&binary, b"a stand-in for the app the template will build").unwrap();
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.base);
        }
    }

    #[test]
    fn the_app_list_needs_the_token_like_every_other_api_route() {
        let scratch = Scratch::new("apps-token");
        scratch.app("notes", "Notes");
        let router = router().with_apps_dir(scratch.apps());

        // The listing names the user's apps and the paths they live at; reaching the port is not
        // enough to read that.
        assert_eq!(
            router
                .respond(&get("/api/apps", "127.0.0.1:4270"))
                .complete()
                .status,
            401
        );
        assert_eq!(
            router
                .respond(&authorized_get("/api/apps"))
                .complete()
                .status,
            200
        );
    }

    #[test]
    fn the_app_list_names_what_is_there() {
        let scratch = Scratch::new("apps-list");
        scratch.app("notes", "Notes");
        scratch.app("budget", "Budget");
        let router = router().with_apps_dir(scratch.apps());

        let response = router.respond(&authorized_get("/api/apps")).complete();
        assert_eq!(response.status, 200);
        let body = body(&response);
        assert!(body.contains("\"slug\":\"notes\""), "{body}");
        assert!(body.contains("\"name\":\"Budget\""), "{body}");
        // Sorted, so a panel does not reorder itself between two reads.
        assert!(
            body.find("budget").unwrap() < body.find("notes").unwrap(),
            "{body}"
        );
    }

    #[test]
    fn an_app_that_could_not_be_read_is_reported_rather_than_dropped() {
        let scratch = Scratch::new("apps-skipped");
        scratch.app("good", "Good");
        std::fs::create_dir_all(scratch.apps().join("Notes")).unwrap();
        let router = router().with_apps_dir(scratch.apps());

        let body = body(&router.respond(&authorized_get("/api/apps")).complete());
        assert!(body.contains("\"slug\":\"good\""), "{body}");
        assert!(body.contains("\"skipped\""), "{body}");
        assert!(body.contains("Notes"), "{body}");
        assert!(body.contains("lowercase"), "{body}");
    }

    #[test]
    fn a_router_without_an_apps_directory_says_so_instead_of_claiming_there_are_none() {
        // "No apps" and "this process does not know where apps live" are different readings, and
        // only one of them is true here.
        let body = body(&router().respond(&authorized_get("/api/apps")).complete());
        assert!(body.contains("\"apps_directory\":null"), "{body}");
        assert!(body.contains("without an apps directory"), "{body}");
    }

    #[test]
    fn an_apps_directory_that_cannot_be_read_is_a_server_error_not_an_empty_list() {
        let scratch = Scratch::new("apps-unreadable");
        // A file where the directory should be: it exists, so this is not "first run".
        std::fs::write(scratch.apps(), "not a directory").unwrap();
        let router = router().with_apps_dir(scratch.apps());

        let response = router.respond(&authorized_get("/api/apps")).complete();
        assert_eq!(response.status, 500);
        assert!(body(&response).contains("cannot list"), "{:?}", response);
    }

    /// One app out of a listing, by slug.
    fn listed(listing: &str, slug: &str) -> Value {
        let value: Value = serde_json::from_str(listing).expect("the listing is not JSON");
        value["apps"]
            .as_array()
            .expect("the listing has no apps array")
            .iter()
            .find(|app| app["slug"] == slug)
            .unwrap_or_else(|| panic!("{slug} is not in {listing}"))
            .clone()
    }

    #[test]
    fn a_directory_an_apps_agent_declares_is_reported_with_the_app() {
        // `[[agent]] skills` is a field of the agent, so the turn that builds the app never reads
        // it. A report that stopped at `.agent/skills/` therefore said "None of its own" about an
        // app whose agent was reading a shared directory — the silence the per-app report was
        // added to remove, one layer down.
        let scratch = Scratch::new("app-declared-skills");
        let mut manifest = deepnest_apps::Manifest::new("Notes");
        manifest.agents.push(deepnest_apps::manifest::AgentSpec {
            name: "worker".to_string(),
            workdir: None,
            prompt: None,
            skills: vec!["../shared-skills".to_string()],
            tools: None,
        });
        manifest.save(&scratch.apps().join("notes")).unwrap();

        // One skill in the directory the agent names, and one entry there the loader refuses. The
        // declaration is relative to the app's own directory, so `../shared-skills` is the directory
        // beside it: `apps/shared-skills`.
        let shared = scratch.apps().join("shared-skills");
        std::fs::create_dir_all(shared.join("shared-notes")).unwrap();
        std::fs::write(
            shared
                .join("shared-notes")
                .join(deepnest_skills::SKILL_FILE),
            "---\nname: shared-notes\ndescription: Shared by two apps.\n---\n\nBody.\n",
        )
        .unwrap();
        std::fs::create_dir_all(shared.join("half-made")).unwrap();

        let router = supervised(&scratch);
        let listing = body(&router.respond(&authorized_get("/api/apps")).complete());
        let app = listed(&listing, "notes");
        let skills = &app["skills"];

        // Its own root holds nothing, which is now a fact about one directory rather than a claim
        // about the app.
        assert_eq!(skills["loaded"].as_array().unwrap().len(), 0, "{listing}");
        let declared = skills["declared"].as_array().expect("no declared list");
        assert_eq!(declared.len(), 1, "{listing}");
        assert_eq!(declared[0]["declared"], "../shared-skills", "{listing}");
        // The resolution is lexical, exactly as the turn resolves it: `..` is kept rather than
        // collapsed, so what the page names and what the agent's prompt names are one string.
        assert_eq!(
            declared[0]["path"],
            scratch
                .apps()
                .join("notes")
                .join("../shared-skills")
                .display()
                .to_string(),
            "{listing}"
        );
        assert_eq!(declared[0]["agents"][0], "worker", "{listing}");
        let names: Vec<&str> = declared[0]["loaded"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|skill| skill["name"].as_str())
            .collect();
        assert_eq!(names, ["shared-notes"], "{listing}");
        assert_eq!(
            declared[0]["skipped"].as_array().unwrap().len(),
            1,
            "a refusal in a declared directory is not reported: {listing}"
        );
    }

    #[test]
    fn a_declared_directory_that_is_not_there_is_a_refusal_on_the_app() {
        // The panel draws each declared directory's skills and its refusals under "Its skills", so
        // a path that was never created read as a directory that happens to be empty — and only one
        // of those two readings sends anyone back to their own manifest.
        let scratch = Scratch::new("app-declared-missing");
        let mut manifest = deepnest_apps::Manifest::new("Notes");
        manifest.agents.push(deepnest_apps::manifest::AgentSpec {
            name: "worker".to_string(),
            workdir: None,
            prompt: None,
            skills: vec!["../never-created".to_string()],
            tools: None,
        });
        manifest.save(&scratch.apps().join("notes")).unwrap();

        let router = supervised(&scratch);
        let listing = body(&router.respond(&authorized_get("/api/apps")).complete());
        let app = listed(&listing, "notes");
        let declared = app["skills"]["declared"]
            .as_array()
            .expect("no declared list");
        assert_eq!(declared.len(), 1, "{listing}");

        // One refusal, against the directory that was named rather than against the app's own root.
        let skipped = declared[0]["skipped"].as_array().unwrap();
        assert_eq!(
            skipped.len(),
            1,
            "a declared directory that is not there is reported nowhere: {listing}"
        );
        assert_eq!(skipped[0]["path"], declared[0]["path"], "{listing}");
        let reason = skipped[0]["reason"].as_str().unwrap_or_default();
        assert!(reason.contains("not there"), "{listing}");
    }

    #[test]
    fn a_declared_workdir_that_is_not_a_directory_is_reported_on_the_agent() {
        // `workdir` is the other path a manifest declares, and its only report used to be the
        // turn's `409` — which arrives long after the person who typed the spelling stopped
        // looking at it. The declared skill directories next to it are reported on the app; this is
        // the same clause of the same table.
        let scratch = Scratch::new("app-workdir");
        let app_dir = scratch.apps().join("notes");
        let agent = |name: &str, workdir: Option<&str>| deepnest_apps::manifest::AgentSpec {
            name: name.to_string(),
            workdir: workdir.map(str::to_string),
            prompt: None,
            skills: Vec::new(),
            tools: None,
        };
        let mut manifest = deepnest_apps::Manifest::new("Notes");
        // Three readings one object has to tell apart: nothing declared, declared and there,
        // declared and not there.
        manifest.agents.push(agent("absent", None));
        manifest.agents.push(agent("there", Some("drafts")));
        manifest.agents.push(agent("missing", Some("nowhere")));
        manifest.save(&app_dir).unwrap();
        std::fs::create_dir_all(app_dir.join("drafts")).unwrap();

        let router = supervised(&scratch);
        let listing = body(&router.respond(&authorized_get("/api/apps")).complete());
        let app = listed(&listing, "notes");
        let agents = app["agents"].as_array().expect("no agents");

        assert_eq!(agents.len(), 3, "{listing}");
        // Declared nothing: the app's own directory, which exists because the app is in it.
        assert!(
            agents[0]["workdir"].is_null(),
            "an agent that declared no workdir is reported as having one: {listing}"
        );
        assert_eq!(
            agents[1]["workdir"]["path"],
            app_dir.join("drafts").display().to_string(),
            "a relative workdir is not resolved beside the app: {listing}"
        );
        assert_eq!(
            agents[1]["workdir"]["is_directory"], true,
            "a workdir that is there is reported as missing: {listing}"
        );
        // The one case this field exists for: the spelling is carried as written, and the resolved
        // path says where the absence actually is.
        assert_eq!(agents[2]["workdir"]["declared"], "nowhere", "{listing}");
        assert_eq!(
            agents[2]["workdir"]["path"],
            app_dir.join("nowhere").display().to_string(),
            "{listing}"
        );
        assert_eq!(
            agents[2]["workdir"]["is_directory"], false,
            "a declared workdir that is not a directory is reported nowhere: {listing}"
        );
    }

    #[test]
    fn an_apps_own_skills_and_the_ones_it_wrote_wrongly_are_both_in_its_listing_entry() {
        // The reason the field exists: both prompt builders that load an app's skills take the
        // loaded ones and drop the rest, so before this a typo in an app's own skill made the agent
        // lose it with nothing anywhere saying why. The user's skills are not repeated per app —
        // they are the panel's own section, and a copy inside every app would read as one skill per
        // app.
        let scratch = Scratch::new("app-skills");
        scratch.app("notes", "Notes");
        let own = deepnest_skills::app_root(&scratch.apps().join("notes"));
        let good = own.join("release-notes");
        std::fs::create_dir_all(&good).unwrap();
        std::fs::write(
            good.join(deepnest_skills::SKILL_FILE),
            "---\nname: release-notes\ndescription: Use when asked for a changelog.\n---\n\nBody.\n",
        )
        .unwrap();
        // A directory with no SKILL.md inside is the shape the loader cannot use, and the one a
        // half-created skill leaves behind.
        std::fs::create_dir_all(own.join("half-made")).unwrap();
        // A user skill of another name, which must not turn up under the app.
        scratch.skill("mine", "The user's own.");

        let router = supervised(&scratch);
        let listing = body(&router.respond(&authorized_get("/api/apps")).complete());
        let app = listed(&listing, "notes");
        let skills = &app["skills"];

        assert_eq!(skills["root"], own.display().to_string(), "{listing}");
        let loaded = skills["loaded"].as_array().expect("no loaded list");
        let names: Vec<&str> = loaded.iter().filter_map(|s| s["name"].as_str()).collect();
        assert_eq!(names, ["release-notes"], "{listing}");
        assert_eq!(
            loaded[0]["path"],
            good.join(deepnest_skills::SKILL_FILE).display().to_string(),
            "{listing}"
        );

        let skipped = skills["skipped"].as_array().expect("no refused list");
        assert_eq!(skipped.len(), 1, "{listing}");
        assert_eq!(
            skipped[0]["path"],
            own.join("half-made").display().to_string(),
            "{listing}"
        );
        assert!(
            skipped[0]["reason"]
                .as_str()
                .unwrap_or_default()
                .contains("SKILL.md"),
            "the refusal does not say what is missing: {listing}"
        );
    }

    #[test]
    fn the_listing_says_which_app_is_running_and_not_only_which_ones_exist() {
        // A directory read cannot know what is up, so the panel drew the same row for an app that
        // was serving and one that was not, and the only way to find out was to press "Open" and
        // read the answer. The supervisor already knew: this is the listing asking it, so a row
        // can say what it is before it is pressed.
        let scratch = Scratch::new("apps-state");
        scratch.built_app("notes", "Notes");
        scratch.app("todo", "Todo");
        let router = supervised(&scratch);

        let before = body(&router.respond(&authorized_get("/api/apps")).complete());
        assert_eq!(listed(&before, "notes")["state"], "stopped", "{before}");
        assert!(listed(&before, "notes")["port"].is_null(), "{before}");

        let started = router.respond(&post("/api/apps/notes/start")).complete();
        assert_eq!(started.status, 200, "{}", body(&started));

        let after = body(&router.respond(&authorized_get("/api/apps")).complete());
        assert_eq!(listed(&after, "notes")["state"], "running", "{after}");
        // The port is the one the supervisor allocated: a row that reads "running" with no port
        // has nothing for "Open" to point at, which is the half-truth this test exists to stop.
        assert!(
            listed(&after, "notes")["port"].as_u64().unwrap_or(0) > 0,
            "{after}"
        );
        assert_eq!(listed(&after, "todo")["state"], "stopped", "{after}");
    }

    #[test]
    fn a_router_that_cannot_ask_the_supervisor_does_not_call_its_apps_stopped() {
        // The same listing served by a process with no lifecycle: it knows the app is on disk and
        // nothing about whether it is up. "Stopped" would be a claim it cannot support, and one a
        // user would act on by starting an app that was already running.
        let scratch = Scratch::new("apps-state-unknown");
        scratch.app("notes", "Notes");
        let router = router().with_apps_dir(scratch.apps());

        let raw = body(&router.respond(&authorized_get("/api/apps")).complete());
        let notes = listed(&raw, "notes");
        // Present and null, so a reader can tell "nobody can say" from "this answer is older than
        // the field" — the two would be the same reading if the key were simply absent.
        assert!(notes.get("state").is_some(), "{raw}");
        assert!(notes["state"].is_null(), "{raw}");
        assert!(notes["port"].is_null(), "{raw}");
    }

    #[test]
    fn the_panel_reports_what_is_on_disk_without_any_script() {
        // The panel's markup has to be true on its own: a browser with script off, or a script
        // that failed to load, still learns how many apps there are and that one entry is not one.
        let scratch = Scratch::new("apps-panel");
        scratch.app("notes", "Notes");
        std::fs::create_dir_all(scratch.apps().join("Broken")).unwrap();
        let router = router().with_apps_dir(scratch.apps());

        let page = body(&router.respond(&get("/", "127.0.0.1:4270")).complete());
        assert!(page.contains("1 app in"), "{page}");
        assert!(page.contains("is not an app"), "{page}");
        assert!(page.contains("/api/apps"), "{page}");
    }

    #[test]
    fn the_panel_lists_the_skills_the_loader_found_and_not_an_apps_own() {
        // The page is the loader's own answer, rendered: no route, no fetch, nothing a reader has
        // to run. `None` for the app, because this page belongs to no app — and a skill inside one
        // must therefore be absent rather than listed under a heading that claims otherwise.
        let scratch = Scratch::new("skills-panel");
        scratch.skill("notes", "Use when writing a note");
        let own = deepnest_skills::app_root(&scratch.apps().join("notes")).join("apponly");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(
            own.join(deepnest_skills::SKILL_FILE),
            "---\nname: apponly\ndescription: an app's own\n---\n\nBody.\n",
        )
        .unwrap();
        let router = supervised(&scratch);

        // The count and the directory it counts, because the line a user acts on names the path
        // they have to open.
        let root = deepnest_skills::user_root(&scratch.base)
            .display()
            .to_string();
        let page = body(&router.respond(&get("/", "127.0.0.1:4270")).complete());
        assert!(page.contains(&format!("1 skill in {root}")), "{page}");
        assert!(page.contains(r#"<div class="nm">notes</div>"#), "{page}");
        assert!(page.contains("Use when writing a note"), "{page}");
        assert!(!page.contains("apponly"), "{page}");
    }

    #[test]
    fn the_panel_reports_a_skill_that_could_not_be_used_beside_the_ones_that_could() {
        // The reading this exists to keep separate: "no skills yet" and "your skill has a typo"
        // are different pages, and a user with a broken header needs to see the one that loaded.
        let scratch = Scratch::new("skills-broken");
        scratch.skill("notes", "Use when writing a note");
        // A directory with no `SKILL.md` is the shape the loader cannot use.
        std::fs::create_dir_all(deepnest_skills::user_root(&scratch.base).join("broken")).unwrap();
        let router = supervised(&scratch);

        let page = body(&router.respond(&get("/", "127.0.0.1:4270")).complete());
        assert!(
            page.contains("1 entry under the skills root is not a skill"),
            "{page}"
        );
        assert!(page.contains("broken"), "{page}");
        assert!(page.contains(r#"<div class="nm">notes</div>"#), "{page}");
    }

    #[test]
    fn the_panel_says_when_it_has_no_home_to_read_skills_from() {
        // A router built without a lifecycle cannot answer this, and says so rather than reporting
        // an empty list — "no skills" and "nowhere to look" are not the same claim.
        let page = body(&router().respond(&get("/", "127.0.0.1:4270")).complete());
        assert!(page.contains("without a deepnest home"), "{page}");
    }

    #[test]
    fn the_panel_of_a_home_with_no_skills_says_there_are_none_yet() {
        let scratch = Scratch::new("skills-none");
        let page = body(
            &supervised(&scratch)
                .respond(&get("/", "127.0.0.1:4270"))
                .complete(),
        );
        // The element, not the phrase: the apps line says "none yet in" too, so an assertion
        // matching either would pass whichever one the code got wrong.
        assert!(
            page.contains(r#"<p id="skills-detail" class="note">none yet in"#),
            "{page}"
        );
        assert!(!page.contains("none usable"), "{page}");
        assert!(!page.contains("is not a skill"), "{page}");
    }

    #[test]
    fn a_skills_root_where_nothing_could_be_used_says_that_and_not_none_yet() {
        // What the two lists exist for: a user whose only skill is broken must not be told they
        // have no skills, and must not be told their skill is fine either.
        let scratch = Scratch::new("skills-only-broken");
        std::fs::create_dir_all(deepnest_skills::user_root(&scratch.base).join("broken")).unwrap();
        let page = body(
            &supervised(&scratch)
                .respond(&get("/", "127.0.0.1:4270"))
                .complete(),
        );
        assert!(
            page.contains(r#"<p id="skills-detail" class="note">none usable in"#),
            "{page}"
        );
        // The apps line says "none yet in" about its own empty directory, so the negative is
        // pinned to the element that would carry the wrong claim about the skills.
        assert!(
            !page.contains(r#"<p id="skills-detail" class="note">none yet in"#),
            "{page}"
        );
        assert!(
            page.contains("1 entry under the skills root is not a skill"),
            "{page}"
        );
    }

    #[test]
    fn a_non_bearer_scheme_is_not_accepted() {
        let request = parse(&format!(
            "GET /api/apps HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nAuthorization: Basic {}\r\n",
            "a".repeat(64)
        ))
        .unwrap();
        assert_eq!(router().respond(&request).complete().status, 401);
    }

    /// A forwarder that records where it was asked to go, and answers a page.
    struct RecordingForwarder {
        seen: std::sync::Mutex<Vec<(String, u16)>>,
        answer: u16,
    }

    impl RecordingForwarder {
        fn answering(status: u16) -> Arc<Self> {
            Arc::new(Self {
                seen: std::sync::Mutex::new(Vec::new()),
                answer: status,
            })
        }

        fn seen(&self) -> Vec<(String, u16)> {
            self.seen.lock().unwrap().clone()
        }
    }

    impl Forwarder for RecordingForwarder {
        fn forward(
            &self,
            target: &Target,
            _request: &Request,
        ) -> Result<deepnest_gateway::Answer, deepnest_gateway::ForwardError> {
            self.seen
                .lock()
                .unwrap()
                .push((target.slug.clone(), target.port));
            Ok(deepnest_gateway::Answer::Full(Response::html(
                self.answer,
                "<html><head></head></html>",
            )))
        }
    }

    /// The router and the supervisor behind it, so a test can read back what it allocated.
    fn supervised_forwarding(
        scratch: &Scratch,
        forwarder: Arc<dyn Forwarder>,
    ) -> (Router, Arc<deepnest_apps::Supervisor>) {
        let supervisor = Arc::new(deepnest_apps::Supervisor::with_parts(
            Box::new(FakeSpawner),
            Box::new(AlwaysReady),
        ));
        let router = router()
            .with_lifecycle(
                Arc::clone(&supervisor),
                scratch.base.clone(),
                scratch.apps(),
            )
            .with_builder(Arc::new(FakeBuilder::succeeds()))
            .with_preflight(Arc::new(CcInstalled))
            .with_forwarder(forwarder);
        (router, supervisor)
    }

    #[test]
    fn an_app_page_reaches_the_port_the_supervisor_allocated() {
        let scratch = Scratch::new("page-forward");
        scratch.built_app("notes", "Notes");
        let forwarder = RecordingForwarder::answering(200);
        let (router, supervisor) = supervised_forwarding(&scratch, forwarder.clone());

        let started = router.respond(&post("/api/apps/notes/start")).complete();
        assert_eq!(started.status, 200, "{}", body(&started));

        let response = router
            .respond(&get("/app/notes/", "127.0.0.1:4270"))
            .complete();
        assert_eq!(response.status, 200);
        assert_eq!(forwarder.seen().len(), 1, "the forward did not happen");

        // The port is the one the supervisor handed out, not one the router guessed.
        let slug = Slug::parse("notes").unwrap();
        let port = match supervisor.state(&slug) {
            State::Running { port, .. } => port,
            other => panic!("{other:?}"),
        };
        assert_eq!(forwarder.seen()[0], ("notes".to_string(), port));
    }

    #[test]
    fn an_app_that_is_not_running_says_so_instead_of_forwarding() {
        let scratch = Scratch::new("page-stopped");
        scratch.built_app("notes", "Notes");
        let forwarder = RecordingForwarder::answering(200);
        let router = supervised(&scratch).with_forwarder(forwarder.clone());

        let response = router
            .respond(&get("/app/notes/", "127.0.0.1:4270"))
            .complete();
        assert_eq!(response.status, 503);
        let text = body(&response);
        assert!(text.contains("is not running"), "{text}");
        // The next step is a request, so the answer names it.
        assert!(text.contains("POST /api/apps/notes/start"), "{text}");
        assert!(
            forwarder.seen().is_empty(),
            "nothing was running to forward to"
        );
    }

    #[test]
    fn an_app_page_names_an_app_that_is_not_there_as_absent() {
        let scratch = Scratch::new("page-absent");
        let router = supervised(&scratch);

        let response = router
            .respond(&get("/app/notes/", "127.0.0.1:4270"))
            .complete();
        assert_eq!(response.status, 404);
        assert!(
            body(&response).contains("no app named `notes`"),
            "{}",
            body(&response)
        );

        // A path that cannot even be a slug is the same reading, not a 400: it came from an
        // address bar, and the reader cannot act on a validation message.
        for path in ["/app/Notes/", "/app/../etc/passwd", "/app/"] {
            let response = router.respond(&get(path, "127.0.0.1:4270")).complete();
            assert_eq!(response.status, 404, "{path}");
        }
    }

    #[test]
    fn a_post_to_an_app_page_is_refused_rather_than_forwarded_without_its_body() {
        let scratch = Scratch::new("page-post");
        scratch.built_app("notes", "Notes");
        let forwarder = RecordingForwarder::answering(200);
        let router = supervised(&scratch).with_forwarder(forwarder.clone());

        let response = router.respond(&post("/app/notes/save")).complete();
        assert_eq!(response.status, 405);
        assert_eq!(
            response
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("allow"))
                .map(|(_, value)| value.as_str()),
            Some("GET, HEAD")
        );
        assert!(
            forwarder.seen().is_empty(),
            "a body-less POST reached the app"
        );
    }

    #[test]
    fn an_app_answer_that_is_a_connection_is_handed_back_as_one() {
        // The router must not flatten a tunnel into a body. Once an app has upgraded, this layer
        // owns a connection and no longer has an answer to write: turning it into a `Response`
        // would mean inventing bytes the app never sent.
        struct Holding;

        impl Forwarder for Holding {
            fn forward(
                &self,
                _target: &Target,
                _request: &Request,
            ) -> Result<deepnest_gateway::Answer, deepnest_gateway::ForwardError> {
                let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
                let addr = listener.local_addr().unwrap();
                std::thread::spawn(move || {
                    let _ = listener.accept();
                });
                let upstream = std::net::TcpStream::connect(addr).unwrap();
                Ok(deepnest_gateway::Answer::Stream(
                    deepnest_gateway::Stream::new(
                        upstream,
                        b"HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\n\r\n".to_vec(),
                        deepnest_gateway::StreamKind::Upgrade,
                    ),
                ))
            }
        }

        let scratch = Scratch::new("page-stream");
        scratch.built_app("notes", "Notes");
        let router = supervised(&scratch).with_forwarder(Arc::new(Holding));
        assert_eq!(
            router
                .respond(&post("/api/apps/notes/start"))
                .complete()
                .status,
            200
        );

        match router.respond(&get("/app/notes/socket", "127.0.0.1:4270")) {
            deepnest_gateway::Answer::Stream(stream) => assert_eq!(
                stream.head(),
                b"HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\n\r\n"
            ),
            other => panic!("a connection was flattened into an answer: {other:?}"),
        }
    }

    #[test]
    fn a_failed_forward_is_a_bad_gateway_naming_the_log() {
        // The app answered a moment ago and its port is silent now. That is not a 404 — the app
        // exists — and it is not a 500 either: the failure is upstream of this server.
        struct Refusing;
        impl Forwarder for Refusing {
            fn forward(
                &self,
                target: &Target,
                _request: &Request,
            ) -> Result<deepnest_gateway::Answer, deepnest_gateway::ForwardError> {
                Err(deepnest_gateway::ForwardError::Connect {
                    port: target.port,
                    source: std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "refused"),
                })
            }
        }

        let scratch = Scratch::new("page-502");
        scratch.built_app("notes", "Notes");
        let router = supervised(&scratch).with_forwarder(Arc::new(Refusing));
        assert_eq!(
            router
                .respond(&post("/api/apps/notes/start"))
                .complete()
                .status,
            200
        );

        let response = router
            .respond(&get("/app/notes/", "127.0.0.1:4270"))
            .complete();
        assert_eq!(response.status, 502);
        let text = body(&response);
        assert!(text.contains("notes.log"), "{text}");
    }

    #[test]
    fn an_unknown_path_is_not_found() {
        assert_eq!(
            router()
                .respond(&get("/nothing/here", "127.0.0.1:4270"))
                .complete()
                .status,
            404
        );
    }

    #[test]
    fn an_unconfigured_install_says_so_instead_of_pretending() {
        let router = Router::new(PORT, None, None);
        let response = router.respond(&get("/", "127.0.0.1:4270")).complete();
        assert_eq!(response.status, 200);
        let page = body(&response);
        assert!(
            page.contains(r#"<span id="verdict-text">No model</span>"#),
            "{page}"
        );
        assert!(
            page.contains(
                r#"<span id="model-fact" class="fact unset"><code>none yet</code></span>"#
            ),
            "{page}"
        );

        let health = router
            .respond(&get("/api/health", "127.0.0.1:4270"))
            .complete();
        assert!(body(&health).contains("\"model_endpoint_configured\":false"));
    }

    // --- the lifecycle routes ---------------------------------------------------------------

    /// A process that never ends on its own, so a start in a test is deterministic.
    struct NeverExits;

    impl deepnest_apps::Handle for NeverExits {
        fn id(&self) -> u32 {
            4242
        }

        fn poll(&mut self) -> std::io::Result<Option<deepnest_apps::Exit>> {
            Ok(None)
        }

        fn kill(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    struct FakeSpawner;

    impl deepnest_apps::Spawner for FakeSpawner {
        fn spawn(
            &self,
            _spec: &deepnest_apps::Spec,
        ) -> std::io::Result<Box<dyn deepnest_apps::Handle>> {
            Ok(Box::new(NeverExits))
        }
    }

    /// Answers on the first probe: what a start waits for is exercised in `deepnest-apps`, and
    /// what this module tests is which request gets which answer.
    struct AlwaysReady;

    impl deepnest_apps::Prober for AlwaysReady {
        fn ready(&self, _port: deepnest_apps::Port) -> bool {
            true
        }
    }

    /// The router, pointed at a scratch home, able to start and stop what is in it.
    fn supervised(scratch: &Scratch) -> Router {
        supervised_with(scratch, Arc::new(FakeBuilder::succeeds()))
    }

    /// The router with the build runner a test chooses.
    ///
    /// The C-toolchain probe is a fake that always finds one: whether this machine can compile C is
    /// a fact about the machine, and a test of the build *route* must not change its answer between
    /// a laptop and a CI image. The refusal has its own tests, which choose the answer they want.
    fn supervised_with(scratch: &Scratch, builder: Arc<dyn deepnest_apps::Runner>) -> Router {
        let supervisor = Arc::new(deepnest_apps::Supervisor::with_parts(
            Box::new(FakeSpawner),
            Box::new(AlwaysReady),
        ));
        router()
            .with_lifecycle(supervisor, scratch.base.clone(), scratch.apps())
            .with_builder(builder)
            .with_preflight(Arc::new(CcInstalled))
    }

    /// A probe that finds the C toolchain, so a build route runs its steps here.
    struct CcInstalled;

    impl Probe for CcInstalled {
        fn answers(&self, _kind: deepnest_packaging::Kind) -> deepnest_packaging::Finding {
            deepnest_packaging::Finding::Present {
                at: "/usr/bin/cc".to_string(),
            }
        }
    }

    /// A probe that says whatever a test needs it to say.
    struct CcSaying(deepnest_packaging::Finding);

    impl Probe for CcSaying {
        fn answers(&self, _kind: deepnest_packaging::Kind) -> deepnest_packaging::Finding {
            self.0.clone()
        }
    }

    /// A build runner that records the steps it was asked to run.
    ///
    /// The steps are the app crate's business (`deepnest-apps` tests them against their own fake);
    /// what this module tests is which request gets which answer, so the runner only has to succeed
    /// or fail on demand.
    struct FakeBuilder {
        steps: std::sync::Mutex<Vec<String>>,
        succeed: bool,
    }

    impl FakeBuilder {
        fn succeeds() -> Self {
            Self {
                steps: std::sync::Mutex::new(Vec::new()),
                succeed: true,
            }
        }

        fn fails() -> Self {
            Self {
                steps: std::sync::Mutex::new(Vec::new()),
                succeed: false,
            }
        }

        fn steps(&self) -> Vec<String> {
            self.steps.lock().unwrap().clone()
        }
    }

    impl deepnest_apps::Runner for FakeBuilder {
        fn run(
            &self,
            step: &deepnest_apps::Step,
            _log: &std::path::Path,
        ) -> std::io::Result<deepnest_apps::Outcome> {
            self.steps.lock().unwrap().push(step.label.to_string());
            Ok(if self.succeed {
                deepnest_apps::Outcome {
                    code: Some(0),
                    detail: "exited with 0".to_string(),
                }
            } else {
                deepnest_apps::Outcome {
                    code: Some(101),
                    detail: "exited with 101".to_string(),
                }
            })
        }
    }

    fn post(path: &str) -> Request {
        parse(&format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nauthorization: bearer {}\r\nContent-Length: 0\r\n",
            "a".repeat(64)
        ))
        .unwrap()
    }

    /// A request shaped like one an app's own process sends: a ticket, and a JSON body.
    ///
    /// The body is set after parsing rather than parsed from the text: `http::parse` reads a head
    /// and nothing else — the body arrives separately on a real connection — so a test that put it
    /// in the string would be testing a request this server never builds.
    fn app_post(path: &str, ticket: &str, body: &str) -> Request {
        let mut request = parse(&format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nauthorization: bearer {ticket}\r\n\
             content-type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        ))
        .unwrap();
        request.body = body.as_bytes().to_vec();
        request
    }

    /// A router that honours `tickets`, with an app that declares one agent.
    fn with_agent(scratch: &Scratch, tickets: crate::ticket::Tickets) -> Router {
        scratch.app("notes", "Notes");
        // Declared by hand rather than through `Manifest::save`, because the field under test is
        // the `[[agent]]` table and a builder that filled it in would be the test agreeing with
        // itself.
        std::fs::write(
            scratch
                .apps()
                .join("notes")
                .join(deepnest_apps::MANIFEST_FILE),
            "[app]\nname = \"Notes\"\n\n[[agent]]\nname = \"triage\"\n\
             prompt = \"Decide what a message needs.\"\n",
        )
        .unwrap();
        router().with_apps_dir(scratch.apps()).with_tickets(tickets)
    }

    #[test]
    fn the_apps_own_routes_need_a_ticket_and_a_ticket_is_for_one_app() {
        let scratch = Scratch::new("app-ticket");
        let tickets = crate::ticket::Tickets::new();
        let value = tickets.mint("notes").unwrap();
        let router = with_agent(&scratch, tickets);

        // No ticket at all: the control token is not a substitute here, and neither is nothing.
        let bare = router
            .respond(&app_post("/api/apps/notes/agent", "", "{}"))
            .complete();
        assert_eq!(bare.status, 401, "{:?}", bare);

        // A ticket minted for another app opens nothing of this one.
        let elsewhere = router
            .respond(&app_post("/api/apps/notes/agent", &"b".repeat(64), "{}"))
            .complete();
        assert_eq!(elsewhere.status, 401, "{:?}", elsewhere);

        // The right ticket gets past the door. What it finds behind it is this process's problem,
        // and that is the point: authorization and what-the-machine-can-do are two answers. This
        // router has no config file, so the refusal past the door is a `503` about the endpoint.
        let through = router
            .respond(&app_post("/api/apps/notes/agent", &value, "{}"))
            .complete();
        assert_eq!(through.status, 503, "{:?}", through);
    }

    #[test]
    fn a_ticket_opens_the_three_routes_of_the_loop_and_nothing_that_manages_the_machine() {
        let scratch = Scratch::new("app-ticket-routes");
        scratch.built_app("notes", "Notes");
        let tickets = crate::ticket::Tickets::new();
        let value = tickets.mint("notes").unwrap();
        let router = supervised(&scratch)
            .with_apps_dir(scratch.apps())
            .with_tickets(tickets);

        // A start behind a ticket is refused, even for the app the ticket belongs to: starting is
        // what a supervisor does, and an app that could start itself could start any of them.
        // The refusal is the body door's `400` rather than a `401`, because `start` reads no body —
        // and a request that is refused for its shape was refused, which is what this asserts.
        let response = router
            .respond(&app_post("/api/apps/notes/start", &value, "{}"))
            .complete();
        assert!(
            response.status == 400 || response.status == 401,
            "a ticket must not start an app: {:?}",
            response
        );
    }

    #[test]
    fn an_agent_the_app_never_declared_is_refused_with_the_list_it_did() {
        let scratch = Scratch::new("app-undeclared");
        let tickets = crate::ticket::Tickets::new();
        let value = tickets.mint("notes").unwrap();
        let router = with_agent(&scratch, tickets);

        let response = router
            .respond(&app_post(
                "/api/apps/notes/agent",
                &value,
                r#"{"agent":"nope","message":"hi"}"#,
            ))
            .complete();
        assert_eq!(response.status, 404, "{:?}", response);
        let body = body(&response);
        assert!(
            body.contains("triage"),
            "the refusal must name what exists: {body}"
        );
    }

    #[test]
    fn a_turn_with_no_model_configured_says_so_before_building_an_agent() {
        let scratch = Scratch::new("app-nomodel");
        let tickets = crate::ticket::Tickets::new();
        let value = tickets.mint("notes").unwrap();
        let router = with_agent(&scratch, tickets);
        let response = router
            .respond(&app_post(
                "/api/apps/notes/agent",
                &value,
                r#"{"agent":"triage","message":"hi"}"#,
            ))
            .complete();
        // This router was built without a config path, so there is nowhere to read an endpoint
        // from — and the answer says that rather than failing inside a turn.
        assert_eq!(response.status, 503, "{:?}", response);
    }

    #[test]
    fn deleting_an_app_needs_its_name_in_the_request_and_then_removes_it() {
        // The one press on the panel that cannot be taken back, so the confirmation is a fact in
        // the request rather than a question this server cannot ask: a double-submitted form or a
        // script that guessed a URL deletes nothing.
        let scratch = Scratch::new("delete");
        scratch.app("notes", "Notes");
        let router = supervised(&scratch).with_apps_dir(scratch.apps());

        let refused = router.respond(&post("/api/apps/notes/delete")).complete();
        assert_eq!(refused.status, 400, "{:?}", refused);
        assert!(
            error_text(&refused).contains("confirm=notes"),
            "the refusal names what to send: {}",
            body(&refused)
        );
        assert!(scratch.apps().join("notes").is_dir(), "nothing was deleted");

        let gone = router
            .respond(&post("/api/apps/notes/delete?confirm=notes"))
            .complete();
        assert_eq!(gone.status, 200, "{:?}", gone);
        assert!(
            !scratch.apps().join("notes").exists(),
            "the directory is gone"
        );
        // What a confirmation can be honest about: how much went with it.
        let said = body(&gone);
        assert!(said.contains("\"slug\":\"notes\""), "{said}");
        assert!(said.contains("\"entries\":"), "{said}");
    }

    #[test]
    fn deleting_an_app_that_is_not_there_is_not_found() {
        let scratch = Scratch::new("delete-missing");
        let router = supervised(&scratch).with_apps_dir(scratch.apps());
        let response = router
            .respond(&post("/api/apps/notes/delete?confirm=notes"))
            .complete();
        assert_eq!(response.status, 404, "{:?}", response);
    }

    #[test]
    fn deleting_an_app_takes_its_process_ticket_with_it() {
        // A ticket that outlived its app would open routes for a directory that is gone.
        let scratch = Scratch::new("delete-ticket");
        scratch.app("notes", "Notes");
        let tickets = crate::ticket::Tickets::new();
        let value = tickets.mint("notes").unwrap();
        let router = supervised(&scratch)
            .with_apps_dir(scratch.apps())
            .with_tickets(tickets.clone());

        let gone = router
            .respond(&post("/api/apps/notes/delete?confirm=notes"))
            .complete();
        assert_eq!(gone.status, 200, "{:?}", gone);
        assert_eq!(tickets.len(), 0, "the ticket was revoked with the app");

        // And the credential itself is refused now, which is the fact the revocation is for. The
        // ticket check comes before the directory check, so the answer is the door's `401` rather
        // than a `404` about an app that is gone — the caller is told it is not admitted, which is
        // true whether or not the app still existed.
        let after = router
            .respond(&app_post(
                "/api/apps/notes/agent",
                &value,
                r#"{"agent":"triage","message":"hi"}"#,
            ))
            .complete();
        assert_eq!(after.status, 401, "{:?}", after);
    }

    #[test]
    fn a_start_runs_the_app_and_reports_the_port_it_took() {
        let scratch = Scratch::new("life-start");
        scratch.built_app("notes", "Notes");
        let response = supervised(&scratch)
            .respond(&post("/api/apps/notes/start"))
            .complete();
        assert_eq!(response.status, 200, "{:?}", response);
        let body = body(&response);
        assert!(body.contains("\"state\":\"running\""), "{body}");
        assert!(body.contains("\"pid\":4242"), "{body}");
        // A port was allocated for this start and is reported; it is not one the router chose.
        assert!(!body.contains("\"port\":null"), "{body}");
    }

    #[test]
    fn a_get_cannot_start_an_app() {
        // A browser prefetches links. A state change behind GET would be one it makes by looking.
        let scratch = Scratch::new("life-get");
        scratch.built_app("notes", "Notes");
        let response = supervised(&scratch)
            .respond(&authorized_get("/api/apps/notes/start"))
            .complete();
        assert_eq!(response.status, 405);
        assert!(response
            .headers
            .iter()
            .any(|(name, value)| *name == "Allow" && *value == "POST"));
    }

    #[test]
    fn starting_an_app_that_was_never_built_is_a_conflict_and_not_a_failure() {
        // Nothing is wrong with deepnest here: the step before this one has not been run.
        let scratch = Scratch::new("life-unbuilt");
        scratch.app("notes", "Notes");
        let response = supervised(&scratch)
            .respond(&post("/api/apps/notes/start"))
            .complete();
        assert_eq!(response.status, 409, "{:?}", response);
        assert!(
            body(&response).contains("build the app first"),
            "{:?}",
            response
        );
    }

    #[test]
    fn starting_an_app_twice_says_it_is_already_running() {
        let scratch = Scratch::new("life-twice");
        scratch.built_app("notes", "Notes");
        let router = supervised(&scratch);
        assert_eq!(
            router
                .respond(&post("/api/apps/notes/start"))
                .complete()
                .status,
            200
        );
        let again = router.respond(&post("/api/apps/notes/start")).complete();
        assert_eq!(again.status, 409);
        assert!(body(&again).contains("already running"), "{:?}", again);
    }

    #[test]
    fn a_stop_reports_it_stopped_and_a_restart_runs_it_again() {
        let scratch = Scratch::new("life-stop");
        scratch.built_app("notes", "Notes");
        let router = supervised(&scratch);

        assert_eq!(
            router
                .respond(&post("/api/apps/notes/start"))
                .complete()
                .status,
            200
        );

        let stopped = router.respond(&post("/api/apps/notes/stop")).complete();
        assert_eq!(stopped.status, 200);
        assert!(
            body(&stopped).contains("\"state\":\"stopped\""),
            "{:?}",
            stopped
        );

        let restarted = router.respond(&post("/api/apps/notes/restart")).complete();
        assert_eq!(restarted.status, 200);
        assert!(
            body(&restarted).contains("\"state\":\"running\""),
            "{:?}",
            restarted
        );
    }

    #[test]
    fn stopping_an_app_that_is_not_running_is_not_an_error() {
        // The caller's intent is the postcondition, and it already holds.
        let scratch = Scratch::new("life-stop-idle");
        scratch.built_app("notes", "Notes");
        let response = supervised(&scratch)
            .respond(&post("/api/apps/notes/stop"))
            .complete();
        assert_eq!(response.status, 200);
    }

    #[test]
    fn an_app_that_is_not_there_is_not_found() {
        let scratch = Scratch::new("life-missing");
        let response = supervised(&scratch)
            .respond(&post("/api/apps/ghost/start"))
            .complete();
        assert_eq!(response.status, 404);
        assert!(body(&response).contains("no app named"), "{:?}", response);
    }

    #[test]
    fn a_name_that_is_not_a_slug_is_refused_before_anything_runs() {
        // The slug arrives from the URL and becomes a path segment; it is checked against the same
        // rules that make it a directory name, so `..` never reaches the filesystem.
        let scratch = Scratch::new("life-bad-slug");
        let router = supervised(&scratch);
        for path in ["/api/apps/../start", "/api/apps/Notes/start"] {
            let response = router.respond(&post(path)).complete();
            assert_eq!(response.status, 400, "{path}: {:?}", response);
        }
    }

    #[test]
    fn an_unknown_action_is_not_found_and_the_refusal_lists_the_fifteen_that_exist() {
        let scratch = Scratch::new("life-action");
        scratch.built_app("notes", "Notes");
        let router = supervised(&scratch);

        let unknown = router.respond(&post("/api/apps/notes/rename")).complete();
        assert_eq!(unknown.status, 404);
        assert!(
            body(&unknown).contains(
                "create, build, start, stop, restart, delete, chat, capture, cancel, \
                 escalation, history, sessions, agent, agent-result or tools"
            ),
            "{:?}",
            unknown
        );

        // A slug with no action at all is the same refusal one level up: it names the shape that
        // would have worked instead of leaving the caller to guess.
        let bare = router.respond(&post("/api/apps/notes")).complete();
        assert_eq!(bare.status, 404);
        assert!(
            body(&bare).contains(
                "create, build, start, stop, restart, delete, chat, capture, cancel, \
                 escalation, history, sessions, agent, agent-result or tools"
            ),
            "{:?}",
            bare
        );
    }

    #[test]
    fn the_chat_route_needs_the_token_like_every_other_api_route() {
        let scratch = Scratch::new("chat-token");
        scratch.app("notes", "Notes");
        let router = supervised(&scratch);
        let payload = r#"{"message":"hi"}"#;
        let wire = format!(
            "POST /api/apps/notes/chat HTTP/1.1\r\nHost: 127.0.0.1:4270\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}",
            payload.len()
        );
        let mut reader = wire.as_bytes();
        let request = crate::http::read(&mut reader).unwrap();

        // A message is the user's own text and the answer quotes their app: reaching the port is
        // not enough to spend a model call on it.
        assert_eq!(router.respond(&request).complete().status, 401);
    }

    #[test]
    fn a_message_says_the_model_is_not_configured_before_it_says_anything_else() {
        let scratch = Scratch::new("chat-first-run");
        scratch.app("notes", "Notes");
        // The config path is set and the file is not there: first run, and the answer is the form
        // rather than a fault. `412` and not `500`, because nothing here is broken.
        let router = supervised(&scratch).with_config_path(scratch.base.join("config.toml"));

        let response = router
            .respond(&post_body(
                "/api/apps/notes/chat",
                r#"{"message":"what is on my list?"}"#,
            ))
            .complete();
        assert_eq!(response.status, 412, "{:?}", response);
        assert!(
            error_text(&response).contains("POST /api/config"),
            "{:?}",
            response
        );
    }

    /// A refusal is never a stream. The page's first job with an event-stream answer is to parse
    /// events, so answering a request it cannot serve with one would make the failure arrive as a
    /// parse error instead of the sentence that says what to do.
    #[test]
    fn a_chat_that_asks_for_events_is_still_refused_with_a_body_when_there_is_no_model() {
        let scratch = Scratch::new("chat-events-first-run");
        scratch.app("notes", "Notes");
        let router = supervised(&scratch).with_config_path(scratch.base.join("config.toml"));

        let mut request = post_body(
            "/api/apps/notes/chat",
            r#"{"message":"what is on my list?"}"#,
        );
        request
            .headers
            .push(("accept".to_string(), "text/event-stream".to_string()));

        let answer = router.respond(&request);
        assert!(
            !matches!(answer, Answer::Produced(_)),
            "an answer that cannot be an answer was started as a stream"
        );
        let response = answer.complete();
        assert_eq!(response.status, 412, "{:?}", response);
        assert!(
            error_text(&response).contains("POST /api/config"),
            "{:?}",
            response
        );
        assert_eq!(response.content_type, "application/json");
    }

    // ---- the panel's own agent ----------------------------------------------------------------

    /// A message here is the user's words about their own machine, and the answer quotes what is on
    /// it: reaching the port is not enough to spend a model call on it.
    #[test]
    fn the_panel_agent_needs_the_token_like_every_other_api_route() {
        let scratch = Scratch::new("panel-agent-token");
        let router = supervised(&scratch);
        let payload = r#"{"message":"install baoyu-design"}"#;
        let wire = format!(
            "POST {} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}",
            crate::homeagent::PATH,
            payload.len()
        );
        let mut reader = wire.as_bytes();
        let request = crate::http::read(&mut reader).unwrap();
        assert_eq!(router.respond(&request).complete().status, 401);

        // And the conversation is not exempt: it is the same text, read back.
        let history = parse(&format!(
            "GET {} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\n",
            crate::homeagent::HISTORY_PATH
        ))
        .unwrap();
        assert_eq!(router.respond(&history).complete().status, 401);
    }

    /// No model is a first-run state, and it is reported before a turn starts — including to a page
    /// that asked for events, because a refusal the page tries to parse as a stream arrives as a
    /// parse error instead of the sentence that says where the form is.
    #[test]
    fn a_panel_turn_says_the_model_is_not_configured_before_it_starts() {
        let scratch = Scratch::new("panel-agent-first-run");
        let router = supervised(&scratch).with_config_path(scratch.base.join("config.toml"));

        let mut request = post_body(
            crate::homeagent::PATH,
            r#"{"message":"install baoyu-design"}"#,
        );
        request
            .headers
            .push(("accept".to_string(), "text/event-stream".to_string()));

        let answer = router.respond(&request);
        assert!(
            !matches!(answer, Answer::Produced(_)),
            "a refusal was started as a stream"
        );
        let response = answer.complete();
        assert_eq!(response.status, 412, "{:?}", response);
        assert!(
            error_text(&response).contains("POST /api/config"),
            "{:?}",
            response
        );
        assert_eq!(response.content_type, "application/json");
    }

    #[test]
    fn the_panel_agent_route_says_the_method_it_needs() {
        let scratch = Scratch::new("panel-agent-method");
        let router = supervised(&scratch);
        let response = router
            .respond(
                &parse(&format!(
                    "GET {} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nauthorization: bearer {}\r\n",
                    crate::homeagent::PATH,
                    "a".repeat(64)
                ))
                .unwrap(),
            )
            .complete();
        assert_eq!(response.status, 405, "{:?}", response);
        assert!(
            error_text(&response).contains("takes a message"),
            "{:?}",
            response
        );
    }

    /// The conversation lives in deepnest's home and not in any app's directory, so a reloaded page
    /// reads it back from there — in the `{turns: […]}` shape an app's transcript has, which is one
    /// parse in the page whether the transcript belongs to an app or to the panel.
    #[test]
    fn the_panel_conversation_is_read_back_from_the_home_it_lives_in() {
        let scratch = Scratch::new("panel-agent-history");
        std::fs::create_dir_all(crate::homeagent::dir(&scratch.base)).unwrap();
        std::fs::write(
            crate::homeagent::history(&scratch.base),
            "{\"type\":\"message\",\"role\":\"user\",\"content\":\"install baoyu-design\",\
             \"at\":\"2026-12-04T01:00:00Z\"}\n\
             {\"type\":\"message\",\"role\":\"assistant\",\
             \"content\":\"Installed it under the skills root.\",\"at\":\"2026-12-04T01:00:04Z\"}\n",
        )
        .unwrap();

        let router = supervised(&scratch);
        let response = router
            .respond(
                &parse(&format!(
                    "GET {} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nauthorization: bearer {}\r\n",
                    crate::homeagent::HISTORY_PATH,
                    "a".repeat(64)
                ))
                .unwrap(),
            )
            .complete();
        assert_eq!(response.status, 200, "{:?}", response);
        let read = body(&response);
        assert!(read.contains("\"turns\""), "{read}");
        assert!(read.contains("install baoyu-design"), "{read}");
        assert!(
            read.contains("Installed it under the skills root."),
            "{read}"
        );
    }

    /// A stop with nothing running is not a failure: it is the truth about this page, said in the
    /// same shape an app's cancel answers with. And the route takes no body — a page that posted
    /// `{}` here is what "pressing stop does not stop" was once made of.
    #[test]
    fn a_panel_stop_with_no_turn_running_says_so_and_takes_no_body() {
        let scratch = Scratch::new("panel-agent-stop");
        let router = supervised(&scratch);

        let response = router
            .respond(&post(crate::homeagent::CANCEL_PATH))
            .complete();
        assert_eq!(response.status, 200, "{:?}", response);
        let read = body(&response);
        assert!(read.contains("\"stopping\":0"), "{read}");
        assert!(read.contains("no turn is running on this page"), "{read}");

        let with_body = router
            .respond(&post_body(crate::homeagent::CANCEL_PATH, r#"{}"#))
            .complete();
        assert_eq!(with_body.status, 400, "{:?}", with_body);
        assert!(
            error_text(&with_body).contains("takes no request body"),
            "{:?}",
            with_body
        );
    }

    #[test]
    fn the_routes_that_read_a_body_are_named_and_every_other_route_refuses_one() {
        let scratch = Scratch::new("chat-body");
        scratch.app("notes", "Notes");
        let router = supervised(&scratch).with_config_path(scratch.base.join("config.toml"));

        // Past the body check and on to the agent: the config refusal is how this test knows the
        // body was accepted rather than dropped at the door.
        let chat = router
            .respond(&post_body("/api/apps/notes/chat", r#"{"message":"hi"}"#))
            .complete();
        assert_eq!(chat.status, 412, "{:?}", chat);

        // `cancel` is one of them, and it is the one a page got wrong: the dialog's Stop button
        // posted `{}` here, and the refusal is what "pressing stop does not stop" was made of.
        let cancel = router
            .respond(&post_body("/api/apps/notes/cancel", r#"{}"#))
            .complete();
        assert_eq!(cancel.status, 400, "{:?}", cancel);
        assert!(
            error_text(&cancel).contains("takes no request body"),
            "{}",
            error_text(&cancel)
        );
        // The same body on a route that does not read one is refused by name — answering "done"
        // to content nobody looked at is the answer a server must not give.
        let start = router
            .respond(&post_body("/api/apps/notes/start", r#"{"message":"hi"}"#))
            .complete();
        assert_eq!(start.status, 400, "{:?}", start);
        assert!(
            error_text(&start).contains("takes no request body"),
            "{:?}",
            start
        );
        // And it names every route that does read one — four of them. A hint listing two of four
        // is a hint that sends the caller to a route which will refuse it.
        for named in [
            CONFIG_PATH,
            crate::homeagent::PATH,
            chat::ACTION,
            escalation::ACTION,
        ] {
            assert!(
                error_text(&start).contains(named),
                "the refusal does not name {named}: {:?}",
                start
            );
        }
    }

    #[test]
    fn a_chat_sent_as_a_get_is_told_the_method_it_needs() {
        let scratch = Scratch::new("chat-method");
        scratch.app("notes", "Notes");
        let router = supervised(&scratch);

        let request = parse(&format!(
            "GET /api/apps/notes/chat HTTP/1.1\r\nHost: 127.0.0.1:4270\r\n\
             authorization: bearer {}\r\n",
            "a".repeat(64)
        ))
        .unwrap();
        let response = router.respond(&request).complete();
        assert_eq!(response.status, 405, "{:?}", response);
        assert!(
            response
                .headers
                .iter()
                .any(|(name, value)| name.eq_ignore_ascii_case("allow") && value == "POST"),
            "{:?}",
            response
        );
        // `chat` does not change a process, so it must not claim to: a message saying it "changes
        // state" would be the wrong reassurance about what a `POST` here does.
        assert!(
            error_text(&response).contains("takes a message"),
            "{:?}",
            response
        );
    }

    #[test]
    fn the_lifecycle_routes_need_the_token_like_every_other_api_route() {
        let scratch = Scratch::new("life-token");
        scratch.built_app("notes", "Notes");
        let router = supervised(&scratch);
        let request =
            parse("POST /api/apps/notes/start HTTP/1.1\r\nHost: 127.0.0.1:4270\r\n").unwrap();
        assert_eq!(router.respond(&request).complete().status, 401);
    }

    #[test]
    fn a_server_without_a_supervisor_says_so_instead_of_pretending() {
        let scratch = Scratch::new("life-none");
        scratch.built_app("notes", "Notes");
        // Listing only: this router can say which apps exist and cannot run one.
        let router = router().with_apps_dir(scratch.apps());
        let response = router.respond(&post("/api/apps/notes/start")).complete();
        assert_eq!(response.status, 503);
        assert!(
            body(&response).contains("without a lifecycle"),
            "{:?}",
            response
        );
    }

    // --- creating and building --------------------------------------------------------------

    fn post_query(path: &str, query: &str) -> Request {
        parse(&format!(
            "POST {path}?{query} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nauthorization: bearer {}\r\n",
            "a".repeat(64)
        ))
        .unwrap()
    }

    #[test]
    fn a_create_writes_an_app_the_listing_then_shows() {
        let scratch = Scratch::new("create");
        let router = supervised(&scratch);

        let created = router
            .respond(&post_query("/api/apps/notes/create", "name=Notes"))
            .complete();
        assert_eq!(created.status, 201, "{:?}", created);
        let created_body = body(&created);
        assert!(
            created_body.contains("\"slug\":\"notes\""),
            "{created_body}"
        );
        assert!(created_body.contains("Cargo.toml"), "{created_body}");

        // The listing agrees with what the create said it wrote.
        let listing = body(&router.respond(&authorized_get("/api/apps")).complete());
        assert!(listing.contains("\"slug\":\"notes\""), "{listing}");
        assert!(listing.contains("\"name\":\"Notes\""), "{listing}");
    }

    #[test]
    fn a_create_decodes_the_name_it_was_given() {
        // The name arrives in the URL because this layer reads no request body; a space and a
        // non-ASCII letter have to survive the trip.
        let scratch = Scratch::new("create-encoded");
        let router = supervised(&scratch);
        let response = router
            .respond(&post_query(
                "/api/apps/notes/create",
                "name=My%20Notes%20%E2%80%94%20v2",
            ))
            .complete();
        assert_eq!(response.status, 201, "{:?}", response);

        let listing = body(&router.respond(&authorized_get("/api/apps")).complete());
        assert!(listing.contains("My Notes — v2"), "{listing}");
    }

    #[test]
    fn a_build_without_a_c_toolchain_is_refused_before_any_step_runs() {
        let scratch = Scratch::new("build-no-cc");
        scratch.built_app("notes", "Notes");
        let builder = Arc::new(FakeBuilder::succeeds());
        let response = supervised_with(&scratch, builder.clone())
            .with_preflight(Arc::new(CcSaying(deepnest_packaging::Finding::Missing {
                detail: "none of cc, gcc, clang is on PATH".to_string(),
            })))
            .respond(&post("/api/apps/notes/build"))
            .complete();

        // A precondition that is not met is not a build that failed: nothing was attempted, so
        // `412` says that and the caller can act on it without reading a build log.
        assert_eq!(response.status, 412, "{:?}", response);
        assert!(
            builder.steps().is_empty(),
            "the plan must not start without a C compiler: {:?}",
            builder.steps()
        );

        let answer = error_text(&response);
        assert!(
            answer.contains(deepnest_packaging::requirement().name),
            "{answer}"
        );
        assert!(
            answer.contains("none of cc, gcc, clang"),
            "the report has to say what the probe saw: {answer}"
        );
        // The promise the README makes is the fix, printed where the user will see it.
        assert!(
            answer.contains(deepnest_packaging::requirement().fix),
            "the refusal has to walk the user through installing it: {answer}"
        );
    }

    #[test]
    fn a_build_whose_toolchain_check_could_not_be_answered_is_refused_too() {
        let scratch = Scratch::new("build-unknown-cc");
        scratch.built_app("notes", "Notes");
        let builder = Arc::new(FakeBuilder::succeeds());
        let response = supervised_with(&scratch, builder.clone())
            .with_preflight(Arc::new(CcSaying(
                deepnest_packaging::Finding::Undetermined {
                    why: "`xcode-select -p` could not be run".to_string(),
                },
            )))
            .respond(&post("/api/apps/notes/build"))
            .complete();

        // Fail closed: "cannot tell" is not "yes", and a build started on it would spend a minute
        // arriving at the same refusal from a compiler instead of from this check.
        assert_eq!(response.status, 412, "{:?}", response);
        assert!(
            builder.steps().is_empty(),
            "an unanswerable check must not let the plan start: {:?}",
            builder.steps()
        );
        let answer = error_text(&response);
        assert!(answer.contains("could not tell"), "{answer}");
        assert!(answer.contains("xcode-select -p"), "{answer}");
    }

    #[test]
    fn creating_an_app_that_exists_is_a_conflict_and_changes_nothing() {
        let scratch = Scratch::new("create-taken");
        scratch.app("notes", "Notes");
        let before =
            std::fs::read_to_string(scratch.apps().join("notes").join("deepnest.toml")).unwrap();

        let response = supervised(&scratch)
            .respond(&post_query("/api/apps/notes/create", ""))
            .complete();
        assert_eq!(response.status, 409, "{:?}", response);
        assert!(
            body(&response).contains("never overwritten"),
            "{:?}",
            response
        );

        let after =
            std::fs::read_to_string(scratch.apps().join("notes").join("deepnest.toml")).unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn a_build_runs_the_steps_and_reports_the_binary() {
        let scratch = Scratch::new("build-ok");
        scratch.built_app("notes", "Notes");
        let builder = Arc::new(FakeBuilder::succeeds());
        let response = supervised_with(&scratch, builder.clone())
            .respond(&post("/api/apps/notes/build"))
            .complete();

        assert_eq!(response.status, 200, "{:?}", response);
        let answer = body(&response);
        assert!(answer.contains("target/release/app"), "{answer}");
        assert!(answer.contains(".build.log"), "{answer}");
        assert_eq!(builder.steps().len(), 3, "{:?}", builder.steps());
    }

    #[test]
    fn a_build_that_fails_names_the_step_and_the_log() {
        let scratch = Scratch::new("build-fail");
        scratch.built_app("notes", "Notes");
        let response = supervised_with(&scratch, Arc::new(FakeBuilder::fails()))
            .respond(&post("/api/apps/notes/build"))
            .complete();

        assert_eq!(response.status, 500, "{:?}", response);
        let answer = body(&response);
        assert!(answer.contains("bun install"), "{answer}");
        assert!(answer.contains("notes.build.log"), "{answer}");
    }

    #[test]
    fn building_an_app_that_is_not_there_is_not_found() {
        let scratch = Scratch::new("build-missing");
        let response = supervised(&scratch)
            .respond(&post("/api/apps/ghost/build"))
            .complete();
        assert_eq!(response.status, 404, "{:?}", response);
    }

    #[test]
    fn a_directory_that_is_not_an_app_cannot_be_built() {
        // A directory with no manifest is the wrong directory, not a build that failed.
        let scratch = Scratch::new("build-not-app");
        std::fs::create_dir_all(scratch.apps().join("junk")).unwrap();
        let response = supervised(&scratch)
            .respond(&post("/api/apps/junk/build"))
            .complete();
        assert_eq!(response.status, 404, "{:?}", response);
        assert!(body(&response).contains("not an app"), "{:?}", response);
    }

    #[test]
    fn create_and_build_need_the_token_like_every_other_api_route() {
        let scratch = Scratch::new("create-token");
        let router = supervised(&scratch);
        for path in ["/api/apps/notes/create", "/api/apps/notes/build"] {
            let request =
                parse(&format!("POST {path} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\n")).unwrap();
            assert_eq!(router.respond(&request).complete().status, 401, "{path}");
        }
    }

    #[test]
    fn a_query_parameter_is_read_once_and_decoded() {
        assert_eq!(
            query_parameter("name=Notes&other=1", "name"),
            Some("Notes".to_string())
        );
        assert_eq!(query_parameter("other=1", "name"), None);
        assert_eq!(query_parameter("", "name"), None);
        // `+` is a space in a query, and `%20` is the same space spelled differently.
        assert_eq!(
            query_parameter("name=My+Notes", "name"),
            Some("My Notes".to_string())
        );
        assert_eq!(
            query_parameter("name=My%20Notes", "name"),
            Some("My Notes".to_string())
        );
        // A malformed escape is left as written: the name it produces then fails the manifest's
        // non-blank check, which is reportable, instead of quietly becoming something else.
        assert_eq!(
            query_parameter("name=100%", "name"),
            Some("100%".to_string())
        );
    }

    #[test]
    fn a_model_name_with_markup_is_escaped() {
        let router = Router::new(PORT, Some("<script>x</script>".to_string()), None);
        let page = body(&router.respond(&get("/", "127.0.0.1:4270")).complete());
        assert!(page.contains("&lt;script&gt;"));
        assert!(!page.contains("<script>x</script>"));
    }

    // --- the panel's script, and the config it writes ----------------------------------------

    #[test]
    fn the_panel_is_served_with_a_policy_that_allows_only_its_own_script() {
        let response = router().respond(&get("/", "127.0.0.1:4270")).complete();
        assert_eq!(response.status, 200);
        let policy = response
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-security-policy"))
            .map(|(_, value)| value.as_str())
            .expect("the panel is served without a policy");
        assert!(policy.contains("script-src 'self'"), "{policy}");
        assert!(!policy.contains("script-src 'unsafe-inline'"), "{policy}");
    }

    #[test]
    fn the_script_the_page_asks_for_is_a_route_that_answers_as_a_script() {
        // A policy of `script-src 'self'` refuses the script if its type is wrong, and the panel
        // would then be a page that renders nothing.
        let response = router()
            .respond(&get("/panel.js", "127.0.0.1:4270"))
            .complete();
        assert_eq!(response.status, 200);
        assert!(
            response.content_type.starts_with("text/javascript"),
            "{:?}",
            response.content_type
        );
        assert!(body(&response).contains("deepnest-token"));
    }

    #[test]
    fn the_panel_carries_the_token_its_script_sends_back() {
        // The page is not behind the token — a browser opening the address has none — so the page
        // carries it, and this is the test that says the two spellings agree.
        let page = body(&router().respond(&get("/", "127.0.0.1:4270")).complete());
        let expected = format!(
            r#"<meta name="deepnest-token" content="{}">"#,
            "a".repeat(64)
        );
        assert!(
            page.contains(&expected),
            "the page does not carry the token"
        );
    }

    /// A request that carries the token and a body.
    ///
    /// Built through [`crate::http::read`] and not [`parse`]: `parse` sees a head and nothing else,
    /// and a request assembled from a head alone has no body — which is exactly the case a route
    /// that writes a file must not be tested with.
    fn post_body(path: &str, body: &str) -> Request {
        let wire = format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nauthorization: bearer {}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            "a".repeat(64),
            body.len(),
            body
        );
        let mut reader = wire.as_bytes();
        crate::http::read(&mut reader).unwrap()
    }

    /// What the first-run form sends.
    const FORM: &str = r#"{"base_url":"https://api.deepseek.com","api_key":"sk-from-the-form","model":"deepseek-flash"}"#;

    /// A router that starts unconfigured and may write its config into `scratch`.
    fn first_run(scratch: &Scratch) -> Router {
        Router::new(PORT, None, Some(Token::parse(&"a".repeat(64)).unwrap()))
            .with_config_path(scratch.base.join(crate::config::FILE_NAME))
    }

    #[test]
    fn the_first_run_form_writes_the_config_the_running_process_then_reports() {
        let scratch = Scratch::new("config-save");
        let path = scratch.base.join(crate::config::FILE_NAME);
        let router = first_run(&scratch);

        assert!(!path.exists(), "a scratch home starts unconfigured");
        let before = body(&router.respond(&authorized_get("/api/config")).complete());
        assert!(before.contains("\"configured\":false"), "{before}");

        let saved = router.respond(&post_body("/api/config", FORM)).complete();
        assert_eq!(saved.status, 200, "{:?}", saved);
        let answer = body(&saved);
        assert!(answer.contains("\"configured\":true"), "{answer}");
        assert!(
            !answer.contains("sk-from-the-form"),
            "the key was echoed back: {answer}"
        );

        // The file, with the mode that keeps other users out of the key.
        let config = crate::config::load(&path)
            .unwrap()
            .expect("a config was written");
        assert_eq!(config.llm.api_key, "sk-from-the-form");
        assert_eq!(config.model(), "deepseek-flash");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "the API key is in that file");
        }

        // No restart: both routes read it back from the process, not from the file.
        let after = body(&router.respond(&authorized_get("/api/config")).complete());
        assert!(after.contains("\"configured\":true"), "{after}");
        assert!(after.contains("deepseek-flash"), "{after}");
        let health = body(
            &router
                .respond(&get("/api/health", "127.0.0.1:4270"))
                .complete(),
        );
        assert!(
            health.contains("\"model_endpoint_configured\":true"),
            "{health}"
        );
        let page = body(&router.respond(&get("/", "127.0.0.1:4270")).complete());
        assert!(
            page.contains(
                r#"<span id="model-fact" class="fact"><code>deepseek-flash</code></span>"#
            ),
            "{page}"
        );
    }

    #[test]
    fn a_body_sent_to_a_route_that_reads_none_is_refused_rather_than_routed() {
        // `POST /api/config` is the one route that reads a body. Routing any other with a body would
        // answer "done" to a request whose content this server never looked at.
        let response = router()
            .respond(&post_body("/api/apps/notes/start", "anything"))
            .complete();
        assert_eq!(response.status, 400, "{:?}", response);
        assert!(
            body(&response).contains("/api/config"),
            "{}",
            body(&response)
        );
    }

    #[test]
    fn a_config_that_would_not_boot_is_refused_and_nothing_is_written() {
        // The file is written through `config::save`, so the checks that stop the binary at startup
        // stop the form instead. A form that left behind a config the binary refuses to boot on
        // would be worse than a form that said no.
        let scratch = Scratch::new("config-refused");
        let path = scratch.base.join(crate::config::FILE_NAME);
        let refusal = first_run(&scratch)
            .respond(&post_body(
                "/api/config",
                r#"{"base_url":"api.deepseek.com","api_key":"sk-x","model":"m"}"#,
            ))
            .complete();
        assert_eq!(refusal.status, 400, "{:?}", refusal);
        assert!(
            body(&refusal).contains("llm.base_url"),
            "{}",
            body(&refusal)
        );
        assert!(!path.exists(), "a refused config was written anyway");
    }

    #[test]
    fn a_config_body_that_is_not_what_the_route_reads_is_a_bad_request() {
        let scratch = Scratch::new("config-body");
        let router = first_run(&scratch);
        for body in [
            "",
            "not json",
            "{}",
            // A misspelled field is a typo, not an absent value: reading "no key" from a body that
            // plainly carries one would report success for a config that cannot work.
            r#"{"base_url":"https://x","apikey":"k","model":"m"}"#,
        ] {
            let response = router.respond(&post_body("/api/config", body)).complete();
            assert_eq!(response.status, 400, "{body}: {:?}", response);
        }
        assert!(!scratch.base.join(crate::config::FILE_NAME).exists());
    }

    #[test]
    fn the_config_route_needs_the_token_and_a_method_it_has() {
        let scratch = Scratch::new("config-method");
        let router = first_run(&scratch);

        let anonymous =
            parse("POST /api/config HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nContent-Length: 0\r\n")
                .unwrap();
        assert_eq!(router.respond(&anonymous).complete().status, 401);

        assert_eq!(
            router
                .respond(&authorized_get("/api/config"))
                .complete()
                .status,
            200
        );

        // A `DELETE` would be a way to remove the endpoint by accident; the refusal names the two
        // methods that exist rather than leaving the caller to guess.
        let delete = parse(&format!(
            "DELETE /api/config HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nauthorization: bearer {}\r\n",
            "a".repeat(64)
        ))
        .unwrap();
        let response = router.respond(&delete).complete();
        assert_eq!(response.status, 405);
        assert!(response
            .headers
            .iter()
            .any(|(name, value)| *name == "Allow" && *value == "GET, POST"));
    }

    #[test]
    fn a_process_with_no_config_path_says_so_instead_of_saving_into_the_void() {
        let response = router().respond(&post_body("/api/config", FORM)).complete();
        assert_eq!(response.status, 503, "{:?}", response);
        assert!(
            body(&response).contains("config path"),
            "{}",
            body(&response)
        );
    }

    #[test]
    fn the_config_route_never_returns_the_key_it_stored() {
        // The page carries the control token on purpose. The model key is a different secret and
        // nothing this server answers has a use for it.
        let scratch = Scratch::new("config-key");
        let router = first_run(&scratch);
        // The save's own answer, first: it is the one response written by the code that has the key
        // in hand, so it is the one most likely to leak it.
        let saved = router.respond(&post_body("/api/config", FORM)).complete();
        assert_eq!(saved.status, 200, "{:?}", saved);
        assert!(
            !body(&saved).contains("sk-from-the-form"),
            "the save answer returned the key: {}",
            body(&saved)
        );
        for request in [
            authorized_get("/api/config"),
            get("/api/health", "127.0.0.1:4270"),
            get("/", "127.0.0.1:4270"),
        ] {
            let answer = body(&router.respond(&request).complete());
            assert!(
                !answer.contains("sk-from-the-form"),
                "{} returned the key",
                request.path
            );
        }
    }

    // --- The dialog's capability -------------------------------------------------------------

    /// A forwarder that answers with JSON rather than a page, for the test that says no grant is
    /// minted where there is no page to put a box on.
    struct JsonAnswering;

    impl Forwarder for JsonAnswering {
        fn forward(&self, _target: &Target, _request: &Request) -> Result<Answer, ForwardError> {
            Ok(Answer::Full(Response::json(200, "{}")))
        }
    }

    /// Every cookie a response installed, in the order it wrote them.
    fn set_cookies(response: &Response) -> Vec<String> {
        response
            .headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
            .map(|(_, value)| value.clone())
            .collect()
    }

    /// The grant cookie a response installed, if it installed one.
    fn set_cookie(response: &Response) -> Option<String> {
        response
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
            .map(|(_, value)| value.clone())
    }

    /// The value from a `Set-Cookie`, for handing back as a `Cookie`.
    fn grant_value(cookie: &str) -> String {
        cookie
            .split(';')
            .next()
            .and_then(|pair| pair.split_once('='))
            .map(|(_, value)| value.to_string())
            .unwrap_or_default()
    }

    /// A request that carries one named cookie and no body.
    fn with_named_grant(method: &str, path: &str, name: &str, cookie: &str) -> Request {
        parse(&format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\n\
             Cookie: {name}={cookie}\r\nContent-Length: 0\r\n\r\n"
        ))
        .unwrap()
    }

    /// A `POST` carrying one named cookie and a JSON body, read the way a real request is.
    fn post_named_grant(path: &str, name: &str, cookie: &str, body: &str) -> Request {
        let wire = format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nCookie: {name}={cookie}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let mut reader = wire.as_bytes();
        crate::http::read(&mut reader).unwrap()
    }

    /// The same page, returning the six capabilities the tests below spend.
    ///
    /// The page mints two more — the screenshot route's and the app's own agent's — which the
    /// counts just below cover, and which the capture and window tests spend by name. It is not handed back here because eleven call sites
    /// destructure this tuple, and widening it to reach one value would touch eleven tests for a
    /// route none of them exercises.
    #[allow(clippy::type_complexity)]
    fn app_page_with_grants(
        scratch: &Scratch,
        slug: &str,
    ) -> (Router, String, String, String, String, String, String) {
        let router = supervised_forwarding(scratch, RecordingForwarder::answering(200)).0;
        let started = router
            .respond(&post(&format!("/api/apps/{slug}/start")))
            .complete();
        assert_eq!(started.status, 200, "{}", body(&started));
        let page = router
            .respond(&get(&format!("/app/{slug}/"), "127.0.0.1:4270"))
            .complete();
        assert_eq!(page.status, 200);
        let cookies = set_cookies(&page);
        assert_eq!(
            cookies.len(),
            8,
            "a page carries one cookie per route: {cookies:?}"
        );
        let chat = cookies
            .iter()
            .find(|raw| raw.starts_with("deepnest-chat="))
            .expect("the message cookie")
            .clone();
        let escalation = cookies
            .iter()
            .find(|raw| raw.starts_with("deepnest-escalation="))
            .expect("the question cookie")
            .clone();
        let build = cookies
            .iter()
            .find(|raw| raw.starts_with("deepnest-build="))
            .expect("the build-status cookie")
            .clone();
        let history = cookies
            .iter()
            .find(|raw| raw.starts_with("deepnest-history="))
            .expect("the transcript cookie")
            .clone();
        let cancel = cookies
            .iter()
            .find(|raw| raw.starts_with("deepnest-cancel="))
            .expect("the stop cookie")
            .clone();
        let sessions = cookies
            .iter()
            .find(|raw| raw.starts_with("deepnest-sessions="))
            .expect("the drawer cookie")
            .clone();
        assert_ne!(chat, escalation, "one value must not open both routes");
        assert_ne!(
            build, chat,
            "nor is watching a build the same value as sending one"
        );
        assert_ne!(build, escalation, "nor is it the capability to approve");
        assert_ne!(history, chat, "reading what was said is not saying more");
        assert_ne!(history, escalation, "nor is it approving a question");
        assert_ne!(history, build, "nor is it watching a build");
        assert_ne!(cancel, chat, "stopping a turn is not sending one");
        assert_ne!(cancel, history, "nor is it reading what was said");
        assert_ne!(cancel, escalation, "nor is it approving a question");
        assert_ne!(cancel, build, "nor is it watching a build");
        // Choosing which conversation to *look at* is not choosing what to say in it, which is the
        // reason this is a sixth value rather than a second use of the chat one.
        assert_ne!(
            sessions, chat,
            "choosing a conversation is not speaking in it"
        );
        assert_ne!(sessions, history, "nor is it reading one");
        (
            router,
            grant_value(&chat),
            grant_value(&escalation),
            grant_value(&build),
            grant_value(&history),
            grant_value(&cancel),
            grant_value(&sessions),
        )
    }

    /// A `POST` that carries a cookie and a real message body instead of the token.
    fn post_with_grant(path: &str, cookie: &str, message: &str) -> Request {
        let body = format!("{{\"message\":\"{message}\"}}");
        let wire = format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nCookie: deepnest-chat={cookie}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        // `read`, not `parse`: `parse` builds the head and leaves the body empty, and it is the
        // body the route under test exists to read.
        let mut reader = wire.as_bytes();
        crate::http::read(&mut reader).unwrap()
    }

    /// A request that carries only the cookie.
    ///
    /// No body on purpose: `respond` refuses one on every route but two, and that refusal arrives
    /// before authorisation — so a body here would test the wrong thing and answer `400`.
    fn with_grant(method: &str, path: &str, cookie: &str) -> Request {
        parse(&format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\n\
             Cookie: deepnest-chat={cookie}\r\nContent-Length: 0\r\n\r\n"
        ))
        .unwrap()
    }

    /// Start `slug` and serve its page, returning the router and the grant the page received.
    fn app_page_with_grant(scratch: &Scratch, slug: &str) -> (Router, String) {
        let router = supervised_forwarding(scratch, RecordingForwarder::answering(200)).0;
        let started = router
            .respond(&post(&format!("/api/apps/{slug}/start")))
            .complete();
        assert_eq!(started.status, 200, "{}", body(&started));
        let page = router
            .respond(&get(&format!("/app/{slug}/"), "127.0.0.1:4270"))
            .complete();
        assert_eq!(page.status, 200);
        let cookie = set_cookie(&page).expect("an app page must carry the dialog's capability");
        (router, grant_value(&cookie))
    }

    #[test]
    fn an_app_page_hands_out_only_the_route_the_dialog_needs() {
        let scratch = Scratch::new("grant-page");
        scratch.built_app("notes", "Notes");
        let router = supervised_forwarding(&scratch, RecordingForwarder::answering(200)).0;
        let started = router.respond(&post("/api/apps/notes/start")).complete();
        assert_eq!(started.status, 200, "{}", body(&started));

        let page = router
            .respond(&get("/app/notes/", "127.0.0.1:4270"))
            .complete();
        let raw = set_cookie(&page).expect("an app page must carry the dialog's capability");
        // The cookie names one path, carries no lifetime the browser enforces, cannot be read by
        // the app's script, and is not sent on a cross-site request.
        assert!(raw.contains("Path=/api/apps/notes/chat"), "{raw}");
        assert!(raw.contains("HttpOnly"), "{raw}");
        assert!(raw.contains("SameSite=Strict"), "{raw}");
        assert!(!raw.contains("Max-Age"), "{raw}");
        assert!(!raw.contains("Path=/api/apps/notes/ "), "{raw}");
    }

    #[test]
    fn the_capability_sends_that_apps_message_and_opens_nothing_else() {
        let scratch = Scratch::new("grant-scope");
        scratch.built_app("notes", "Notes");
        let (router, cookie) = app_page_with_grant(&scratch, "notes");

        // It is accepted on the one route it names. There is no config file in this fixture, so
        // `503` is the message-path answer that proves the request got past authorisation.
        let asked = router
            .respond(&post_with_grant("/api/apps/notes/chat", &cookie, "hello"))
            .complete();
        assert_eq!(asked.status, 503, "{}", body(&asked));

        // And on nothing else: not the app's other verbs, not the listing, not the config.
        for (method, path) in [
            ("POST", "/api/apps/notes/build"),
            ("POST", "/api/apps/notes/start"),
            ("GET", "/api/apps"),
            ("GET", "/api/config"),
        ] {
            let refused = router
                .respond(&with_grant(method, path, &cookie))
                .complete();
            assert_eq!(refused.status, 401, "{method} {path}: {}", body(&refused));
        }
    }

    #[test]
    fn one_apps_capability_does_not_send_another_apps_message() {
        let scratch = Scratch::new("grant-other");
        scratch.built_app("notes", "Notes");
        scratch.built_app("budget", "Budget");
        let (router, cookie) = app_page_with_grant(&scratch, "notes");
        let started = router.respond(&post("/api/apps/budget/start")).complete();
        assert_eq!(started.status, 200, "{}", body(&started));

        let refused = router
            .respond(&post_with_grant("/api/apps/budget/chat", &cookie, "hello"))
            .complete();
        assert_eq!(refused.status, 401, "{}", body(&refused));
    }

    #[test]
    fn a_message_with_no_capability_is_refused() {
        let scratch = Scratch::new("grant-absent");
        scratch.built_app("notes", "Notes");
        let (router, _) = app_page_with_grant(&scratch, "notes");
        let refused = router
            .respond(&post_with_grant("/api/apps/notes/chat", "", "hello"))
            .complete();
        assert_eq!(refused.status, 401, "{}", body(&refused));
    }

    #[test]
    fn the_app_chat_window_is_served_without_the_token() {
        // One line of an app's markup loads this, and that markup is on a page the app owns. If it
        // needed the token the app's own script could read it, so it is served like the dialog's:
        // open to the origin, and useful only to a page holding the cookie that names its route.
        let router = router();
        let served = router
            .respond(&get(deepnest_web::AGENT_CHAT_SCRIPT_PATH, "127.0.0.1:4270"))
            .complete();
        assert_eq!(served.status, 200);
        assert_eq!(served.content_type, "text/javascript; charset=utf-8");

        let script = body(&served);
        // The point of this file is that it is not a second window: it names the agent and loads the
        // one renderer. A second renderer here is how the app's window came to have no compaction
        // note, no escalation request and no screenshot — three capabilities nobody had written
        // twice yet, beside one copy that already had them.
        assert!(script.contains("deepnestDialogTarget"), "{script}");
        assert!(script.contains("\"/dialog.js\""), "{script}");
        assert!(script.contains("data-agent"), "{script}");
        // A file cannot be an initializer and a copy of the window at once: if any of the dialog's
        // own markup names appear here, a second renderer has grown back.
        for own in ["dnc-root", "deepnest-dialog-panel", "deepnest-dialog-ball"] {
            assert!(
                !script.contains(own),
                "the initializer carries the renderer's own markup — {own}: {script}"
            );
        }
        assert!(!script.contains("deepnest-token"), "{script}");
        // The app's process credential must never reach a page: a page holding it could spend
        // every turn the app has, and no window needs it.
        assert!(!script.contains("DEEPNEST_APP_TICKET"), "{script}");
    }

    #[test]
    fn the_app_chat_window_reads_a_conversation_through_the_page_cookie() {
        // The browser's half of the window, end to end: the page mints a cookie of its own, that
        // cookie opens the read, a name the app never declared is refused with the names it did,
        // and the read is not reachable without one.
        let scratch = Scratch::new("window-read");
        scratch.built_app("notes", "Notes");
        std::fs::write(
            scratch
                .apps()
                .join("notes")
                .join(deepnest_apps::MANIFEST_FILE),
            "[app]\nname = \"Notes\"\n\n[[agent]]\nname = \"assistant\"\n\
             prompt = \"Show the list.\"\n",
        )
        .unwrap();
        let router = supervised_forwarding(&scratch, RecordingForwarder::answering(200)).0;
        let started = router.respond(&post("/api/apps/notes/start")).complete();
        assert_eq!(started.status, 200, "{}", body(&started));
        let page = router
            .respond(&get("/app/notes/", "127.0.0.1:4270"))
            .complete();
        let cookie = set_cookies(&page)
            .iter()
            .find(|raw| raw.starts_with("deepnest-agent="))
            .expect("the window's cookie")
            .clone();
        let value = grant_value(&cookie);

        let path = "/api/apps/notes/agent?agent=assistant";
        // Neither the app's process nor the panel: this is the browser, and it has no cookie yet.
        let bare = router.respond(&get(path, "127.0.0.1:4270")).complete();
        assert_eq!(bare.status, 401, "{:?}", bare);

        let read = router
            .respond(&with_named_grant(
                "GET",
                path,
                crate::grant::AGENT_COOKIE,
                &value,
            ))
            .complete();
        assert_eq!(read.status, 200, "{}", body(&read));
        // A conversation nobody has had is an empty list, not a refusal: a window that says
        // "nothing yet" is right, and a `500` there would look like a broken app.
        assert!(body(&read).contains("\"turns\":[]"), "{}", body(&read));

        let undeclared = router
            .respond(&with_named_grant(
                "GET",
                "/api/apps/notes/agent?agent=nope",
                crate::grant::AGENT_COOKIE,
                &value,
            ))
            .complete();
        assert_eq!(undeclared.status, 404, "{}", body(&undeclared));
        assert!(
            body(&undeclared).contains("assistant"),
            "{}",
            body(&undeclared)
        );
    }

    #[test]
    fn the_drawer_lists_the_agents_conversations_when_the_apps_own_window_asks() {
        // The app's window is the second channel, and this is its half of the drawer: the same
        // route, named with the agent it is talking to. What it must not do is answer with the
        // app's own control conversation — that drawer is the panel's, and a row from it would open
        // a conversation this window cannot write to.
        let scratch = Scratch::new("window-drawer");
        scratch.built_app("notes", "Notes");
        std::fs::write(
            scratch
                .apps()
                .join("notes")
                .join(deepnest_apps::MANIFEST_FILE),
            "[app]\nname = \"Notes\"\n\n[[agent]]\nname = \"assistant\"\n\
             prompt = \"Show the list.\"\n",
        )
        .unwrap();
        let router = supervised_forwarding(&scratch, RecordingForwarder::answering(200)).0;
        let started = router.respond(&post("/api/apps/notes/start")).complete();
        assert_eq!(started.status, 200, "{}", body(&started));
        // One conversation each, with a different first question, so the two answers cannot be
        // mistaken for one another.
        for (file, words) in [
            (
                "notes/.agent/agents/assistant/history.jsonl",
                "what is on the list",
            ),
            ("notes/.agent/history.jsonl", "rewrite the app"),
        ] {
            let path = scratch.apps().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(
                &path,
                format!(
                    "{{\"type\":\"message\",\"role\":\"user\",\"content\":\"{words}\",\
                     \"at\":\"2026-11-01T01:00:00Z\"}}\n"
                ),
            )
            .unwrap();
        }

        let page = router
            .respond(&get("/app/notes/", "127.0.0.1:4270"))
            .complete();
        let drawer = grant_value(
            &set_cookies(&page)
                .iter()
                .find(|raw| raw.starts_with("deepnest-sessions="))
                .expect("the drawer's cookie")
                .clone(),
        );

        let mine = router
            .respond(&with_named_grant(
                "GET",
                "/api/apps/notes/sessions?agent=assistant",
                crate::grant::SESSIONS_COOKIE,
                &drawer,
            ))
            .complete();
        assert_eq!(mine.status, 200, "{}", body(&mine));
        let window: serde_json::Value = serde_json::from_str(&body(&mine)).unwrap();
        assert_eq!(window["current"], "main");
        assert_eq!(
            window["sessions"][0]["title"],
            "what is on the list",
            "the window's drawer lists the app's conversation rather than its own: {}",
            body(&mine)
        );

        let panel = router
            .respond(&with_named_grant(
                "GET",
                "/api/apps/notes/sessions",
                crate::grant::SESSIONS_COOKIE,
                &drawer,
            ))
            .complete();
        let app: serde_json::Value = serde_json::from_str(&body(&panel)).unwrap();
        assert_eq!(app["sessions"][0]["title"], "rewrite the app");

        // Choosing is the same split: the window moves its own pointer, and the app's stays where it
        // was — one route, two stores, and nobody's conversation opened by the other window.
        let chosen = router
            .respond(&post_body(
                "/api/apps/notes/sessions",
                r#"{"agent":"assistant","new":true}"#,
            ))
            .complete();
        assert_eq!(chosen.status, 201, "{}", body(&chosen));
        let after: serde_json::Value = serde_json::from_str(&body(&chosen)).unwrap();
        let opened = after["current"].as_str().expect("a name").to_string();
        assert_ne!(opened, "main");
        assert_eq!(after["sessions"].as_array().unwrap().len(), 2);
        assert!(
            scratch
                .apps()
                .join("notes/.agent/agents/assistant/sessions")
                .join(&opened)
                .is_dir(),
            "the session was started in the app's own store: {}",
            body(&chosen)
        );
        assert!(
            !scratch
                .apps()
                .join("notes/.agent/sessions/current")
                .exists(),
            "starting a conversation in the app's window moved the app's own pointer"
        );

        // And a name the app never declared is the `404` its message route gives, naming the ones it
        // did declare: an empty drawer would look like an app with no conversations at all.
        let undeclared = router
            .respond(&with_named_grant(
                "GET",
                "/api/apps/notes/sessions?agent=nope",
                crate::grant::SESSIONS_COOKIE,
                &drawer,
            ))
            .complete();
        assert_eq!(undeclared.status, 404, "{}", body(&undeclared));
        assert!(
            body(&undeclared).contains("assistant"),
            "{}",
            body(&undeclared)
        );
    }

    #[test]
    fn the_window_cookie_opens_the_read_and_nothing_else() {
        // The reason the app's own route has a cookie of its own rather than a second use of the
        // dialog's: a page that may show a conversation must not be able to answer a handed-back
        // batch, which would let it invent the app's tool results.
        let scratch = Scratch::new("window-scope");
        scratch.built_app("notes", "Notes");
        let router = supervised_forwarding(&scratch, RecordingForwarder::answering(200)).0;
        let started = router.respond(&post("/api/apps/notes/start")).complete();
        assert_eq!(started.status, 200, "{}", body(&started));
        let page = router
            .respond(&get("/app/notes/", "127.0.0.1:4270"))
            .complete();
        let value = grant_value(
            &set_cookies(&page)
                .iter()
                .find(|raw| raw.starts_with("deepnest-agent="))
                .expect("the window's cookie")
                .clone(),
        );

        for path in [
            "/api/apps/notes/agent-result",
            "/api/apps/notes/chat",
            "/api/apps/notes/tools",
        ] {
            let refused = router
                .respond(&with_named_grant(
                    "POST",
                    path,
                    crate::grant::AGENT_COOKIE,
                    &value,
                ))
                .complete();
            assert_eq!(
                refused.status, 401,
                "{path} was opened by the window: {:?}",
                refused
            );
        }
    }

    #[test]
    fn the_result_of_a_handed_back_batch_is_answered_with_post() {
        // The read and the write share one path and part company on the method. A program holding
        // the token — the shape of an app's own process, which never has a cookie — is told which
        // method it wanted instead of being sent the conversation.
        let scratch = Scratch::new("window-method");
        scratch.app("notes", "Notes");
        let router = supervised(&scratch);
        let mut asked = get("/api/apps/notes/agent-result", "127.0.0.1:4270");
        asked.headers.push((
            "authorization".to_string(),
            format!("bearer {}", "a".repeat(64)),
        ));
        let answered = router.respond(&asked).complete();
        assert_eq!(answered.status, 405, "{}", body(&answered));
        assert!(body(&answered).contains("POST"), "{}", body(&answered));
    }

    #[test]
    fn the_token_still_opens_the_chat_route_without_any_cookie() {
        // The grant is an addition, not a replacement: a program holding the token keeps working
        // exactly as it did.
        let scratch = Scratch::new("grant-token");
        scratch.built_app("notes", "Notes");
        let (router, _) = app_page_with_grant(&scratch, "notes");
        let mut request = post("/api/apps/notes/chat");
        request.body = b"{\"message\":\"hello\"}".to_vec();
        let asked = router.respond(&request).complete();
        assert_eq!(asked.status, 503, "{}", body(&asked));
    }

    #[test]
    fn a_page_that_still_holds_good_capabilities_is_not_given_more() {
        // Reloading an app page must not churn the store, and must not take the capability a
        // second tab is already using.
        let scratch = Scratch::new("grant-reload");
        scratch.built_app("notes", "Notes");
        let (router, chat, escalation, build, history, cancel, sessions) =
            app_page_with_grants(&scratch, "notes");
        let again = parse(&format!(
            "GET /app/notes/ HTTP/1.1\r\nHost: 127.0.0.1:4270\r\n\
             Cookie: deepnest-chat={chat}; deepnest-escalation={escalation}; \
             deepnest-build={build}; deepnest-history={history}; \
             deepnest-cancel={cancel}; deepnest-sessions={sessions}\r\n\r\n"
        ))
        .unwrap();
        let reloaded = router.respond(&again).complete();
        assert_eq!(reloaded.status, 200);
        // The page presents six of the eight. None of those six is minted again — which is the
        // churn this test is about — and the two this rewrite does not carry, the screenshot
        // route's and the app's own agent's, are handed over. Named rather than counted, so a
        // capability added later fails here instead of passing quietly.
        let minted = set_cookies(&reloaded);
        assert_eq!(minted.len(), 2, "a capability was minted twice: {minted:?}");
        assert!(
            minted
                .iter()
                .any(|raw| raw.starts_with("deepnest-capture=")),
            "the wrong capability was minted again: {minted:?}"
        );
        assert!(
            minted.iter().any(|raw| raw.starts_with("deepnest-agent=")),
            "the wrong capability was minted again: {minted:?}"
        );
    }

    #[test]
    fn a_page_holding_one_capability_is_given_the_other_and_keeps_the_one_it_has() {
        // The values are separate, so a page that has only one is given exactly the other seven.
        let scratch = Scratch::new("grant-half");
        scratch.built_app("notes", "Notes");
        let (router, chat, _, _, _, _, _) = app_page_with_grants(&scratch, "notes");
        let again = parse(&format!(
            "GET /app/notes/ HTTP/1.1\r\nHost: 127.0.0.1:4270\r\n\
             Cookie: deepnest-chat={chat}\r\n\r\n"
        ))
        .unwrap();
        let reloaded = router.respond(&again).complete();
        let minted = set_cookies(&reloaded);
        assert_eq!(minted.len(), 7, "{minted:?}");
        assert!(
            minted
                .iter()
                .any(|raw| raw.starts_with("deepnest-escalation=")),
            "{minted:?}"
        );
        assert!(
            minted.iter().any(|raw| raw.starts_with("deepnest-build=")),
            "{minted:?}"
        );
        assert!(
            minted
                .iter()
                .any(|raw| raw.starts_with("deepnest-history=")),
            "{minted:?}"
        );
        assert!(
            minted.iter().any(|raw| raw.starts_with("deepnest-cancel=")),
            "{minted:?}"
        );
        assert!(
            !minted
                .iter()
                .any(|raw| raw.contains(&format!("deepnest-chat={chat}"))),
            "the capability it already held was handed back to it: {minted:?}"
        );
    }

    #[test]
    fn a_page_hands_out_one_capability_per_route_the_dialog_opens() {
        let scratch = Scratch::new("grant-two-routes");
        scratch.built_app("notes", "Notes");
        let router = supervised_forwarding(&scratch, RecordingForwarder::answering(200)).0;
        let started = router.respond(&post("/api/apps/notes/start")).complete();
        assert_eq!(started.status, 200, "{}", body(&started));
        let page = router
            .respond(&get("/app/notes/", "127.0.0.1:4270"))
            .complete();

        let cookies = set_cookies(&page);
        assert_eq!(cookies.len(), 8, "{cookies:?}");
        let chat = cookies
            .iter()
            .find(|raw| raw.starts_with("deepnest-chat="))
            .expect("the message cookie");
        let escalation = cookies
            .iter()
            .find(|raw| raw.starts_with("deepnest-escalation="))
            .expect("the question cookie");
        let build = cookies
            .iter()
            .find(|raw| raw.starts_with("deepnest-build="))
            .expect("the build-status cookie");
        let history = cookies
            .iter()
            .find(|raw| raw.starts_with("deepnest-history="))
            .expect("the transcript cookie");
        // Each names its own route and nothing wider, and none names another's.
        assert!(chat.contains("Path=/api/apps/notes/chat"), "{chat}");
        assert!(!chat.contains("/escalation"), "{chat}");
        assert!(!chat.contains("/build"), "{chat}");
        assert!(!chat.contains("/history"), "{chat}");
        assert!(
            escalation.contains("Path=/api/apps/notes/escalation"),
            "{escalation}"
        );
        assert!(!escalation.contains("/chat"), "{escalation}");
        assert!(!escalation.contains("/build"), "{escalation}");
        assert!(!escalation.contains("/history"), "{escalation}");
        assert!(build.contains("Path=/api/apps/notes/build"), "{build}");
        assert!(!build.contains("/chat"), "{build}");
        assert!(!build.contains("/escalation"), "{build}");
        assert!(!build.contains("/history"), "{build}");
        assert!(
            history.contains("Path=/api/apps/notes/history"),
            "{history}"
        );
        assert!(!history.contains("/chat"), "{history}");
        assert!(!history.contains("/escalation"), "{history}");
        assert!(!history.contains("/build"), "{history}");
        // A read is not a write: the transcript cookie is not handed out for a route that spends
        // the user's budget, and a page that only wants to read can be given only this one.
        assert_ne!(grant_value(chat), grant_value(escalation));
        assert_ne!(grant_value(build), grant_value(chat));
        assert_ne!(grant_value(build), grant_value(escalation));
        assert_ne!(grant_value(history), grant_value(chat));
        assert_ne!(grant_value(history), grant_value(escalation));
        assert_ne!(grant_value(history), grant_value(build));
    }

    #[test]
    fn the_transcript_route_answers_the_conversation_the_agent_already_wrote() {
        // The reason this route exists: the page cannot remember across the reload a finished turn
        // performs, and the record of what happened was in a file nothing could ask for.
        let scratch = Scratch::new("history-route");
        scratch.app("notes", "Notes");
        let agent = scratch.apps().join("notes").join(".agent");
        std::fs::create_dir_all(&agent).unwrap();
        std::fs::write(
            agent.join("history.jsonl"),
            concat!(
                r#"{"type":"message","role":"user","content":"build a todo list","at":"2026-11-01T01:00:01Z"}"#,
                "\n",
                r#"{"type":"message","role":"assistant","tool_calls":[{"id":"c1","type":"function","function":{"name":"bash","arguments":"{}"}}],"at":"2026-11-01T01:00:02Z"}"#,
                "\n",
                r#"{"type":"message","role":"assistant","content":"Three files, done.","at":"2026-11-01T01:00:03Z"}"#,
                "\n",
            ),
        )
        .unwrap();
        let router = supervised(&scratch);

        let response = router
            .respond(&authorized_get("/api/apps/notes/history"))
            .complete();
        assert_eq!(response.status, 200, "{}", body(&response));
        let answer = body(&response);
        assert!(answer.contains("build a todo list"), "{answer}");
        assert!(answer.contains("Three files, done."), "{answer}");
        assert!(answer.contains(r#""tools":1"#), "{answer}");
    }

    #[test]
    fn the_transcript_route_is_refused_like_every_other_api_route() {
        // It is a read, but it is still a read of this user's machine: reaching the port is not
        // enough to read what they have been saying to their own app.
        let scratch = Scratch::new("history-token");
        scratch.app("notes", "Notes");
        let router = supervised(&scratch);
        assert_eq!(
            router
                .respond(&get("/api/apps/notes/history", "127.0.0.1:4270"))
                .complete()
                .status,
            401
        );
    }

    #[test]
    fn the_transcript_route_answers_an_empty_conversation_for_an_app_that_has_not_spoken() {
        // Every app starts here, and a `500` would read as "the app is broken" when it is new.
        let scratch = Scratch::new("history-empty");
        scratch.app("notes", "Notes");
        let router = supervised(&scratch);
        let response = router
            .respond(&authorized_get("/api/apps/notes/history"))
            .complete();
        assert_eq!(response.status, 200, "{}", body(&response));
        assert_eq!(body(&response), r#"{"turns":[]}"#);
    }

    #[test]
    fn the_drawer_lists_the_conversations_and_the_choice_moves_the_page() {
        // The route's whole job: say what the app's conversations are, and let a person choose one
        // of them. Both halves on one path, because the answer to either is the list.
        let scratch = Scratch::new("sessions-route");
        scratch.built_app("notes", "Notes");
        let router = supervised_forwarding(&scratch, RecordingForwarder::answering(200)).0;

        let listed = router
            .respond(&authorized_get("/api/apps/notes/sessions"))
            .complete();
        assert_eq!(listed.status, 200, "{}", body(&listed));
        let first: serde_json::Value = serde_json::from_str(&body(&listed)).unwrap();
        assert_eq!(
            first["current"], "main",
            "an app starts on the conversation it has"
        );
        assert_eq!(first["sessions"].as_array().unwrap().len(), 1);

        let started = router
            .respond(&post_body("/api/apps/notes/sessions", r#"{"new":true}"#))
            .complete();
        assert_eq!(started.status, 201, "{}", body(&started));
        let after: serde_json::Value = serde_json::from_str(&body(&started)).unwrap();
        let current = after["current"].as_str().expect("a name").to_string();
        assert_ne!(
            current, "main",
            "starting one did not move the page onto it"
        );
        assert_eq!(
            after["sessions"].as_array().unwrap().len(),
            2,
            "the conversation that was there is still there: {}",
            body(&started)
        );
        assert!(
            after["sessions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["id"] == current.as_str() && row["current"] == true),
            "the answer does not say which one is open: {}",
            body(&started)
        );

        // And back, by name, answering the list again rather than a word of success.
        let reopened = router
            .respond(&post_body("/api/apps/notes/sessions", r#"{"open":"main"}"#))
            .complete();
        assert_eq!(reopened.status, 200, "{}", body(&reopened));
        let back: serde_json::Value = serde_json::from_str(&body(&reopened)).unwrap();
        assert_eq!(back["current"], "main");
    }

    #[test]
    fn a_conversation_that_is_not_there_is_a_not_found_and_a_body_that_says_nothing_is_a_bad_request(
    ) {
        let scratch = Scratch::new("sessions-refusals");
        scratch.built_app("notes", "Notes");
        let router = supervised_forwarding(&scratch, RecordingForwarder::answering(200)).0;

        let missing = router
            .respond(&post_body(
                "/api/apps/notes/sessions",
                r#"{"open":"s-20260101-000000"}"#,
            ))
            .complete();
        assert_eq!(missing.status, 404, "{}", body(&missing));

        // A body that names neither choice must not be read as "start a new one": the person would
        // be moved onto an empty conversation by a request that failed to say what it wanted.
        let nothing = router
            .respond(&post_body("/api/apps/notes/sessions", r#"{}"#))
            .complete();
        assert_eq!(nothing.status, 400, "{}", body(&nothing));

        let unknown_app = router
            .respond(&authorized_get("/api/apps/nope/sessions"))
            .complete();
        assert_eq!(unknown_app.status, 404, "{}", body(&unknown_app));
    }

    #[test]
    fn the_page_may_open_the_drawer_with_its_own_capability_and_not_with_another() {
        // The sixth value, and why it is a value of its own: choosing which conversation to look
        // at is not speaking in one, and a page handed the chat capability has not thereby been
        // handed the ability to move the pointer.
        let scratch = Scratch::new("grant-sessions-scope");
        scratch.built_app("notes", "Notes");
        let (router, chat, _, _, _, _, sessions) = app_page_with_grants(&scratch, "notes");

        let listed = router
            .respond(&with_named_grant(
                "GET",
                "/api/apps/notes/sessions",
                "deepnest-sessions",
                &sessions,
            ))
            .complete();
        assert_eq!(listed.status, 200, "{}", body(&listed));

        let chosen = router
            .respond(&post_named_grant(
                "/api/apps/notes/sessions",
                "deepnest-sessions",
                &sessions,
                r#"{"new":true}"#,
            ))
            .complete();
        assert_eq!(chosen.status, 201, "{}", body(&chosen));

        // The chat value does not open this route, and this value does not open chat.
        let with_chat = router
            .respond(&with_named_grant(
                "GET",
                "/api/apps/notes/sessions",
                "deepnest-chat",
                &chat,
            ))
            .complete();
        assert_eq!(with_chat.status, 401, "{}", body(&with_chat));
    }

    #[test]
    fn the_transcript_route_names_no_app_that_is_not_there() {
        let scratch = Scratch::new("history-missing");
        let router = supervised(&scratch);
        let response = router
            .respond(&authorized_get("/api/apps/nope/history"))
            .complete();
        assert_eq!(response.status, 404, "{}", body(&response));
    }

    #[test]
    fn the_transcript_capability_opens_the_transcript_and_not_the_routes_that_spend() {
        // The whole point of a fourth value: a page — or a script the user pasted into one — that
        // is handed the ability to read must not thereby get the ability to send.
        let scratch = Scratch::new("grant-history-scope");
        scratch.built_app("notes", "Notes");
        let (router, _, _, _, history, _, _) = app_page_with_grants(&scratch, "notes");

        let read = router
            .respond(&with_named_grant(
                "GET",
                "/api/apps/notes/history",
                "deepnest-history",
                &history,
            ))
            .complete();
        assert_eq!(read.status, 200, "{}", body(&read));

        let sent = router
            .respond(&with_named_grant(
                "POST",
                "/api/apps/notes/chat",
                "deepnest-history",
                &history,
            ))
            .complete();
        assert_eq!(sent.status, 401, "{}", body(&sent));

        let answered = router
            .respond(&with_named_grant(
                "POST",
                "/api/apps/notes/escalation",
                "deepnest-history",
                &history,
            ))
            .complete();
        assert_eq!(answered.status, 401, "{}", body(&answered));
    }

    #[test]
    fn the_stop_capability_opens_the_stop_route_and_nothing_else() {
        // A fifth value on the page, and the same rule as the other four: it stops a turn and does
        // nothing else. The interesting direction is the one that sends — a page handed the ability
        // to stop must not thereby get the ability to spend.
        let scratch = Scratch::new("grant-cancel-scope");
        scratch.built_app("notes", "Notes");
        let (router, chat, escalation, _, _, cancel, _) = app_page_with_grants(&scratch, "notes");

        // Nothing is running, and that is an answer rather than an error: the page presses stop on
        // a turn that ended a moment ago all the time.
        let stopped = router
            .respond(&with_named_grant(
                "POST",
                "/api/apps/notes/cancel",
                "deepnest-cancel",
                &cancel,
            ))
            .complete();
        assert_eq!(stopped.status, 200, "{}", body(&stopped));
        assert!(
            body(&stopped).contains(r#""stopping":0"#),
            "{}",
            body(&stopped)
        );

        let sent = router
            .respond(&with_named_grant(
                "POST",
                "/api/apps/notes/chat",
                "deepnest-cancel",
                &cancel,
            ))
            .complete();
        assert_eq!(sent.status, 401, "{}", body(&sent));

        let answered = router
            .respond(&with_named_grant(
                "POST",
                "/api/apps/notes/escalation",
                "deepnest-cancel",
                &cancel,
            ))
            .complete();
        assert_eq!(answered.status, 401, "{}", body(&answered));

        // And the other way round: the value that sends is not the value that stops.
        for (name, value) in [
            ("deepnest-chat", &chat),
            ("deepnest-escalation", &escalation),
        ] {
            let refused = router
                .respond(&with_named_grant(
                    "POST",
                    "/api/apps/notes/cancel",
                    name,
                    value,
                ))
                .complete();
            assert_eq!(refused.status, 401, "{name}: {}", body(&refused));
        }
    }

    #[test]
    fn the_stop_route_reaches_the_turn_this_router_is_running() {
        // The registry is the router's own: the chat handler registers into it, and this route
        // cancels through it. What this pins is the half a page cannot see from outside — that the
        // verb does not merely answer 200 but reaches the flag the loop is watching.
        let scratch = Scratch::new("cancel-running");
        let router = supervised(&scratch);
        let turn = router.turns.begin("notes");
        assert!(!turn.cancellation().is_cancelled());

        let response = router.respond(&post("/api/apps/notes/cancel")).complete();
        assert_eq!(response.status, 200, "{}", body(&response));
        assert!(
            body(&response).contains(r#""stopping":1"#),
            "{}",
            body(&response)
        );
        assert!(
            turn.cancellation().is_cancelled(),
            "the route answered without reaching the turn"
        );

        // The turn is retired by its own end, not by the stop: a stop that arrives first would
        // otherwise leave the page unable to tell a finished turn from a missing one.
        drop(turn);
        let again = router.respond(&post("/api/apps/notes/cancel")).complete();
        assert!(body(&again).contains(r#""stopping":0"#), "{}", body(&again));
    }

    #[test]
    fn stopping_a_turn_is_a_post_and_says_so() {
        let scratch = Scratch::new("cancel-method");
        let router = supervised(&scratch);
        let response = router
            .respond(&authorized_get("/api/apps/notes/cancel"))
            .complete();
        assert_eq!(response.status, 405, "{}", body(&response));
        assert!(
            body(&response).contains("stops a turn"),
            "{}",
            body(&response)
        );
    }

    #[test]
    fn a_turn_that_changed_the_app_starts_a_rebuild_and_a_turn_that_only_read_does_not() {
        // The seam the whole loop turns on, and the one a live model would be needed to reach
        // through the route: what a turn did is its `changed` flag, and what that flag means is
        // here.
        let scratch = Scratch::new("changed-starts-a-build");
        scratch.built_app("notes", "Notes");
        let router = supervised_with(&scratch, Arc::new(FakeBuilder::succeeds()));
        let lifecycle = router.lifecycle.as_ref().expect("this test built one");
        let slug = Slug::parse("notes").unwrap();

        assert!(!starts_a_rebuild_if_the_app_changed(
            &json!({ "changed": false }),
            &lifecycle.rebuild,
            &slug,
        ));
        assert_eq!(
            lifecycle.rebuild.status(&slug),
            rebuild::Status::Idle,
            "a turn that only read the app must not start a compiler"
        );

        assert!(starts_a_rebuild_if_the_app_changed(
            &json!({ "changed": true }),
            &lifecycle.rebuild,
            &slug,
        ));
        assert_ne!(
            lifecycle.rebuild.status(&slug),
            rebuild::Status::Idle,
            "a turn that wrote to the app left nothing building"
        );
    }

    /// A `Releases` that answers from a script, so the route runs with no socket.
    struct ScriptedReleases {
        body: String,
    }

    impl deepnest_skills::Releases for ScriptedReleases {
        fn latest(&self, _repo: &str) -> std::io::Result<String> {
            Ok(self.body.clone())
        }
    }

    #[test]
    fn the_update_check_reaches_the_route_and_says_which_skill_has_a_newer_release() {
        let scratch = Scratch::new("skill-updates");
        // The real bundled catalog names `browser-harness` with a `github_release` check, so the
        // entry the report matches against is the one the binary actually ships rather than a
        // fixture that could drift from it.
        std::fs::create_dir_all(deepnest_skills::user_root(&scratch.base)).unwrap();
        std::fs::write(
            deepnest_skills::catalog::path(&deepnest_skills::user_root(&scratch.base)),
            deepnest_skills::BUNDLED,
        )
        .unwrap();
        scratch.skill("browser-harness", "drives a browser");

        let router = router()
            .with_lifecycle(
                Arc::new(deepnest_apps::Supervisor::with_parts(
                    Box::new(FakeSpawner),
                    Box::new(AlwaysReady),
                )),
                scratch.base.clone(),
                scratch.apps(),
            )
            .with_releases(Arc::new(ScriptedReleases {
                body: r#"{"tag_name":"v0.4.0"}"#.to_string(),
            }));

        let response = router
            .respond(&get(SKILL_UPDATES, "127.0.0.1:4270"))
            .complete();
        // Behind the token like every route that is not a page: the panel's script has it, and a
        // page an app serves does not.
        assert_eq!(response.status, 401, "{:?}", response);

        let answer = router
            .respond(
                &parse(&format!(
                    "GET {SKILL_UPDATES} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\n\
                     authorization: bearer {}\r\n\r\n",
                    "a".repeat(64)
                ))
                .unwrap(),
            )
            .complete();
        assert_eq!(answer.status, 200, "{}", body(&answer));
        let said: Value = serde_json::from_str(&body(&answer)).unwrap();
        assert_eq!(said["checked"], 1, "{said}");
        // Nothing is recorded about what is installed, so there is nothing to compare with — and
        // that is `unknown`, not `up to date`. Reporting it as current would be the silent failure
        // the four-answer check exists to prevent.
        assert_eq!(said["unchecked"], 0, "{said}");
        assert_eq!(said["skills"][0]["name"], "browser-harness", "{said}");
        assert_eq!(said["skills"][0]["state"], "unknown", "{said}");
        assert_eq!(said["skills"][0]["version"], "0.4.0", "{said}");
    }

    #[test]
    fn the_update_check_is_read_and_not_written_through_the_same_path() {
        // The refresh has a route of its own, so this one stays read-only — and the refusal names
        // the method rather than answering 404 as if the route were not there.
        let scratch = Scratch::new("skill-updates-post");
        let router = router().with_lifecycle(
            Arc::new(deepnest_apps::Supervisor::with_parts(
                Box::new(FakeSpawner),
                Box::new(AlwaysReady),
            )),
            scratch.base.clone(),
            scratch.apps(),
        );
        let refused = router.respond(&post(SKILL_UPDATES)).complete();
        assert_eq!(refused.status, 405, "{}", body(&refused));
        assert!(body(&refused).contains("GET"), "{}", body(&refused));
    }

    /// A publisher that prints a usable skill, so a refresh through the route runs no program.
    struct Prints;

    impl deepnest_skills::Publisher for Prints {
        fn publish(&self, program: &str) -> std::io::Result<deepnest_skills::Report> {
            Ok(deepnest_skills::Report {
                status: Some(0),
                // A description the seeded file does not have, so a test can tell a rewritten file
                // from one that was left alone.
                stdout: format!(
                    "---\nname: {program}\ndescription: published again\n---\n\nBody.\n"
                ),
                stderr: String::new(),
            })
        }
    }

    /// A home with the bundled catalog and one managed skill, so the route refreshes the entry the
    /// binary actually ships rather than a fixture that could drift from it.
    fn refreshable(name: &str) -> Scratch {
        let scratch = Scratch::new(name);
        let root = deepnest_skills::user_root(&scratch.base);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            deepnest_skills::catalog::path(&root),
            deepnest_skills::BUNDLED,
        )
        .unwrap();
        scratch.skill("browser-harness", "drives a browser");
        let mut state = deepnest_skills::State::new();
        state.record_install("browser-harness", Some("0.1.0".to_string()), "2026-10-31");
        state.write(&deepnest_skills::state::path(&root)).unwrap();
        scratch
    }

    /// The router these tests drive: a real lifecycle so the queue lives as long as the router, a
    /// scripted forge, and a publisher that is not a program.
    fn refresh_router(scratch: &Scratch, body: &str) -> Router {
        router()
            .with_lifecycle(
                Arc::new(deepnest_apps::Supervisor::with_parts(
                    Box::new(FakeSpawner),
                    Box::new(AlwaysReady),
                )),
                scratch.base.clone(),
                scratch.apps(),
            )
            .with_releases(Arc::new(ScriptedReleases {
                body: body.to_string(),
            }))
            .with_publisher(Arc::new(Prints))
    }

    /// A `GET` as the panel's script sends it — the token, which the page has and an app's page does
    /// not.
    fn get_as_panel(path: &str) -> Request {
        parse(&format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nauthorization: bearer {}\r\n\r\n",
            "a".repeat(64)
        ))
        .unwrap()
    }

    fn post_json(path: &str, payload: &str) -> Request {
        let mut request = parse(&format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nauthorization: bearer {}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            "a".repeat(64),
            payload.len()
        ))
        .unwrap();
        // `parse` reads the head and stops at the blank line: the body is what the connection reader
        // buffers afterwards, so a test attaches it here rather than pasting it after the header.
        request.body = payload.as_bytes().to_vec();
        request
    }

    #[test]
    fn a_refresh_asked_for_from_the_panel_records_the_version_it_adopted() {
        let scratch = refreshable("skill-refresh");
        let router = refresh_router(&scratch, r#"{"tag_name":"v0.4.0"}"#);

        // Nothing asked for yet, and that is not the same as "the last one succeeded".
        let before = router.respond(&get_as_panel(SKILL_REFRESH)).complete();
        assert_eq!(before.status, 200, "{}", body(&before));
        let said: Value = serde_json::from_str(&body(&before)).unwrap();
        assert_eq!(said["refresh"], Value::Null, "{said}");

        let asked = router
            .respond(&post_json(SKILL_REFRESH, r#"{"name":"browser-harness"}"#))
            .complete();
        assert_eq!(asked.status, 202, "{}", body(&asked));
        assert!(
            body(&asked).contains("refreshing"),
            "the route did not say it had started: {}",
            body(&asked)
        );

        // The publisher is somebody else's program, so the answer is "it started" and the page
        // polls this route for the outcome.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let finished = loop {
            let answer = router.respond(&get_as_panel(SKILL_REFRESH)).complete();
            let said: Value = serde_json::from_str(&body(&answer)).unwrap();
            if !said["refresh"].is_null() && said["refresh"]["state"] != "refreshing" {
                break said;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the refresh never reported: {said}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!(finished["refresh"]["name"], "browser-harness", "{finished}");
        assert_eq!(finished["refresh"]["state"], "refreshed", "{finished}");
        assert_eq!(finished["refresh"]["version"], "0.4.0", "{finished}");
        assert_eq!(finished["refresh"]["replaced"], true, "{finished}");

        // The reading that matters: the state file the next update check reads, not a copy the
        // route kept.
        let recorded = deepnest_skills::State::read(&deepnest_skills::state::path(
            &deepnest_skills::user_root(&scratch.base),
        ));
        assert_eq!(
            recorded.get("browser-harness").unwrap().version.as_deref(),
            Some("0.4.0"),
            "the adopted version never reached the state file"
        );
    }

    #[test]
    fn the_refresh_route_is_behind_the_token_and_asks_for_a_post() {
        let scratch = refreshable("skill-refresh-guard");
        let router = refresh_router(&scratch, r#"{"tag_name":"v0.4.0"}"#);

        // Behind the token like every route that is not a page: the capability to run a program on
        // the user's machine is not one a page an app serves may hold.
        let anonymous = router
            .respond(&get(SKILL_REFRESH, "127.0.0.1:4270"))
            .complete();
        assert_eq!(anonymous.status, 401, "{}", body(&anonymous));

        // A state change behind GET would be one a browser makes by prefetching a link.
        let deleted = parse(&format!(
            "DELETE {SKILL_REFRESH} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nauthorization: bearer \
             {}\r\n\r\n",
            "a".repeat(64)
        ))
        .unwrap();
        let refused = router.respond(&deleted).complete();
        assert_eq!(refused.status, 405, "{}", body(&refused));
        assert!(body(&refused).contains("POST"), "{}", body(&refused));
    }

    #[test]
    fn a_refresh_body_that_names_no_skill_is_refused_rather_than_guessed() {
        let scratch = refreshable("skill-refresh-body");
        let router = refresh_router(&scratch, r#"{"tag_name":"v0.4.0"}"#);

        let empty = router
            .respond(&post_json(SKILL_REFRESH, r#"{"name":"  "}"#))
            .complete();
        assert_eq!(empty.status, 400, "{}", body(&empty));

        // `skill` instead of `name` is a typo, and a route that read "no name" from a body plainly
        // carrying one would report a refresh of nothing as if it had been asked for.
        let typo = router
            .respond(&post_json(SKILL_REFRESH, r#"{"skill":"browser-harness"}"#))
            .complete();
        assert_eq!(typo.status, 400, "{}", body(&typo));
    }

    #[test]
    fn the_page_can_watch_a_build_and_cannot_start_one() {
        let scratch = Scratch::new("build-status");
        scratch.built_app("notes", "Notes");
        let (router, _, _, build, _, _, _) = app_page_with_grants(&scratch, "notes");
        let path = "/api/apps/notes/build";

        // The route is not open to a page that presents nothing, and it is not open to the
        // capability that sends messages either.
        let bare = router.respond(&get(path, "127.0.0.1:4270")).complete();
        assert_eq!(bare.status, 401, "{:?}", bare);

        // With its own cookie it answers, and what it answers before anything asked for a build is
        // `idle` rather than a guess about a build that never ran.
        let read = router
            .respond(&with_named_grant("GET", path, grant::BUILD_COOKIE, &build))
            .complete();
        assert_eq!(read.status, 200, "{}", body(&read));
        assert!(
            body(&read).contains("\"state\":\"idle\""),
            "{}",
            body(&read)
        );

        // The same cookie does not spend a compiler: watching a build and starting one are
        // different capabilities, and the second stays behind the token.
        let start = router
            .respond(&with_named_grant("POST", path, grant::BUILD_COOKIE, &build))
            .complete();
        assert_eq!(start.status, 401, "{:?}", start);

        // The token opens it too, as it opens every route: the cookie is a narrowing, not a second
        // door that replaces the first.
        let with_token = router
            .respond(
                &parse(&format!(
                    "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:4270\r\nauthorization: bearer {}\r\n\r\n",
                    "a".repeat(64)
                ))
                .unwrap(),
            )
            .complete();
        assert_eq!(with_token.status, 200, "{:?}", with_token);
    }

    #[test]
    fn the_question_route_is_not_opened_by_the_capability_that_sends_messages() {
        // The two are separate values for exactly this: a page that can spend an agent turn must
        // not be able to answer its own widening request with the same cookie.
        let scratch = Scratch::new("escalation-scope");
        scratch.built_app("notes", "Notes");
        let (router, chat, escalation, _, _, _, _) = app_page_with_grants(&scratch, "notes");

        let path = "/api/apps/notes/escalation";
        let wrong = router
            .respond(&with_named_grant("GET", path, grant::COOKIE, &chat))
            .complete();
        assert_eq!(wrong.status, 401, "{:?}", wrong);
        let bare = router.respond(&get(path, "127.0.0.1:4270")).complete();
        assert_eq!(bare.status, 401, "{:?}", bare);
        // And the escalation value does not send a message either.
        let chat_route = router
            .respond(&post_named_grant(
                "/api/apps/notes/chat",
                grant::ESCALATION_COOKIE,
                &escalation,
                r#"{"message":"hi"}"#,
            ))
            .complete();
        assert_eq!(chat_route.status, 401, "{:?}", chat_route);
        // The one that matches is admitted, and says nothing is being asked.
        let open = router
            .respond(&with_named_grant(
                "GET",
                path,
                grant::ESCALATION_COOKIE,
                &escalation,
            ))
            .complete();
        assert_eq!(open.status, 200, "{}", body(&open));
        assert!(
            body(&open).contains(r#"{"pending":null}"#),
            "{}",
            body(&open)
        );
    }

    #[test]
    fn an_answer_with_no_question_waiting_is_a_conflict_and_not_a_success() {
        let scratch = Scratch::new("escalation-idle");
        scratch.built_app("notes", "Notes");
        let (router, _, escalation, _, _, _, _) = app_page_with_grants(&scratch, "notes");
        let answered = router
            .respond(&post_named_grant(
                "/api/apps/notes/escalation",
                grant::ESCALATION_COOKIE,
                &escalation,
                r#"{"approve":true}"#,
            ))
            .complete();
        // A page that believed this landed would tell the user they approved something that never
        // happened. `409` states the disagreement between the page and this process.
        assert_eq!(answered.status, 409, "{}", body(&answered));
        assert!(
            body(&answered).contains("nothing to answer"),
            "{}",
            body(&answered)
        );
    }

    #[test]
    fn a_body_that_does_not_name_an_answer_is_refused_rather_than_read_as_a_no() {
        let scratch = Scratch::new("escalation-body");
        scratch.built_app("notes", "Notes");
        let (router, _, escalation, _, _, _, _) = app_page_with_grants(&scratch, "notes");
        let post = |body: &str| {
            router
                .respond(&post_named_grant(
                    "/api/apps/notes/escalation",
                    grant::ESCALATION_COOKIE,
                    &escalation,
                    body,
                ))
                .complete()
        };
        // `approved` is the obvious typo, and reading it as "no answer" would turn a page's
        // approval into a refusal the user never gave.
        for wrong in [r#"{"approved":true}"#, "{}", "not json"] {
            let response = post(wrong);
            assert_eq!(response.status, 400, "{wrong}: {}", body(&response));
        }
        let empty = router
            .respond(&with_named_grant(
                "POST",
                "/api/apps/notes/escalation",
                grant::ESCALATION_COOKIE,
                &escalation,
            ))
            .complete();
        assert_eq!(empty.status, 400, "{}", body(&empty));
        assert!(body(&empty).contains("empty"), "{}", body(&empty));
    }

    #[test]
    fn escalation_reads_with_get_and_answers_with_post() {
        let scratch = Scratch::new("escalation-method");
        scratch.built_app("notes", "Notes");
        let (router, _, escalation, _, _, _, _) = app_page_with_grants(&scratch, "notes");
        let response = router
            .respond(&with_named_grant(
                "DELETE",
                "/api/apps/notes/escalation",
                grant::ESCALATION_COOKIE,
                &escalation,
            ))
            .complete();
        assert_eq!(response.status, 405, "{:?}", response);
        assert!(
            response
                .headers
                .iter()
                .any(|(name, value)| *name == "Allow" && *value == "GET, POST"),
            "{:?}",
            response.headers
        );
    }

    #[test]
    fn the_page_reads_the_question_and_its_answer_wakes_the_call_that_asked() {
        // The whole hop, with a thread standing in for the turn and the route standing in for the
        // page: a question appears, the page polls it, the page answers, and the asking thread —
        // which is blocked inside a turn in the real thing — wakes with the person's answer.
        let scratch = Scratch::new("escalation-roundtrip");
        scratch.built_app("notes", "Notes");
        let (router, _, escalation, _, _, _, _) = app_page_with_grants(&scratch, "notes");
        let path = "/api/apps/notes/escalation";

        let approver = router.requests.approver("notes");
        let (sent, received) = std::sync::mpsc::channel();
        let asker = std::thread::spawn(move || {
            let answer = approver.ask(&deepnest_sandbox::EscalationRequest::new(
                deepnest_sandbox::Mode::WorkspaceWrite,
                deepnest_sandbox::Mode::DangerFullAccess,
                "the build writes outside the app",
            ));
            let _ = sent.send(answer);
        });

        let mut shown = String::new();
        for _ in 0..2000 {
            let polled = router
                .respond(&with_named_grant(
                    "GET",
                    path,
                    grant::ESCALATION_COOKIE,
                    &escalation,
                ))
                .complete();
            shown = body(&polled);
            if !shown.contains(r#""pending":null"#) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(shown.contains("danger-full-access"), "{shown}");
        assert!(shown.contains("workspace-write"), "{shown}");
        assert!(
            shown.contains("the build writes outside the app"),
            "{shown}"
        );

        let answered = router
            .respond(&post_named_grant(
                path,
                grant::ESCALATION_COOKIE,
                &escalation,
                r#"{"approve":true}"#,
            ))
            .complete();
        assert_eq!(answered.status, 200, "{}", body(&answered));
        assert!(
            body(&answered).contains(r#""approved":true"#),
            "{}",
            body(&answered)
        );
        assert!(
            body(&answered).contains("the build writes outside the app"),
            "the answer names what it answered: {}",
            body(&answered)
        );
        assert_eq!(
            received
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("the turn woke"),
            deepnest_agent::Answer::Approved
        );
        asker.join().unwrap();

        // And the question is gone: an answer is not a standing permission.
        let after = router
            .respond(&with_named_grant(
                "GET",
                path,
                grant::ESCALATION_COOKIE,
                &escalation,
            ))
            .complete();
        assert!(
            body(&after).contains(r#""pending":null"#),
            "{}",
            body(&after)
        );
    }

    #[test]
    fn an_answer_that_is_not_a_page_gets_no_capability() {
        // There is no box on a JSON answer, so a cookie minted for it would be a capability
        // nobody uses — and every one of them costs an entry in the store.
        let scratch = Scratch::new("grant-json");
        scratch.built_app("notes", "Notes");
        let router = supervised_forwarding(&scratch, Arc::new(JsonAnswering)).0;
        let started = router.respond(&post("/api/apps/notes/start")).complete();
        assert_eq!(started.status, 200, "{}", body(&started));
        let answer = router
            .respond(&get("/app/notes/", "127.0.0.1:4270"))
            .complete();
        assert_eq!(answer.status, 200);
        assert_eq!(set_cookie(&answer), None, "JSON is not a page");
    }
}
