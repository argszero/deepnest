//! deepnest's own agent: one conversation that belongs to no app.
//!
//! Every other agent in this binary is an app's. `crate::chat` builds one per app directory, its
//! conversation lives under that app, and its fence is the app's — which is right for building an
//! app and wrong for the one job the control panel cannot do with a button.
//!
//! **The job that forced this module.** The skills section lists what the catalog offers and gives
//! each entry an install press. That works while the catalog knows where a thing comes from: an
//! entry with `repo` and `install` names a program that publishes its own skill file. An entry
//! with a name and a description and nothing else was a disabled button with a sentence under it —
//! "it names no `repo`, so deepnest cannot fetch it" — because the panel knows how to *run* an
//! install and has no way to *find* anything. Finding is search, judgement and a few commands.
//! That is an agent, so the press opens a conversation with this one instead.
//!
//! Four decisions, each one a place the obvious version is wrong:
//!
//! - **It is not an app, and the policy says so.** [`Policy::for_home_agent`] grants the skills
//!   root and the temp directory, and refuses every app's source, the three files no mode writes,
//!   and this agent's own transcript. The narrow fence is what makes it safe to give a shell to a
//!   turn whose job is to install somebody else's program: an install lands in the one directory
//!   that is writable precisely because that is where an install has to land.
//! - **`install_skill` runs without asking.** An app's agent is refused that call at
//!   `workspace-write` and has to ask for a wider one, because installing is a side effect on the
//!   user's machine. Here the person already pressed Install — the press is the consent the
//!   escalation prompt exists to obtain — so the call is inside the fence and the prompt says so.
//!   There is also nobody to ask: this page has no approval row, and a turn that asked would block
//!   for [`crate::escalation::ANSWER_TIMEOUT`] and then fail. So [`Terms::approver`] is `None` and
//!   the prompt tells the agent that a refusal here is the answer rather than a step to negotiate.
//! - **The prompt is not the app prompt.** [`panel_prompt`] says what this page is for, where a
//!   skill lives, and — the paragraph this module exists for — that a catalog entry is a suggestion
//!   somebody already checked, not the boundary of what can be installed. The app prompt's every
//!   paragraph about the front end, the database and the page would be a lie here.
//! - **One conversation, in the deepnest home.** `<home>/agent/`, beside `apps/` and `skills/`
//!   rather than inside either: the panel is the same page no matter how many apps exist, so its
//!   conversation is not any one app's to keep or delete. It is not a session drawer either — one
//!   page has one conversation, and a chooser over a list of one is a control with nothing to do.
//!
//! What this does **not** do, stated where it is implemented so a later reader does not have to
//! infer it from an absence: it has no `subagent` and no `app` tool. A child agent would need its
//! own policy question and the whole point here is one job; the app lifecycle belongs to the page's
//! own routes, which already drive it, and an agent driving it through a tool would be a second
//! path to the same supervisor with a worse refusal story.

use std::path::Path;
use std::sync::Arc;

use deepnest_agent::{
    prompt::panel_prompt, Agent, AgentPaths, Approver, Cancellation, Model, PromptContext, Session,
    TurnOutcome,
};
use deepnest_sandbox::{roots::writable_roots, Mode, Policy};
use deepnest_tools::{registry, StdSpawner, Tool, ToolContext};
use serde_json::json;

use crate::chat::{self, Ask, Reply};

/// Where one message is sent, and where the answer comes back.
pub const PATH: &str = "/api/agent";

/// Where a turn this page started is stopped from.
pub const CANCEL_PATH: &str = "/api/agent/cancel";

/// The conversation, oldest turn first — so a reloaded page shows what was already said.
pub const HISTORY_PATH: &str = "/api/agent/history";

/// The name this agent's turn is registered under in [`crate::cancel::Running`].
///
/// Not a slug, and deliberately one `Slug::parse` refuses: app names are `[a-z0-9-]`, so a leading
/// `~` cannot collide with an app's own turn, and stopping the panel's agent can never stop an
/// app's.
pub const TURN_KEY: &str = "~panel";

/// Where this agent's conversation lives, under the deepnest home.
pub fn dir(home: &Path) -> std::path::PathBuf {
    home.join("agent")
}

/// The directory one *topic* talks in.
///
/// The panel stopped having one conversation when it stopped being one box on one page: an app
/// object opens a conversation about that app, the skills zone opens one about skills, and a
/// transcript that mixed them would answer a question about `todo` with the tail of an install.
/// Each topic gets its own directory under `<home>/agent/`, so its transcript, its `llm.jsonl`
/// and its session are the ones that belong to it.
///
/// The names are validated as slugs by the caller — they arrive from a query and reach a path.
pub fn dir_for(home: &Path, topic: Option<&str>) -> std::path::PathBuf {
    match topic {
        None => dir(home),
        Some(topic) => dir(home).join(topic),
    }
}

/// Where its conversation file is — what the history route reads.
pub fn history(home: &Path) -> std::path::PathBuf {
    AgentPaths::at(dir(home)).history()
}

/// The same, for one topic's conversation.
pub fn history_for(home: &Path, topic: Option<&str>) -> std::path::PathBuf {
    AgentPaths::at(dir_for(home, topic)).history()
}

/// The name a topic's turn is registered under in [`crate::cancel::Running`].
///
/// The untopiced conversation keeps [`TURN_KEY`], so a stop aimed at the page's own conversation
/// still finds it. A topic's key carries the slug after a `:` — still not a slug itself, so it
/// cannot collide with an app's own turn, which is registered under the app's name.
pub fn turn_key(topic: Option<&str>) -> String {
    match topic {
        None => TURN_KEY.to_string(),
        Some(topic) => format!("{TURN_KEY}:{topic}"),
    }
}

/// The conditions one turn runs under, as the router decides them.
///
/// Two fields where [`chat::Terms`] has four, and the two that are missing are the point: there is
/// no `apps` (this turn may not drive the supervisor) and no `build_note` (nothing here builds).
#[derive(Default)]
pub struct Terms {
    /// Who a widening request is put in front of.
    ///
    /// `None` in the binary, and that is a decision rather than an omission: this page has no
    /// approval row, so a request registered here would block for the answer timeout and then
    /// fail, having spent a model round. The prompt says a refusal is final so the agent does not
    /// try.
    pub approver: Option<Arc<dyn Approver>>,
    /// What another request cancels this turn through.
    pub cancel: Cancellation,
}

/// Run one message through deepnest's own agent.
pub fn answer(
    model: Arc<dyn Model>,
    home: &Path,
    topic: Option<&str>,
    ask: &Ask,
    terms: &Terms,
) -> Reply {
    self::watched(model, home, topic, ask, terms, &mut |_| {})
}

/// What a conversation about one app is told that a conversation about skills is not.
///
/// The prompt is about installing skills, because that is the job this agent was built for. A
/// question asked from an app object is a different question — why did this app fail, what does it
/// do — and an agent handed a skills prompt and a question about `todo` would answer the prompt.
/// The paragraph names the one thing the page already knows and the agent would otherwise have to
/// be told in the message: which app, where it is, and where its log is.
///
/// It states the limit too. Starting and stopping are the page's routes; an agent reaching for them
/// through a shell is a second path to the same supervisor, with a worse refusal story.
fn focus_paragraph(home: &Path, slug: &str) -> String {
    let dir = deepnest_apps::apps_dir(home).join(slug);
    // Spelled here rather than through `logs::log_path` because that one takes a `Slug` and this
    // one has a `&str` the caller already validated: one line of the same convention is cheaper
    // than a parse whose failure would need an answer nobody can act on.
    let log = home
        .join(deepnest_apps::LOGS_DIR)
        .join(format!("{slug}.log"));
    format!(
        "This conversation is about the app `{slug}`. Its directory is {} and the log deepnest \
         wrote for its last run is {}. Read either when the question is about what this app does \
         or why it failed. The app's lifecycle — start, stop, build, restart — is driven by the \
         page's own controls and is not yours to call.",
        dir.display(),
        log.display()
    )
}

/// The same turn, with the model's text handed to `on_text` as it is written.
pub fn watched(
    model: Arc<dyn Model>,
    home: &Path,
    topic: Option<&str>,
    ask: &Ask,
    terms: &Terms,
    on_text: &mut dyn FnMut(&str),
) -> Reply {
    let paths = AgentPaths::at(dir_for(home, topic));
    if let Err(error) = paths.ensure() {
        return Reply {
            status: 500,
            body: json!({
                "error": format!("the agent's directory could not be created: {error}")
            }),
        };
    }

    // The catalog is what the agent is asked to act on, so it is written before the turn rather
    // than assumed: a fresh home has no `skills/` yet, and an agent told to read a file that is not
    // there would spend its first round discovering that. `catalog::ensure` never overwrites an
    // existing file — the user's edits and their own entries stay.
    let skills_root = deepnest_skills::user_root(home);
    let catalog = match deepnest_skills::catalog::ensure(&skills_root) {
        Ok(path) => path,
        Err(error) => {
            return Reply {
                status: 500,
                body: json!({
                    "error": format!(
                        "the catalog could not be written to {}: {error}",
                        skills_root.display()
                    )
                }),
            }
        }
    };

    let session = match Session::open(paths.history()) {
        Ok(session) => session,
        Err(error) => {
            return Reply {
                status: 500,
                body: json!({ "error": format!("the conversation could not be opened: {error}") }),
            }
        }
    };

    // The fence this agent runs inside. `workspace-write` is the only mode here — there is no
    // configuration for it and no way for a turn to move it — and the roots come from the policy
    // rather than from a list kept here, so the prompt and the fence cannot disagree about what is
    // writable.
    let policy = Policy::for_home_agent(Mode::WorkspaceWrite, home, None);
    let writable: Vec<String> = writable_roots(&policy)
        .iter()
        .map(|root| root.path.display().to_string())
        .collect();

    let skills: Vec<(String, String, String)> = deepnest_skills::load(home, None)
        .skills
        .iter()
        .map(|skill| {
            (
                skill.name.clone(),
                skill.description.clone(),
                skill.path.display().to_string(),
            )
        })
        .collect();

    // The install an agent may run, wired where the home is. The publisher carries a deadline: an
    // install runs somebody else's program, and a package that hangs costs this turn its deadline
    // rather than the connection. Its working directory is the skills root, which is where the
    // program is expected to publish.
    let installer = Arc::new(crate::install::DialogInstaller::new(
        home.to_path_buf(),
        Arc::new(crate::install::SpawnerPublisher::new(
            Arc::new(StdSpawner),
            skills_root.clone(),
        )),
    ));
    // The six leaves plus `install_skill`, and neither of the other two seams: no child loop (this
    // is one job) and no supervisor (the page's own routes drive the apps). The set is built before
    // the prompt because the prompt's tool section is rendered from it.
    let tools: Vec<Box<dyn Tool>> = registry::with_seams(None, Some(installer), None);

    let context = PromptContext::new(
        "deepnest",
        home.display().to_string(),
        Mode::WorkspaceWrite.as_str(),
    )
    .with_writable(writable)
    .with_skills(skills)
    .with_catalog(catalog.display().to_string())
    .with_tools(registry::names(&tools));
    // Skills is the prompt's own subject; an app topic gets the same prompt plus the paragraph
    // that says which app this is and where its evidence is. Both are built from the same context,
    // so the fence, the tools and the skill rules cannot differ between them.
    let system = match topic {
        Some(slug) => format!(
            "{}\n\n{}",
            panel_prompt(&context),
            focus_paragraph(home, slug)
        ),
        None => panel_prompt(&context),
    };

    let mut agent = Agent::new(
        model,
        tools,
        ToolContext::new(policy, skills_root),
        session,
        system,
    )
    // Every request this turn sent and what came back, beside the conversation. The same pair of
    // files an app's agent keeps, for the same reason: what was said and what it cost are two
    // questions.
    .with_llm_log(paths.llm_log());
    if let Some(approver) = &terms.approver {
        agent = agent.with_approver(Arc::clone(approver));
    }

    let outcome = match agent.run_turn_watched(&ask.text, &ask.images, &terms.cancel, on_text) {
        Ok(outcome) => outcome,
        Err(error) => {
            return Reply {
                status: chat::status_for(&error),
                body: json!({ "error": error.to_string() }),
            }
        }
    };

    let rounds = match &outcome {
        TurnOutcome::Answered { rounds, .. } | TurnOutcome::RoundLimit { rounds, .. } => *rounds,
        TurnOutcome::Paused { rounds, .. } => *rounds,
        TurnOutcome::Cancelled { .. } => 0,
    };
    let text = chat::text_of(&outcome, outcome.text().to_string());
    let outcome_name = match &outcome {
        TurnOutcome::Answered { .. } => "answered",
        TurnOutcome::Cancelled { .. } => "cancelled",
        TurnOutcome::RoundLimit { .. } => "round_limit",
        // The panel's turn is built without the handoff, so a remote tool is called where it
        // stands and a `Paused` here would mean this module wired something it does not wire.
        TurnOutcome::Paused { .. } => "paused",
    };
    // The same field names `POST /api/apps/<slug>/chat` answers with, so the panel's script parses
    // one shape and not two.
    Reply {
        status: 200,
        body: json!({
            "text": text,
            "outcome": outcome_name,
            "rounds": rounds,
            "cancelled": matches!(outcome, TurnOutcome::Cancelled { .. }),
            "usage": outcome.usage(),
        }),
    }
}
