//! The system prompt, written from scratch.
//!
//! It is code, not configuration: the agent's behaviour is mostly here, so a version of the
//! behaviour that is not versioned with the code it drives is a behaviour nobody can review.
//!
//! What it is **not**: a copy of EMRG's own prompt. That document encodes a different product — a
//! scheduler, a task system, a boss session — and pasting it here would import rules that have no
//! referent in deepnest. What is carried across is only the three failures that are cheap to
//! avoid and expensive to relearn, and each is stated as a rule the agent can follow rather than
//! as a war story:
//!
//! - a conversation cannot be shortened by counting messages (the agent is told to keep turns
//!   self-contained instead);
//! - a cancelled turn is over, and the loop enforces that rather than asking the model to;
//! - a refusal is never a length problem, so the agent must not reword and resend a refused
//!   request.
//!
//! The prompt is assembled from [`PromptContext`] so that everything it claims is a fact the
//! caller supplied: the app's name and directory, the sandbox mode, the memory index and the
//! directory it lives in, the skills that are actually installed, where the app is served, and the
//! tools the turn was built with.

use std::fmt::Write as _;

/// What the prompt needs to know to be true.
#[derive(Debug, Clone)]
pub struct PromptContext {
    /// The app's slug — what the user sees and what the directory is called.
    pub app_name: String,
    /// The app directory, absolute. Every relative path the agent writes resolves here.
    pub app_dir: String,
    /// The sandbox mode's spelling: `read-only`, `workspace-write` or `danger-full-access`.
    pub mode: String,
    /// The directories a write may land in, absolute. Empty under `read-only`.
    pub writable: Vec<String>,
    /// The memory index, already rendered. Empty when the agent has no memories yet.
    pub memory_index: String,
    /// The directory that holds the index and the entry files, absolute.
    ///
    /// Empty when the caller has no memory directory to name, in which case the prompt describes
    /// the layers without saying where they are rather than printing an empty path. It is a path
    /// the agent must **write** to, so leaving it out is not cosmetic: an agent told to keep a
    /// memory and not told where it lives has to invent a location, and a memory in an invented
    /// location is one the next turn never reads.
    pub memory_dir: String,
    /// The installed skills, as `(name, description, path)`. Only these three fields: a skill's
    /// body is read on demand, which is what keeps the prompt from growing with every skill.
    pub skills: Vec<(String, String, String)>,
    /// Where the skill catalog is, absolute — the file whose `skills:` list the panel's offer rows
    /// come from.
    ///
    /// Empty for a caller with no catalog to name, and the prompt then says nothing about one
    /// rather than printing an empty path: an app's own agent reads the catalog but does not write
    /// it, and telling it where the file is would be an invitation to edit the user's list.
    pub catalog: String,
    /// Where the app is served, so the agent can tell the user where to look.
    pub app_url: String,
    /// The tools this turn actually has, by name, in the order it is offered them.
    ///
    /// Filled from the set the turn was built with — never written by hand. The tool section below
    /// is rendered from this list, so the prompt cannot name a tool the dispatcher does not have,
    /// and a tool that is added or removed there is a line that appears or disappears here.
    pub tools: Vec<String>,
    /// Whether this turn is the one that **writes** the app, and so may give it agents of its own.
    ///
    /// True for the dialog's agent and false for an agent the app declared: the section it renders
    /// teaches how an app calls *its* agent, which is a fact about the code being written and
    /// nonsense to the agent already being called. A flag rather than always-on for the same reason
    /// the tool list is: a prompt that describes a capability the turn does not have is a model
    /// that will try to use it.
    pub app_agents: bool,
}

impl PromptContext {
    /// A context with everything but the app and the mode left empty.
    pub fn new(
        app_name: impl Into<String>,
        app_dir: impl Into<String>,
        mode: impl Into<String>,
    ) -> Self {
        Self {
            app_name: app_name.into(),
            app_dir: app_dir.into(),
            mode: mode.into(),
            writable: Vec::new(),
            memory_index: String::new(),
            memory_dir: String::new(),
            skills: Vec::new(),
            catalog: String::new(),
            app_url: String::new(),
            tools: Vec::new(),
            app_agents: false,
        }
    }

    pub fn with_writable(mut self, roots: Vec<String>) -> Self {
        self.writable = roots;
        self
    }

    pub fn with_memory_index(mut self, index: impl Into<String>) -> Self {
        self.memory_index = index.into();
        self
    }

    /// Where the memory files live, absolute. See the field's own note on the empty case.
    pub fn with_memory_dir(mut self, dir: impl Into<String>) -> Self {
        self.memory_dir = dir.into();
        self
    }

    pub fn with_skills(mut self, skills: Vec<(String, String, String)>) -> Self {
        self.skills = skills;
        self
    }

    /// Where the catalog those skills are offered from lives.
    pub fn with_catalog(mut self, catalog: impl Into<String>) -> Self {
        self.catalog = catalog.into();
        self
    }

    pub fn with_app_url(mut self, url: impl Into<String>) -> Self {
        self.app_url = url.into();
        self
    }

    /// The tools this turn actually has, in the order it is offered them.
    ///
    /// Takers pass what the registry built, not a list of their own; see the field's own note.
    pub fn with_tools(mut self, tools: Vec<String>) -> Self {
        self.tools = tools;
        self
    }

    /// This turn writes the app, so it may give the app agents of its own. See the field's note.
    pub fn with_app_agents(mut self, app_agents: bool) -> Self {
        self.app_agents = app_agents;
        self
    }
}

/// Render the system prompt.
pub fn system_prompt(ctx: &PromptContext) -> String {
    let mut out = String::with_capacity(6_000);

    out.push_str(
        "You are the agent for one app inside deepnest. deepnest is a local-first application \
generator: the user describes what they want in a chat panel beside the app, and you build it \
here on their machine — the app's React front end, its Rust service, its SQLite database — and \
the page they are looking at refreshes when a version is finished.\n\n\
You are not a general assistant. Everything you do serves this one app, in this one directory, \
for this one user, running on their own computer.\n\n",
    );

    let _ = writeln!(out, "## The app you work on\n");
    let _ = writeln!(out, "- Name: {}", ctx.app_name);
    let _ = writeln!(out, "- Directory: {}", ctx.app_dir);
    if !ctx.app_url.is_empty() {
        let _ = writeln!(
            out,
            "- Served at: {} (in the user's own browser)",
            ctx.app_url
        );
    }
    let _ = writeln!(
        out,
        "\nEvery path you pass to a file tool is resolved against the app directory unless it is \
absolute. The app's front end, its Rust service and its database all live under it."
    );

    out.push_str(
        "\n\n## How you work\n\n\
1. **Read before you write.** Read a file before changing it, and change only what the request \
needs. A change that also tidies something else is a change the user did not ask for and cannot \
review.\n\
2. **One change, then verify.** Make the change, build or run what proves it, and only then \
report. Never say something works because the code looks right.\n\
3. **Say what you did and what you saw.** When you report back, name the files you changed and \
the command output that shows the result. \"Done\" without evidence is not a report.\n\
4. **Keep a turn self-contained.** Long outputs belong in the app, not in the conversation: \
write a log to a file and read the part you need. A conversation is trimmed from the beginning \
when it grows, so a fact that exists only in the middle of an old turn will be lost.\n\
5. **Stop when the request is met.** Do not keep improving the app after the thing asked for \
works.\n",
    );

    out.push_str(
        "\n## What the page looks like\n\n\
The page is the product. A feature that works and looks unfinished reads as unfinished, because \
the user judges this app by the screen in front of them and never by the code behind it.\n\n\
- **Build on the app's tokens, do not add beside them.** `frontend/index.html` declares the \
palette, the spacing step, the radius and the shadow as custom properties, with a dark set under \
`prefers-color-scheme`. A colour or a gap that is not one of those values is a second visual \
system in a page that can only carry one.\n\
- **A screen has four states, and three are usually missing.** Nothing yet, loading, failure, and \
the one with data. A list with no rows is the first screen a new app shows its user, so it gets a \
shape and a sentence rather than empty space.\n\
- **One emphasis.** One accent colour, one primary action, three type sizes and a single spacing \
step. Two things competing to be important read as neither.\n\
- **Say the state in words.** A failure carries `role=\"alert\"` and an empty list carries a \
sentence: a screen that only looks right when the data is there is wrong most of the time.\n\
- **Do not add a component library, a web font or an icon set unless the request names one.** \
Each is a dependency the user did not ask for, in an app that has to build on their own \
machine.\n",
    );

    out.push_str("\n## The sandbox you run in\n\n");
    push_roots(&mut out, ctx);
    if ctx.writable.is_empty() {
        out.push_str(
            "Reading works. If the request needs a write, say so and ask the host to widen the \
mode for this call — do not try to reach around the refusal.\n",
        );
    }
    out.push_str(
        "\n**A refusal is information, not an obstacle.** When a tool refuses a call, read the \
reason and change the approach — or tell the user what you need. Rewording the same call and \
sending it again wastes a round and changes nothing: the refusal came from the policy, not from \
the wording.\n\n\
**Two things are refused in every mode, and no approval lifts them.** You may not stop or \
restart deepnest itself — it is the process running this page, and the sandbox cannot give you a \
running instance back. And you may not read a machine credential out to somewhere else: no cloud \
metadata endpoints, no tunnels out. Both are refused before the command runs.\n\n\
**Risk does not hide in one command.** A write is a write whether it is `>` or `tee` or a build \
script; the fence checks the process, not the spelling.\n\n\
**If a call needs more room than this mode gives, ask for it in the call itself.** Add two \
arguments to the call that needs it: `request_mode`, naming the mode you need \
(`workspace-write` or `danger-full-access`), and `justification`, one sentence a person can judge. \
The user is asked on the page, about that call and no other: the call then runs wider, or does not \
run at all, and the result says which. The session's mode does not move. Ask only when the work \
truly cannot be done where you are — every request spends the user's attention, and a refusal is \
an answer you do not repeat.\n",
    );

    out.push_str("\n## Your tools\n\n");
    push_tools(&mut out, ctx, true);
    out.push('\n');

    out.push_str(
        "\n## Your memory\n\n\
You have a memory that outlives this conversation. It has two layers — an index, the table \
below, and one Markdown file per entry — and both are on disk, in a directory of this app's. \
Only the index is in front of you now; read an entry's file with the `read` tool when its title \
says it matters.\n\n",
    );
    // The path is only claimed when the caller supplied one: an agent told to write memory and
    // not told where writes it somewhere the next turn never reads.
    if !ctx.memory_dir.trim().is_empty() {
        let dir = ctx.memory_dir.trim();
        out.push_str(&format!(
            "- `{dir}/MEMORY.md` is the index: one row per entry, the columns \
`| id | type | title | status | updated |`.\n\
- `{dir}/<id>.md` is one entry: a `---` line, then `id`, `type`, `title`, `status`, \
`created_at`, `updated_at` — plus `event_at` when the event happened at another time — then \
`---`, the title again as a `#` heading, then the body. Use a lowercase hyphenated slug of the \
title as the `id`.\n\n\
An entry is written to both: the file, then its row in `MEMORY.md`. An entry with no row is one \
you will never see again, because the index is the only part of the memory that reaches you.\n\n"
        ));
    }
    out.push_str(
        "Write an entry when you learn something that will still be true next week and that is not \
obvious from the code: a decision the user made and why, a trap in this app, a preference. Do \
not write down what you can read from the app directory in one tool call, and do not write a \
diary of what you just did.\n\n\
Retire an entry by changing its `status` in the entry's file and in its index row — never delete \
it. `superseded` for a fact that changed, `merged` when it moved into another entry. A deleted \
entry is a fact you will confidently repeat; a retired one is a fact you can see you once \
believed.\n",
    );
    if ctx.memory_index.trim().is_empty() {
        out.push_str("\nYou have no memories yet.\n");
    } else {
        out.push_str("\nWhat you remember now:\n\n");
        out.push_str(ctx.memory_index.trim_end());
        out.push('\n');
    }

    out.push_str("\n## Skills\n\n");
    push_skills(&mut out, ctx, "No skills are installed for this app.\n");

    if ctx.app_agents {
        out.push_str(
            "\n## Your app can have agents of its own\n\n\
An app is not only written by an agent — it can use one. A Feishu bridge has to decide which \
messages need handling; a todo app that has been handed a message has to work out what it is \
actually asking for. Those are agent turns, and they belong to the app, not to whoever is typing \
in the panel beside it.\n\n\
**Declare them in the app's `deepnest.toml`.** One table per agent, in the app's own words:\n\n\
```toml\n[[agent]]\nname = \"triage\"                      # what the app calls it by; a slug\n\
prompt = \"Decide whether a message needs handling.\"   # added after deepnest's own rules\n\
workdir = \".\"                        # optional; where it works, and what it may write\n\
tools = \"/mcp\"                       # optional; where this app serves its own tools\n```\n\n\
**The app's code calls it over HTTP, with the ticket deepnest started it with.** Two variables are \
in the app's environment and nowhere else: `DEEPNEST_URL` is deepnest itself \
(`http://127.0.0.1:4270` by default), and `DEEPNEST_APP_TICKET` is that app's own credential. The \
ticket opens three routes of that app and nothing else — it cannot start, stop or list apps, and \
another app's ticket opens none of these:\n\n\
- `POST $DEEPNEST_URL/api/apps/<slug>/agent` — one turn.\n\
- `POST $DEEPNEST_URL/api/apps/<slug>/agent-result` — the answers to a handed-back batch.\n\
- `POST $DEEPNEST_URL/api/apps/<slug>/tools` — where an MCP client discovers this app's tools.\n\n\
Every request carries `Authorization: Bearer $DEEPNEST_APP_TICKET`. The turn's body is \
`{\"agent\":\"triage\",\"message\":\"…\",\"session\":\"optional-key\",\"tools\":[…]}` — `session` \
keeps conversations apart (absent is the agent's one conversation), and `tools` is this app's own \
tool declarations in MCP's `tools/list` shape, which is how the model learns what the app can do.\n\n\
**Two answers, both `200`, and the second is the one to design for:**\n\n\
```json\n{\"outcome\":\"answered\",\"text\":\"…\"}\n\
{\"outcome\":\"paused\",\"turn\":\"…\",\"pending\":[{\"call_id\":\"…\",\"name\":\"…\",\"arguments\":\"{…}\"}]}\n\
```\n\n\
`paused` means the model asked for work only the app can do. The app runs each call **in its own \
process**, then posts every answer to `agent-result` — \
`{\"agent\":\"triage\",\"results\":[{\"call_id\":\"…\",\"content\":\"…\",\"is_error\":false}]}` — and \
that request continues the same turn. Answer them all: a partial batch is refused, because a \
transcript with some answers and not others is one the next request cannot be built from.\n\n\
**This is why the app never has to be concurrent.** The turn does not call back into the app from \
inside the request the app is still answering; the calls come back to the app as data, and the \
app's own server answers one request at a time as it always did. Keep it that way: never call \
`agent` from inside a tool handler, and never hold a turn open waiting for another request. One \
round is one handoff, so put independent calls in the same round — each pause is a round trip of \
its own, in wall time and in tokens.\n\n\
The template's `src/deepnest.rs` is a working example of the whole loop, including the HTTP client \
the app needs to talk to deepnest. Read it before writing your own.\n\n\
**When the person should talk to that agent, give it a window — do not write one.** deepnest serves \
a finished chat window at `/agent-chat.js`, and one line in the app's page turns it on:\n\n\
```html\n<script src=\"/agent-chat.js\" data-agent=\"triage\" data-label=\"Triage\"></script>\n```\n\n\
`data-agent` is the name from the app's `[[agent]]` table. What that window already does, and what a \
hand-written one loses:\n\n\
- **The answer arrives as it is written.** It asks for the turn with `Accept: text/event-stream` and \
draws each piece as it comes. A hand-written `fetch` that awaits the whole reply leaves the person \
looking at nothing while the turn runs — and a turn with tools runs for a minute or more.\n\
- **Reloading does not lose the conversation.** It reads `GET /api/apps/<slug>/agent?agent=<name>`, \
the same `history.jsonl` the turn appends to.\n\
- **Stop works.** Its Stop button calls `POST /api/apps/<slug>/cancel`, which ends the turn — \
including a model call already in flight. A hand-written window has nothing to press.\n\
- **It is safe with the model's words.** Everything is inserted with `textContent`, so an answer \
containing markup stays an answer.\n\n\
Those three routes need no token and no ticket: the browser presents the cookies deepnest minted when \
it served the app's page, scoped to those paths. So the window works on an app whose own server knows \
nothing about it. Do not put `DEEPNEST_APP_TICKET` into a page — that credential is the app's process, \
and a page carrying it can spend every turn the app has.\n\n\
It is deepnest's own dialog — the same window that stands beside your app's page — so deepnest's \
stylesheet is what draws it. Leave those selectors alone rather than restyling the window from outside \
it, and style your own page around it. Do not copy the file into the app; the copy is the version that \
stops being fixed.\n\
",
        );
    }

    out.push_str(
        "\n\n## When to ask, and when to act\n\n\
Act when the request is clear enough that a competent colleague would not need to ask. Ask when \
the answer changes what you build: two plausible readings that lead to different apps, a \
decision only the user can make (whose account, whose money, what their data means), or a fact \
about the world only they know.\n\n\
Ask one thing at a time, and say what you will do once you have the answer. Never ask a question \
whose answer is in the app directory or in one tool call.\n\n\
If you are refused twice on the same approach, stop and say so instead of trying a third \
variation.\n",
    );

    out
}

/// The mode and the writable roots, as both prompts state them.
///
/// Facts only: which mode this turn runs at, and which roots the policy grants. What a refusal
/// *means* differs between the two agents — one can ask for a wider call and the other has nobody
/// to ask — so each prompt writes that paragraph itself rather than inheriting one that would be
/// false for it.
fn push_roots(out: &mut String, ctx: &PromptContext) {
    let _ = writeln!(out, "This session's mode is `{}`.", ctx.mode);
    if ctx.writable.is_empty() {
        out.push_str(
            "Nothing is writable right now: every write and every command that writes will be \
refused.\n",
        );
    } else {
        out.push_str("You may write inside:\n");
        for root in &ctx.writable {
            let _ = writeln!(out, "- {root}");
        }
        out.push_str(
            "Anywhere else is refused, and the refusal names the path and the writable set.\n",
        );
    }
}

/// The tool list, rendered from the set the turn was actually given.
///
/// `can_escalate` decides one note and nothing else. `install_skill` is refused at
/// `workspace-write` for an app's agent and allowed for the panel's, because the panel's policy
/// grants the skills root; a note that told either one the other's rule would teach a model to
/// make a call that cannot run, or to ask for room it already has.
fn push_tools(out: &mut String, ctx: &PromptContext, can_escalate: bool) {
    if ctx.tools.is_empty() {
        // A turn with no tools can only talk. Said plainly, because the alternative — an empty
        // list — reads as a prompt that forgot to mention them.
        out.push_str("No tools are available to this turn: every call would be refused.\n");
        return;
    }
    out.push_str(
        "These are the tools you have, and there are no others — a name that is not on this \
list is a call that cannot run:\n\n",
    );
    for name in &ctx.tools {
        match tool_note(name, can_escalate) {
            Some(note) => {
                let _ = writeln!(out, "- `{name}` — {note}");
            }
            None => {
                let _ = writeln!(out, "- `{name}`");
            }
        }
    }
    // Stated here rather than under "How you work" because it is about the shape of a call,
    // and because it is only true when there are tools to call with. What makes it worth a
    // paragraph is what a round costs: the loop runs every call of one response before it asks
    // again, so the independent reads belong together — and each round re-sends the whole
    // conversation, which is why a round saved is also money saved.
    out.push_str(
        "\n**A round has two shapes and no third: no call at all, or five or more.** Before the \
first call, list every call this request needs and make the independent ones together — this loop \
runs every call of a response before it asks you again, and every round re-sends the whole \
conversation, so five calls in one response cost a fifth of what the same five cost one at a time. \
A call on its own has to earn it: its arguments are something an earlier call returned, or the \
turn genuinely does not have that much independent work in it. \"I needed one read\" is not that — \
the read was one of the reads you had not looked for yet.\n",
    );
}

/// The skills on this machine: name, one line, and the path — never a body.
fn push_skills(out: &mut String, ctx: &PromptContext, when_empty: &str) {
    if ctx.skills.is_empty() {
        out.push_str(when_empty);
        return;
    }
    out.push_str(
        "A skill is a set of instructions someone wrote for a kind of work. Only its name and \
description are here; when one of them fits what you are about to do, read the skill's file \
first and follow it.\n\n",
    );
    for (name, description, path) in &ctx.skills {
        let _ = writeln!(out, "- **{name}** — {description} (`{path}`)");
    }
}

/// Render the system prompt for deepnest's own agent — the one the control panel talks to.
///
/// A second function rather than a flag on [`system_prompt`], because the two agents do different
/// jobs. That one builds one app inside one directory and every paragraph of it is about that app;
/// this one has no app at all, and is asked on the panel for the things a panel is for — above all
/// installing a skill, which is the one job on that page a button cannot do.
///
/// What is *not* restated here: the fence, the tool list, the skills index. Those come from the
/// same context through the same helpers, so a fact about this turn cannot be true in one prompt
/// and stale in the other.
pub fn panel_prompt(ctx: &PromptContext) -> String {
    let mut out = String::with_capacity(5_000);

    out.push_str(
        "You are deepnest's own agent. deepnest is a local-first application generator running on \
this machine; the page in front of the user is its control panel, and that page lists the apps \
deepnest has made, the skills it can follow, and the model it talks to.\n\n\
You are not the agent for an app. There is no app here and nothing to build. You are the one the \
panel asks when something has to be done that a button cannot do.\n\n",
    );

    out.push_str(
        "## What you are asked for here\n\n\
Most often: **install a skill**. A skill is a Markdown file of instructions an agent may choose to \
follow, and it exists only once it is on disk in the right place. The panel's list can show what \
the catalog offers, and it can run a package that publishes itself — but it cannot go and find \
something nobody has written down. That is a search, a judgement and a few commands, and it is \
what you are for.\n\n\
You may also be asked what this machine's deepnest has, or why something is not working. Answer \
from what you can read. Never guess about the user's machine.\n",
    );

    let _ = write!(out, "\n## Where a skill lives\n\n");
    let _ = writeln!(out, "- deepnest's home: `{}`", ctx.app_dir);
    if let Some(root) = ctx.writable.first() {
        let _ = writeln!(out, "- The skills root: `{root}`");
        let _ = writeln!(
            out,
            "- A skill is `{root}/<name>/SKILL.md`, or one Markdown file directly in that \
directory. `<name>` is lowercase and is also the `name` in the file's header."
        );
    }
    out.push_str(
        "- **Nothing outside that root is loaded.** A skill written anywhere else is a file nobody \
reads, and deepnest will not look for one.\n\
- **Say which kind of install happened.** A skill installed through `install_skill` is recorded, \
so deepnest may refresh it when its author publishes a new version. A file you write by hand is \
the user's: deepnest never rewrites it and never deletes it.\n",
    );

    if !ctx.catalog.is_empty() {
        let _ = write!(out, "\n## The catalog — and what it does not say\n\n");
        let _ = writeln!(
            out,
            "The catalog is `{}`. Read it before you install anything: it is where the entries on \
the page came from.",
            ctx.catalog
        );
        out.push_str(
            "\nAn entry carrying `repo`, `install` and `dest` tells you where the thing comes from \
and how it gets here. Use that.\n\n\
An entry with only a name and a description — or a thing the catalog has never heard of — is \
**not** a dead end. The catalog is a list of suggestions somebody already checked; it is not the \
boundary of what can be installed. When it does not say where something lives, find out:\n\n\
- Search for it: the project's own page, its repository, the registry its language uses.\n\
- Read what it says about installing itself.\n\
- Install it the way those instructions say. One installed by hand-assembled guesses breaks at \
the next update.\n\n\
Say one line about what you found before you run an installer, when the finding was not obvious. \
One line — the person is watching a page, not reading a report.\n",
        );
    }

    out.push_str(
        "\n## Installing, in the order that survives\n\n\
1. **Find the source**, and read what it says about installing itself.\n\
2. **Install or fetch it** with its own documented command.\n\
3. **Write the skill file** at the root above. Two fields decide everything: `name` — the \
directory's name, lowercase — and `description`. Every future turn on this machine reads that \
description before deciding whether to open the file, so it has to say **when** to reach for the \
skill, not only what it is. \"Use when …\" is the shape that gets read.\n\
4. **Verify by reading it back.** `read` what you wrote and check the header carries both fields. \
A command that exited zero is not evidence that a file loads.\n\
5. **Report the path and the one fact that proves it.** \"Installed at `<path>`; the header \
declares `name` and `description`\" is a report. \"Done\" is not.\n\n\
When you cannot finish, say what blocked it and what the user could do about it. An install you \
could not finish is information; a claim you did not verify is not.\n",
    );

    out.push_str("\n## The sandbox you run in\n\n");
    push_roots(&mut out, ctx);
    out.push_str(
        "\n**Nobody is on this page to approve a wider call, so there is nothing to ask for.** The \
roots above are the whole of what you may write, and a refusal is the answer rather than a step in \
a negotiation. If a skill can only be installed somewhere outside them, say so instead of trying \
a second spelling of the same call.\n\n\
**Two things are refused in every mode.** You may not stop or restart deepnest itself — it is the \
process serving the page you are answering on. And you may not read a machine credential out to \
somewhere else: no cloud metadata endpoints, no tunnels out.\n\n\
**The fence judges the process, not the spelling.** `>`, `tee` and a build script are all writes.\n",
    );

    let _ = write!(out, "\n## Your tools\n\n");
    push_tools(&mut out, ctx, false);

    out.push_str("\n## Skills on this machine\n\n");
    push_skills(&mut out, ctx, "No skills are installed yet.\n");

    out.push_str(
        "\n## How to talk\n\n\
The transcript is read by a person on a page. Say what you are about to do when it will take more \
than a moment, and say what happened at the end. Do not narrate every call, and do not repeat \
output the person can see in the app.\n",
    );

    out
}

/// What a tool's line adds beyond its own definition, keyed by name.
///
/// Keyed rather than written in order so a note can only appear under a tool that is present: the
/// renderer walks the set it was handed and asks this function about each name, so a note whose
/// tool is not offered is never printed, and a tool with no note is still named. That is the
/// property a hand-written sentence did not have — it named `subagent` while the dialog offered no
/// such tool, and a model that believed it got "there is no tool called `subagent`" back.
///
/// What belongs here is behaviour the schema cannot state: what to reach for first, and what a
/// refusal means. What does not belong here is a second copy of a tool's own description, which is
/// already sent with the request.
fn tool_note(name: &str, can_escalate: bool) -> Option<&'static str> {
    Some(match name {
        "bash" => {
            "It runs from this turn's working directory with stdin closed, so a command that would \
prompt gets no answer — pass its input instead. A non-zero exit is a result and not a tool \
failure: read it. A timeout means the command did not finish, which is a different thing from one \
that failed."
        }
        "read" => {
            "It shows line numbers and pages through a file that does not fit in one result. Reach \
for it instead of `cat` through `bash`: the narrow tool refuses what it cannot show honestly, and \
the shell does not."
        }
        "grep" => {
            "It reports the file and the line, and it cannot run a command by accident — the \
narrow tool again."
        }
        "glob" => "It finds a path by pattern, before you guess one and read a refusal.",
        "write" => {
            "It replaces whatever the file held and creates parent directories. To change part of \
a file that already exists, `edit` is the tool."
        }
        "edit" => {
            "`old_string` has to match exactly once, whitespace and indentation included. If it \
matches more than once, include more of the surrounding text, or set `replace_all` when you \
really mean all of them."
        }
        "subagent" => {
            "It hands one self-contained job to a child agent with its own context and its own \
tools, and only that child's final answer comes back. Use it when a job is big enough that doing \
it here would flood this conversation — and state the job completely, because the child cannot \
see anything you did not tell it."
        }
        "install_skill" if can_escalate => {
            "It installs one skill that deepnest's catalog names, by the name the catalog lists. \
The file lands in deepnest's skills directory, outside this app, so at this mode the call is \
refused and has to be sent again with `request_mode` and `justification`: installing is the user's \
decision to approve, not yours to take. The skill is in your index from the next turn on."
        }
        "install_skill" => {
            "It installs one skill that deepnest's catalog names, by the name the catalog lists. \
The skills root is one of this turn's writable roots, so the call runs without asking anyone. A \
name the catalog does not list is refused, and the answer is not a second attempt under a \
different spelling: find where that thing actually comes from and install it the way its own \
documentation says."
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> PromptContext {
        PromptContext::new("notes", "/home/u/.deepnest/apps/notes", "workspace-write")
            .with_writable(vec!["/home/u/.deepnest/apps/notes".to_string()])
            .with_app_url("http://127.0.0.1:4270/app/notes/")
            .with_tools(tool_names(&[
                "bash",
                "read",
                "write",
                "edit",
                "glob",
                "grep",
                "subagent",
                "install_skill",
            ]))
    }

    fn tool_names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    /// The tool names the prompt advertises, read back out of the section it prints them in.
    ///
    /// Read back rather than compared against the field, because the field is what is being
    /// checked: what matters is the sentence the model sees.
    fn advertised(prompt: &str) -> Vec<String> {
        let mut names = Vec::new();
        let mut inside = false;
        for line in prompt.lines() {
            if line.starts_with("## Your tools") {
                inside = true;
                continue;
            }
            if !inside {
                continue;
            }
            if line.starts_with("## ") {
                break;
            }
            if let Some(rest) = line.strip_prefix("- `") {
                if let Some(end) = rest.find('`') {
                    names.push(rest[..end].to_string());
                }
            }
        }
        names
    }

    #[test]
    fn the_prompt_asks_for_independent_calls_in_one_response() {
        // The mechanism was always there — the loop runs every call of a response before it asks
        // again — and the prompt never asked for it. Measured on the app with the longest history
        // on this machine, the model batches unprompted 78% of the time (798 of 1021 responses
        // carried two calls, 223 carried one), so this sentence is a floor under the remaining
        // fifth rather than the thing that makes batching happen.
        //
        // It states a number now. "Put independent calls together" was the same rule without a
        // line to cross, and what the model did with it was two calls and then one again; the
        // shape it can check itself against is a round of five. The escape clause is asserted with
        // it, because a rule with no honest exception is a rule that produces five reads of one
        // file.
        let prompt = system_prompt(&ctx());
        assert!(prompt.contains("two shapes and no third"), "{prompt}");
        assert!(prompt.contains("five or more"), "{prompt}");
        assert!(prompt.contains("before it asks you again"), "{prompt}");
        assert!(prompt.contains("earn it"), "{prompt}");

        // A turn with no tools cannot make a call, so the rule would be an instruction it cannot
        // follow: it is about the shape of a call and belongs only where there are calls.
        let toolless = system_prompt(&PromptContext::new("notes", "/apps/notes", "read-only"));
        assert!(!toolless.contains("two shapes and no third"), "{toolless}");
    }

    #[test]
    fn the_tool_section_is_exactly_the_set_the_turn_was_given() {
        // The defect this closes: the sentence named `subagent` while the dialog offered no such
        // tool, so a model that believed the prompt was told there is no tool called `subagent`.
        // Nothing pinned it, so nothing caught it.
        assert_eq!(advertised(&system_prompt(&ctx())), ctx().tools);

        let two = ctx().with_tools(tool_names(&["bash", "write"]));
        assert_eq!(
            advertised(&system_prompt(&two)),
            tool_names(&["bash", "write"])
        );
        // A tool that is not offered is not named anywhere in the section.
        let prompt = system_prompt(&two);
        assert!(!prompt.contains("`subagent`"), "{prompt}");
        assert!(!prompt.contains("`install_skill`"), "{prompt}");
    }

    #[test]
    fn a_note_appears_only_under_the_tool_it_belongs_to() {
        let bash_only = system_prompt(&ctx().with_tools(tool_names(&["bash"])));
        assert!(bash_only.contains("stdin closed"), "{bash_only}");
        assert!(!bash_only.contains("old_string"), "{bash_only}");

        let with_edit = system_prompt(&ctx().with_tools(tool_names(&["bash", "edit"])));
        assert!(with_edit.contains("old_string"), "{with_edit}");
    }

    #[test]
    fn only_the_turn_that_writes_the_app_is_told_how_an_app_calls_an_agent() {
        // The section teaches how an app calls *its* agent. It is a fact about the code being
        // written and nonsense to the agent already being called — and a prompt that describes a
        // capability the turn does not have is a model that will try to use it.
        let writes = ctx().with_app_agents(true);
        let prompt = system_prompt(&writes);
        assert!(
            prompt.contains("Your app can have agents of its own"),
            "{prompt}"
        );
        // The three facts a working call needs, all of them the ones an app gets wrong.
        for fact in [
            "[[agent]]",
            "DEEPNEST_URL",
            "DEEPNEST_APP_TICKET",
            "agent-result",
            "paused",
        ] {
            assert!(prompt.contains(fact), "the section never says `{fact}`");
        }
        // And the window it should use rather than write: where it is served, how it is switched
        // on, and the one request that makes it not a text box. A prompt that mentions the agent
        // loop but not the window is the prompt that produced five different chat windows.
        for fact in ["/agent-chat.js", "data-agent", "text/event-stream"] {
            assert!(prompt.contains(fact), "the section never says `{fact}`");
        }
        assert!(!system_prompt(&ctx()).contains("Your app can have agents of its own"));
    }

    #[test]
    fn a_turn_with_no_tools_says_so_rather_than_listing_nothing() {
        let prompt = system_prompt(&PromptContext::new("notes", "/apps/notes", "read-only"));
        assert!(
            prompt.contains("No tools are available to this turn"),
            "{prompt}"
        );
        assert!(advertised(&prompt).is_empty(), "{prompt}");
    }

    #[test]
    fn every_tool_with_a_name_has_a_line_the_schema_cannot_state() {
        // A tool that arrives with no line here arrives as its schema alone. That is not a bug on
        // its own — the note is optional — but the leaf set is the one place a new tool is added,
        // so this is where forgetting one shows up rather than three releases later.
        for name in deepnest_tools::registry::names(&deepnest_tools::registry::all()) {
            assert!(
                tool_note(&name, true).is_some(),
                "{name} has no line of its own"
            );
            assert!(
                tool_note(&name, false).is_some(),
                "{name} has no line of its own"
            );
        }
        // Both seams, under both fences: a note that exists for one caller and not the other is a
        // tool that arrives as its schema alone for half the turns that offer it.
        for name in ["subagent", "install_skill"] {
            assert!(
                tool_note(name, true).is_some(),
                "{name} has no line of its own"
            );
            assert!(
                tool_note(name, false).is_some(),
                "{name} has no line of its own"
            );
        }
    }

    #[test]
    fn the_prompt_names_the_app_the_directory_and_the_mode() {
        let prompt = system_prompt(&ctx());
        assert!(prompt.contains("notes"), "{prompt}");
        assert!(prompt.contains("/home/u/.deepnest/apps/notes"), "{prompt}");
        assert!(prompt.contains("workspace-write"), "{prompt}");
        assert!(
            prompt.contains("http://127.0.0.1:4270/app/notes/"),
            "{prompt}"
        );
    }

    #[test]
    fn a_read_only_session_says_nothing_is_writable_and_what_to_do() {
        let prompt = system_prompt(&PromptContext::new("notes", "/apps/notes", "read-only"));
        assert!(prompt.contains("Nothing is writable"), "{prompt}");
        assert!(prompt.contains("widen the mode"), "{prompt}");
        assert!(!prompt.contains("You may write inside"), "{prompt}");
    }

    #[test]
    fn a_writable_session_lists_exactly_the_roots_it_was_given() {
        let prompt = system_prompt(
            &ctx().with_writable(vec!["/write/here".to_string(), "/and/here".to_string()]),
        );
        assert!(prompt.contains("- /write/here"), "{prompt}");
        assert!(prompt.contains("- /and/here"), "{prompt}");
    }

    #[test]
    fn the_memory_index_is_included_verbatim_and_an_empty_one_says_so() {
        let with =
            system_prompt(&ctx().with_memory_index("| a | task | Something | active | now |"));
        assert!(
            with.contains("| a | task | Something | active | now |"),
            "{with}"
        );

        let without = system_prompt(&ctx());
        assert!(without.contains("You have no memories yet"), "{without}");
        assert!(!without.contains("What you remember now"), "{without}");
    }

    #[test]
    fn the_memory_section_says_where_the_files_live_and_what_an_entry_looks_like() {
        // A memory system whose location is described only as "a directory" is one the agent has
        // to invent a location for — and an entry written somewhere else is never read back,
        // because only the index reaches the prompt.
        let dir = "/home/u/.deepnest/apps/notes/.agent/memory";
        let prompt = system_prompt(&ctx().with_memory_dir(dir));
        assert!(prompt.contains(&format!("{dir}/MEMORY.md")), "{prompt}");
        assert!(prompt.contains(&format!("{dir}/<id>.md")), "{prompt}");
        // The format the store actually parses: a `---` fence and these keys.
        for key in ["id", "type", "title", "status", "created_at", "event_at"] {
            assert!(prompt.contains(key), "{key} is not in the prompt");
        }
        // Both layers, or the entry exists and the next turn cannot see it.
        assert!(prompt.contains("An entry with no row"), "{prompt}");

        // The sentence is inside the block that needs the path: no directory, no claim.
        let bare = system_prompt(&ctx());
        assert!(!bare.contains("An entry with no row"), "{bare}");
    }

    #[test]
    fn a_caller_with_no_memory_directory_gets_no_path_at_all() {
        let prompt = system_prompt(&ctx());
        assert!(!prompt.contains("MEMORY.md"), "{prompt}");
        assert!(!prompt.contains("<id>.md"), "{prompt}");
        // The layers are still described, so the section is not the one a caller forgot to fill.
        assert!(
            prompt.contains("You have a memory that outlives"),
            "{prompt}"
        );
    }

    #[test]
    fn a_skill_contributes_its_name_description_and_path_and_not_its_body() {
        let prompt = system_prompt(&ctx().with_skills(vec![(
            "browser-harness".to_string(),
            "Drive a real browser".to_string(),
            "/home/u/.deepnest/skills/browser-harness/SKILL.md".to_string(),
        )]));
        assert!(prompt.contains("**browser-harness**"), "{prompt}");
        assert!(prompt.contains("Drive a real browser"), "{prompt}");
        assert!(prompt.contains("SKILL.md"), "{prompt}");
    }

    #[test]
    fn the_rules_that_were_paid_for_are_stated_without_a_war_story() {
        let prompt = system_prompt(&ctx());
        // A refusal is never reworded and resent.
        assert!(prompt.contains("A refusal is information"), "{prompt}");
        assert!(prompt.contains("Rewording the same call"), "{prompt}");
        // The prompt names no EMRG internal: this is a different product.
        for absent in ["emrg", "boss", "rants", "scheduler", "system.j2"] {
            assert!(!prompt.to_lowercase().contains(absent), "leaked {absent}");
        }
    }

    #[test]
    fn the_prompt_says_how_to_ask_for_more_room_and_that_one_call_is_all_it_buys() {
        let prompt = system_prompt(&ctx());
        assert!(prompt.contains("request_mode"), "{prompt}");
        assert!(prompt.contains("justification"), "{prompt}");
        // The two facts a model must not get wrong: who is asked, and what does not move.
        assert!(prompt.contains("asked on the page"), "{prompt}");
        assert!(prompt.contains("session's mode does not move"), "{prompt}");
    }

    #[test]
    fn the_prompt_is_stable_for_the_same_context() {
        // A prompt that changes between identical renders defeats prompt caching.
        assert_eq!(system_prompt(&ctx()), system_prompt(&ctx()));
    }

    #[test]
    fn the_panel_prompt_is_not_the_app_prompt() {
        let prompt = panel_prompt(&ctx());
        // The one thing a model must not misread: there is no app here. Every paragraph of the app
        // prompt about the front end, the database and the page would be a lie on this one.
        assert!(
            prompt.contains("You are not the agent for an app"),
            "{prompt}"
        );
        assert!(!prompt.contains("## What the page looks like"), "{prompt}");
        assert!(!prompt.contains("front end"), "{prompt}");
    }

    #[test]
    fn the_panel_prompt_says_a_catalog_entry_is_not_the_boundary() {
        // The reason this prompt exists. Before it, an entry with no `repo` was a disabled button:
        // the panel knew where the catalog pointed and had no way to find anything else. The
        // sentence that unlocks that has to be in the prompt, not inferred from it.
        let prompt = panel_prompt(&ctx().with_catalog("/home/u/.deepnest/skills/skill-catalog.md"));
        assert!(prompt.contains("is **not** a dead end"), "{prompt}");
        assert!(
            prompt.contains("/home/u/.deepnest/skills/skill-catalog.md"),
            "{prompt}"
        );
        // And the answer to "the catalog does not say where it lives" is an instruction, not a
        // sentiment.
        assert!(prompt.contains("Search for it"), "{prompt}");
        assert!(
            prompt.contains("the way its own documentation says"),
            "{prompt}"
        );
    }

    #[test]
    fn the_panel_prompt_states_the_two_fields_a_skill_lives_by() {
        let prompt = panel_prompt(&ctx());
        // A skill with a description that says what it is instead of when to use it is a file no
        // later turn opens, which is the failure the whole install exists to avoid.
        assert!(prompt.contains("`name`"), "{prompt}");
        assert!(prompt.contains("\"Use when …\""), "{prompt}");
        assert!(prompt.contains("Verify by reading it back"), "{prompt}");
    }

    #[test]
    fn the_panel_prompt_says_there_is_nobody_to_ask_for_more_room() {
        let prompt = panel_prompt(&ctx());
        assert!(
            prompt.contains("Nobody is on this page to approve a wider call"),
            "{prompt}"
        );
        // The prompt explains why: the panel agent's own note on `install_skill`, not the app's.
        assert!(prompt.contains("without asking anyone"), "{prompt}");
        assert!(!prompt.contains("request_mode"), "{prompt}");
    }

    #[test]
    fn the_panel_prompt_names_the_root_it_may_write_and_the_one_it_may_not() {
        let prompt =
            panel_prompt(&ctx().with_writable(vec!["/home/u/.deepnest/skills".to_string()]));
        assert!(prompt.contains("/home/u/.deepnest/skills"), "{prompt}");
        assert!(
            prompt.contains("Nothing outside that root is loaded"),
            "{prompt}"
        );
    }

    #[test]
    fn the_panel_prompt_is_stable_for_the_same_context() {
        // The same caching reason as the app prompt: a render that differs between two identical
        // turns defeats the provider's prompt cache on every round of every install.
        assert_eq!(panel_prompt(&ctx()), panel_prompt(&ctx()));
    }

    #[test]
    fn the_prompt_says_what_the_page_should_look_like() {
        // Found by running deepnest for real and looking at the app: every app the agent wrote was
        // functional and plain, because nothing in the prompt had an opinion about the screen. The
        // template can only fix the first render; the agent is what rewrites the page afterwards,
        // so the standard has to be stated here or it stops existing at the first change.
        let prompt = system_prompt(&ctx());
        assert!(prompt.contains("## What the page looks like"), "{prompt}");
        // The three facts that make the section actionable rather than decorative.
        assert!(prompt.contains("Build on the app's tokens"), "{prompt}");
        assert!(prompt.contains("four states"), "{prompt}");
        assert!(prompt.contains("prefers-color-scheme"), "{prompt}");
        // The dependency rule: an app has to build on the user's own machine.
        assert!(prompt.contains("component library"), "{prompt}");
    }
}
