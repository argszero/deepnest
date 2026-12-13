//! The control panel: what deepnest serves at `/`.
//!
//! `crates/deepnest` is the process. This crate is the page a person clicks in, and the rule it is
//! built to replaces the one the placeholder panel stated about itself: **a page that looked
//! finished and did nothing would be worse than one that states the truth**. So the page carries
//! only what is true — the model endpoint that is configured or is not, the apps that are on disk
//! or why one could not be used — and every button it offers is a route the server has.
//!
//! ## Why the token is in the page
//!
//! The API is behind the control token, and a browser opening `http://127.0.0.1:4270/` does not
//! have one. So the page carries it in a `<meta>` element its own script reads. That is safe for a
//! reason worth writing down rather than assuming:
//!
//! - The page is served with no CORS headers, so a script on another origin can *send* a request
//!   here but cannot read the answer — and the token only ever travels in a response body.
//! - `Host` is validated by the router, so a name rebound to `127.0.0.1` is a `403`, not this page.
//! - Anything already on this machine that could fetch the page could read
//!   `~/.deepnest/deepnest.token` directly. That file's `0600` mode protects *other users*; the
//!   panel asks the same machine for the same secret, so it lowers no bar that was not already
//!   there.
//!
//! The alternative was to make the user paste the token into a form. That puts the same secret in
//! a form field, in the browser's autofill, and in whatever a user does with "save password" — and
//! it makes the first thing deepnest asks for a trip to a terminal.
//!
//! ## Why the script and the stylesheet are separate files
//!
//! A policy of `script-src 'self'` is worth more than the convenience of an inline script: it means
//! a string that reaches the page from the filesystem — an app's name, a slug — cannot become code.
//! The token reaches the script through the DOM rather than through a `<script>` block for the same
//! reason.
//!
//! `style-src 'self'` buys the same thing one layer down, and the page pays for it the same way: no
//! `<style>` block, and no `style` attribute anywhere. Under `'unsafe-inline'` a name or a skill's
//! description that reached the markup could carry styling of its own; under `'self'` the only
//! styles that apply are the ones [`STYLE`] holds.
//!
//! ## What the page says without script
//!
//! The facts that cannot be fetched are rendered into the markup: the port, the endpoint state, how
//! many apps are on disk, and the skills the loader found. A reader with script off gets a page that
//! is true and slightly stale rather than a blank one, and a script that fails to load leaves
//! something readable behind.
//!
//! ## The app page's dialog
//!
//! This crate also owns the bytes of the floating dialog that `crates/gateway` injects into every
//! page an app answers ([`DIALOG_SCRIPT`], [`DIALOG_STYLE`]). The split is deliberate: the gateway
//! decides *where* the dialog goes and what policy it needs — that is rewriting, and it is the
//! gateway's job — while the ball itself is a page a person clicks in, which is this crate's.
//!
//! The dialog carries no token. The app's own script shares this origin, so a token written into an
//! app's page would be a token the app could read and spend; the panel's own token is safe in the
//! panel because the panel is deepnest's page and the app's is not. What it calls instead is two
//! routes, each paired with a cookie the server minted when it served this page and scoped to that
//! one path — `POST …/chat`, and `GET`/`POST …/escalation`.
//!
//! ## The widening request
//!
//! Escalation is one hop, per call, approved by a person (`host 19:03`), and this is the page that
//! person is looking at. A turn that needs more room than the session's mode stops inside the call
//! that needs it; the dialog polls the escalation route, shows the asked-for mode and the agent's
//! justification, and puts two buttons under it — **Allow for this call**, and **No**. The approval
//! is the audit record, so what it approved of is shown before it can be given, and the answer names
//! it back.
//!
//! Two properties are the reason it is built this way rather than as a permission the agent asks for
//! once: the buttons are the *only* place an answer comes from, so the page never answers on its own;
//! and the approval buys one call, so the panel's mode and the running session's mode are the same
//! before and after it.

/// Where the panel's script is served.
pub const SCRIPT_PATH: &str = "/panel.js";

/// Where the panel's stylesheet is served.
pub const STYLE_PATH: &str = "/panel.css";

/// The panel's stylesheet.
pub const STYLE: &str = include_str!("panel.css");

/// Where the app page's dialog script is served.
///
/// The pair below is what `deepnest_gateway::dialog` names in the markup it injects; this crate
/// holds the bytes, and `the_dialog_the_gateway_names_is_served_here` pins the two together.
pub const DIALOG_SCRIPT_PATH: &str = "/dialog.js";

/// Where the script the dialog puts into the app's frame is served.
///
/// A second script because it is a second document: the dialog cannot hear a key pressed inside the
/// frame, and the frame cannot reach the panel. Named here beside the dialog's own so the two paths
/// the router answers are stated in one place.
pub const DIALOG_FRAME_PATH: &str = "/dialog-frame.js";

/// Where the app page's dialog stylesheet is served.
pub const DIALOG_STYLE_PATH: &str = "/dialog.css";

/// The app page's dialog script.
pub const DIALOG_SCRIPT: &str = include_str!("dialog.js");

/// The script the dialog hands to the app's frame.
pub const DIALOG_FRAME_SCRIPT: &str = include_str!("dialog-frame.js");

/// The app page's dialog stylesheet.
pub const DIALOG_STYLE: &str = include_str!("dialog.css");

/// Where an app's own chat window is switched on.
///
/// One asset beside the panel's and the dialog's, and a different question: the dialog is deepnest
/// talking about the app, this is the app talking to an agent it declared. An app asks for it in
/// its own markup — one `<script>` line — so its path is a contract with every app the agent has
/// already written, which is why it is a constant here rather than a literal in a template.
pub const AGENT_CHAT_SCRIPT_PATH: &str = "/agent-chat.js";

/// What that line loads: an initializer, not a second window.
///
/// It names the app's agent and loads [`DIALOG_SCRIPT`], so an app's conversation is drawn by the
/// same renderer, in the same stylesheet, as deepnest's own dialog. The second window this replaced
/// was 471 lines against the dialog's 3,646 and had no compaction note, no escalation request and
/// no screenshot — each of them a capability nobody had written twice yet, next to one copy that
/// already had all three.
pub const AGENT_CHAT_SCRIPT: &str = include_str!("agent-chat.js");

/// What `GET /` is allowed to load.
///
/// `script-src 'self'` and nothing else: no inline script, no `eval`, no third-party origin. There
/// is no network access beyond this origin either (`connect-src 'self'`), because the panel talks
/// only to deepnest. `style-src 'self'` is the same rule for styling — the page loads
/// [`STYLE_PATH`] and writes no `style` attribute, so a string that reached the markup cannot
/// restyle the page around itself. `form-action 'none'` survives from the placeholder: the panel's
/// forms are handled by script, so a real form submission is a bug rather than a fallback.
pub const CSP: &str = "default-src 'none'; script-src 'self'; connect-src 'self'; \
                       style-src 'self'; base-uri 'none'; form-action 'none'; \
                       frame-ancestors 'none'";

/// The panel's script.
pub const SCRIPT: &str = include_str!("panel.js");

/// Everything the page renders that the server knows at request time.
///
/// Deliberately small. The app list is fetched by the script, so an app that appeared a second ago
/// is in the next refresh without the page being re-rendered; what cannot be fetched is the token,
/// the port, the state of the config file, and the skills this process read on the way here — and
/// those are what is here.
#[derive(Debug, Clone)]
pub struct Panel {
    /// The port this server is on, for the page's own text.
    pub port: u16,
    /// The control token the script sends on every `/api/` call.
    pub token: String,
    /// The model name, when a config exists. `None` is first run.
    pub model: Option<String>,
    /// One plain-text line about the apps directory. Escaped here, never trusted.
    pub apps: String,
    /// How many apps that line counted, and `None` when this process has no apps directory to
    /// count.
    ///
    /// Beside [`Panel::apps`] rather than parsed out of it: the page shows the number twice — once
    /// in the line of facts at the top, once beside the section's own heading — and a second place
    /// that has to agree is a second place that has to be told the number, not one that reads it
    /// back out of a sentence written for a human.
    pub apps_count: Option<usize>,
    /// One plain-text line about the skills directory. Escaped here, never trusted.
    pub skills: String,
    /// The skills that loaded, as `(name, description)` — text, escaped here.
    ///
    /// A list rendered into the page rather than one the script fetches, unlike the app list: this
    /// is the page a user looks at *after* editing a skill file, so the version that says nothing
    /// until a round trip finishes is the version that hides the edit.
    pub skill_list: Vec<(String, String)>,
    /// The entries under the skills root that are not usable skills, as `(path, reason)`.
    ///
    /// Separate from [`Panel::skill_list`] because the two say different things: an empty list
    /// beside a full one of these means "your skill has a typo", and one merged list would read
    /// as "no skills yet".
    pub skill_problems: Vec<(String, String)>,
    /// What the shipped catalog offers and what is not on disk here yet.
    ///
    /// Rendered into the markup for the reason [`Panel::skill_list`] is: the catalog is a file the
    /// user edits, and a listing that arrived a round trip later would hide the edit. The press for
    /// an entry deepnest can fetch is the script's job — this crate states what is true, and a
    /// button that did nothing without a script would be a claim the page cannot keep.
    pub skill_offered: Vec<Offered>,
    /// The `skills:` lines the catalog has and could not read, one sentence each.
    ///
    /// The same fact as [`Panel::skill_problems`] one level up: a hand-edited catalog with a typo
    /// would otherwise lose its entry without a word.
    pub catalog_problems: Vec<String>,
}

/// One entry the catalog names which is not installed here.
///
/// No `installable` flag beside [`Offered::why_not`]: the two would be one fact spelled twice, and
/// the spelling that matters is the one the page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    /// The name the catalog gives it, and what an install asks for.
    pub name: String,
    /// The catalog's one line about what it is for.
    pub description: String,
    /// Why deepnest will not fetch it, in the catalog's own terms — `None` when it will.
    pub why_not: Option<String>,
}

/// The panel's HTML.
///
/// Two kinds of substitution, and the order between them is the point. The *structural* ones
/// (`@@VERDICT@@`, `@@MODEL_UNSET@@`, `@@APPS_COUNT@@` and the rest) are computed here out of
/// fields this crate owns, so no filesystem string can reach them. The *textual* ones
/// (`@@MODEL@@`, `@@APPS@@`, `@@SKILLS@@`) carry what a file on disk said, and they are applied
/// last and lowest, each escaped: a model whose name happened to be `@@APPS@@` is then a model
/// name, not an instruction to this function.
pub fn page(panel: &Panel) -> String {
    let configured = panel.model.is_some();
    let skills_fact = skills_fact(panel);
    let apps_fact = apps_fact(panel.apps_count);

    let page = PAGE
        .replace("@@PORT@@", &panel.port.to_string())
        .replace("@@TOKEN@@", &escape(&panel.token))
        .replace("@@VERDICT@@", if configured { "ok" } else { "warn" })
        .replace(
            "@@VERDICT_TEXT@@",
            if configured { "Configured" } else { "No model" },
        )
        // The form is behind the model row, and it starts closed only when there is something to
        // close it about. With no model configured the page opens on the thing that has to happen
        // first — which is also the only version of it a reader with script off can act on.
        .replace(
            "@@FIRST_RUN_HIDDEN@@",
            if configured { " hidden" } else { "" },
        )
        .replace("@@MODEL_UNSET@@", if configured { "" } else { " unset" })
        .replace("@@APPS_FACT@@", &escape(&apps_fact))
        .replace("@@APPS_COUNT@@", &apps_fact_number(panel.apps_count))
        .replace("@@SKILLS_FACT@@", &escape(&skills_fact))
        // Text from disk, and therefore last but one.
        .replace(
            "@@MODEL@@",
            &escape(panel.model.as_deref().unwrap_or("none yet")),
        )
        .replace("@@APPS@@", &escape(&panel.apps))
        .replace("@@SKILLS@@", &escape(&panel.skills));
    // Last, and deliberately. The skills list is markup built below out of labels that came from
    // files on disk; substituting it any earlier would hand a description containing `@@APPS@@` to
    // the replace above, which would then write an app count into a line of a skill.
    page.replace("@@SKILL_LIST@@", &skill_markup(panel))
}

/// "2 apps" — the app count as the line of facts at the top says it, in words rather than a bare
/// number, because that line is read as a sentence and a number alone there is a riddle.
fn apps_fact(count: Option<usize>) -> String {
    match count {
        Some(1) => "1 app".to_string(),
        Some(n) => format!("{n} apps"),
        None => "no apps directory".to_string(),
    }
}

/// The same count where the section heading wants the digits alone, and an em dash rather than a
/// zero where there is no directory to count: `0` would be a claim about a directory this process
/// was never given.
fn apps_fact_number(count: Option<usize>) -> String {
    match count {
        Some(n) => n.to_string(),
        None => "—".to_string(),
    }
}

/// What the skills row says before the script asks about updates: how many loaded, and how many
/// more the catalog offers and this home does not have.
///
/// "1 update published" is deliberately not here. It costs one request per installed skill to
/// somebody else's server, so it is the script's line to append — the server states what it read on
/// disk and nothing it would have to go and ask.
fn skills_fact(panel: &Panel) -> String {
    let installed = panel.skill_list.len();
    let offered = panel.skill_offered.len();
    let found = match installed {
        1 => "1 installed".to_string(),
        n => format!("{n} installed"),
    };
    match offered {
        0 => found,
        n => format!("{found} · {n} offered"),
    }
}

/// The skills section: what loaded, then what the catalog offers and this home does not have, then
/// what did not load and what the catalog itself could not read.
///
/// Built here rather than by the caller for the reason the token and the app line are escaped
/// here: the crate that owns the page is the crate that knows which of its positions are markup
/// and which are text.
fn skill_markup(panel: &Panel) -> String {
    let mut out = String::new();

    // One row per skill, the shape the app list uses: what it is, the one fact that decides whether
    // anything is worth pressing, then the press. Installed and offered entries share the list
    // because they answer the same question — what this machine has, and what it could have — and a
    // reader scanning it should not have to notice which paragraph a name fell under.
    if !panel.skill_list.is_empty() || !panel.skill_offered.is_empty() {
        out.push_str("        <div class=\"skill-rows\">\n");
        for (name, description) in &panel.skill_list {
            let name = escape(name);
            out.push_str(&format!(
                "          <div class=\"skill-row\" data-skill=\"{name}\">\
\n            <div class=\"what\">\
\n              <div class=\"nm\">{name}</div>\
\n              <div class=\"ds\">{}</div>\
\n              <div class=\"st\"></div>\
\n            </div>\
\n            <div class=\"acts\"></div>\
\n          </div>\n",
                escape(description)
            ));
        }
        for offered in &panel.skill_offered {
            let blocked = offered.why_not.is_some();
            out.push_str(&format!(
                "          <div class=\"skill-row{}{}\" data-offer=\"{}\">\n",
                if blocked { " off" } else { "" },
                // The hook the page's script binds a press to. It is on every offered row now:
                // the press does not run the catalog's installer any more, it opens a conversation
                // with the agent — and an entry the catalog says nothing about is precisely the one
                // that needs one. A row with a name and no way to press it was the dead end this
                // whole change is about.
                "",
                escape(&offered.name)
            ));
            out.push_str("            <div class=\"what\">\n");
            out.push_str(&format!(
                "              <div class=\"nm\">{}</div>\n",
                escape(&offered.name)
            ));
            out.push_str(&format!(
                "              <div class=\"ds\">{}</div>\n",
                escape(&offered.description)
            ));
            match &offered.why_not {
                Some(why) => out.push_str(&format!(
                    "              <div class=\"st warn\">{}</div>\n",
                    escape(why)
                )),
                None => out.push_str(
                    "              <div class=\"st\">in the catalog, not installed here</div>\n",
                ),
            }
            out.push_str("            </div>\n");
            // The press is the script's, on every row. The markup carries no disabled button for
            // a blocked entry any more: the one control that used to sit there saying "Install"
            // and doing nothing was the page admitting it could not finish the job. What it does
            // now — open the conversation with the agent — is the same press for every row, so it
            // is bound in one place.
            out.push_str("            <div class=\"acts\"></div>\n");
            out.push_str("          </div>\n");
        }
        out.push_str("        </div>\n");
    }

    // The diagnostics stay prose: each is one sentence about the whole root, and giving a single
    // broken header a row with verbs would promise an action where the only thing to do is open the
    // file and fix it.
    if !panel.catalog_problems.is_empty() {
        out.push_str(
            "        <p class=\"note\">The catalog has lines deepnest could not read:</p>\n",
        );
        out.push_str("        <ul class=\"skills\">\n");
        for problem in &panel.catalog_problems {
            out.push_str(&format!(
                "          <li><span class=\"bad\">{}</span></li>\n",
                escape(problem)
            ));
        }
        out.push_str("        </ul>\n");
    }
    if !panel.skill_problems.is_empty() {
        let count = panel.skill_problems.len();
        let (entry, verb, thing) = if count == 1 {
            ("entry", "is", "a skill")
        } else {
            ("entries", "are", "skills")
        };
        out.push_str(&format!(
            "        <p class=\"note\">{count} {entry} under the skills root {verb} not {thing}:</p>\n"
        ));
        out.push_str("        <ul class=\"skills\">\n");
        for (path, reason) in &panel.skill_problems {
            out.push_str(&format!(
                "          <li><code>{}</code> <span class=\"note\">{}</span></li>\n",
                escape(path),
                escape(reason)
            ));
        }
        out.push_str("        </ul>\n");
    }

    out
}

/// Escape a value for an HTML text position or a double-quoted attribute.
///
/// The token is hex and an app's name is a directory name, so this is about the rule rather than
/// about today's input: a value that reaches the page is escaped at the point it is written, not at
/// the point it is hoped to be safe.
fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// The page. `@@PORT@@`, `@@TOKEN@@`, `@@VERDICT@@`, `@@VERDICT_TEXT@@`, `@@MODEL@@`,
/// `@@MODEL_UNSET@@`, `@@FIRST_RUN_HIDDEN@@`, `@@APPS_FACT@@`, `@@APPS_COUNT@@`,
/// `@@SKILLS_FACT@@`, `@@APPS@@`, `@@SKILLS@@` and `@@SKILL_LIST@@` are the substitutions — the
/// skills list last, so a description that happens to contain a placeholder stays a description.
///
/// The markup is server-rendered wherever the server knows the fact, and the script fills in only
/// what changes without a page load: the app list, the live counts, and what the update check
/// found. A reader whose script never ran still gets a page that says what deepnest has.
const PAGE: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="deepnest-token" content="@@TOKEN@@">
<meta name="deepnest-port" content="@@PORT@@">
<title>deepnest</title>
<link rel="stylesheet" href="/panel.css">
</head>
<body>
<main class="sheet">

  <!-- One band, not four boxes. What this is and where it answers, whether it has a model, what it
       has, and the two presses that belong to the machine rather than to any one app. -->
  <header class="band">
    <div class="band-id">
      <h1>deepnest</h1>
      <span class="addr"><code>127.0.0.1:@@PORT@@</code></span>
    </div>
    <p class="ready">
      <span id="verdict" class="verdict @@VERDICT@@"><span class="pip"></span><span id="verdict-text">@@VERDICT_TEXT@@</span></span>
      <span class="sep">·</span>
      <span id="model-fact" class="fact@@MODEL_UNSET@@"><code>@@MODEL@@</code></span>
      <span class="sep">·</span>
      <span id="apps-fact" class="fact">@@APPS_FACT@@</span><span id="apps-tally" class="fact"></span>
    </p>
    <div class="band-acts">
      <button id="model-change" class="btn quiet small" type="button">Change model</button>
      <button id="quit" class="btn quiet small" type="button">Quit</button>
      <span id="quit-note" class="note"></span>
    </div>
  </header>

  <section id="first-run" class="first-run"@@FIRST_RUN_HIDDEN@@>
    <h2>Connect a model</h2>
    <p class="note">deepnest ships no model. Your key goes to the endpoint you name and nowhere
    else; it is written to <code>~/.deepnest/config.toml</code> with mode <code>0600</code>.</p>
    <form id="endpoint-form">
      <label for="base-url">Base URL</label>
      <input id="base-url" name="base_url" placeholder="https://api.deepseek.com" autocomplete="off" required>
      <label for="api-key">API key</label>
      <input id="api-key" name="api_key" type="password" autocomplete="off" required>
      <label for="model">Model</label>
      <input id="model" name="model" placeholder="deepseek-flash" autocomplete="off" required>
      <p class="row submit"><button class="btn primary" type="submit">Save</button></p>
    </form>
  </section>

  <noscript>
    <p>The panel needs JavaScript to list apps and change anything. Without it the API still
    answers: <code>GET /api/health</code>, and <code>GET /api/apps</code> with the token from
    <code>~/.deepnest/deepnest.token</code> as a bearer credential.</p>
  </noscript>

  <section class="zone">
    <div class="zone-head">
      <h2>Apps</h2>
      <span id="apps-count" class="tally">@@APPS_COUNT@@</span>
    </div>
    <div id="apps"><p class="note">Reading the app list…</p></div>
    <details id="create-box" class="create">
      <summary>+ New app</summary>
      <form id="create-form">
        <label for="new-slug">Name</label>
        <input id="new-slug" name="slug" placeholder="notes" autocomplete="off" required>
        <label for="new-name">Display name</label>
        <input id="new-name" name="name" placeholder="Notes" autocomplete="off">
        <p class="row submit"><button class="btn primary" type="submit">Create</button></p>
      </form>
    </details>
  </section>

  <!-- Skills are read once a month, so they are one row until someone asks for the rest. What it
       holds is rendered here rather than fetched: a user edits a skill file and then looks at this
       page, and a listing that arrived a round trip later would hide the edit. -->
  <section id="skills-section" class="zone">
    <div class="zone-head">
      <h2>Skills</h2>
      <span id="skills-count" class="tally">@@SKILLS_FACT@@</span>
    </div>
@@SKILL_LIST@@
    <!-- The prose sits under the list, not over it: what a skill is gets read once, and the path a
         reader acts on belongs beside the sentence that explains it. -->
    <div class="zone-foot">
      <p id="skills-detail" class="note">@@SKILLS@@</p>
      <p class="note">A skill is instructions the agent may choose to follow, installed at
      <code>~/.deepnest/skills/&lt;name&gt;/SKILL.md</code> or as one Markdown file beside it. A skill
      an <em>app</em> carries at <code>&lt;app&gt;/.agent/skills/</code> is not in this list: this
      page belongs to no app, and one list of every app's skills would say each of them applies
      everywhere. Each app's own are in that app's object in the list above, together with the ones
      it could not use and why.</p>
    </div>
  </section>

  <!-- The conversation a press opens.
       One component, moved to wherever the press was: inside an app object, or under the skill row
       it belongs to. It is markup rather than something the script builds, for the same reason the
       app list is — a reader who never ran the script still sees where the press will put them.
       Hidden until a press, because until then there is nothing to say in it. -->
  <section id="talk" class="talk" hidden>
    <div class="talk-head">
      <h2>Ask the agent</h2>
      <span id="talk-topic" class="talk-topic"></span>
      <span class="spacer"></span>
      <button id="talk-close" class="btn quiet small" type="button">Close</button>
    </div>
    <div id="talk-log" class="talk-log" role="log" aria-live="polite"></div>
    <form id="talk-form" class="talk-form">
      <textarea id="talk-text" class="talk-text" rows="2" aria-label="Message"
        placeholder="Tell the agent what to install, or anything else"></textarea>
      <p class="row submit">
        <button id="talk-send" class="btn primary" type="submit">Send</button>
        <button id="talk-stop" class="btn quiet small" type="button" disabled>Stop</button>
      </p>
    </form>
    <p id="talk-state" class="note talk-state" role="status" aria-live="polite"></p>
  </section>

  <!-- The paths, where they are found when they are wanted and not read past when they are not.
       The way out moved to the band: it belongs to the machine, and a press that cannot be re-run
       does not belong under six other presses. -->
  <footer class="machine">
    <p id="apps-summary" class="note">@@APPS@@</p>
    <p class="note">Token <code>~/.deepnest/deepnest.token</code> · apps
    <code>~/.deepnest/apps/</code> · logs <code>~/.deepnest/logs/</code></p>
  </footer>

  <p id="status" class="note" role="status" aria-live="polite"></p>
</main>
<script src="/panel.js"></script>
</body>
</html>
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn panel() -> Panel {
        Panel {
            port: 4270,
            token: "0123456789abcdef".repeat(4),
            model: Some("deepseek-flash".to_string()),
            apps: "2 apps in /home/u/.deepnest/apps".to_string(),
            apps_count: Some(2),
            skills: "1 skill in /home/u/.deepnest/skills".to_string(),
            skill_list: vec![("notes".to_string(), "Use when writing a note".to_string())],
            skill_problems: Vec::new(),
            skill_offered: Vec::new(),
            catalog_problems: Vec::new(),
        }
    }

    #[test]
    fn the_page_carries_the_token_the_port_and_what_the_server_already_knows() {
        let page = page(&panel());
        assert!(page.contains(r#"<meta name="deepnest-token" content="0123456789abcdef"#));
        assert!(page.contains(r#"<meta name="deepnest-port" content="4270">"#));
        assert!(page.contains("127.0.0.1:4270"));
        // Rendered, not fetched: a reader without script still learns these. The model is named
        // once, in the band that carries every fact about this machine. It used to be named twice
        // — there and on a model box of its own — and a fact written in two places is a fact that
        // can disagree with itself.
        assert!(
            page.contains(
                r#"<span id="model-fact" class="fact"><code>deepseek-flash</code></span>"#
            ),
            "{page}"
        );
        assert!(page.contains("2 apps in /home/u/.deepnest/apps"), "{page}");
    }

    /// The page is the shell the design draws, not the markup it grew into.
    ///
    /// Each assertion here is one piece of that shell, and the reason to pin them rather than
    /// describe them is that the previous page satisfied every behavioural test in this file while
    /// looking nothing like the design: the facts were all present, spread over three paragraphs.
    #[test]
    fn the_page_is_the_shell_the_design_draws() {
        let page = page(&panel());
        // One band, not four boxes: what this is, where it answers, whether it has a model, what it
        // has, and the two presses that belong to the machine rather than to any one app.
        assert!(page.contains(r#"<header class="band">"#), "{page}");
        assert!(page.contains(r#"<div class="band-id">"#), "{page}");
        assert!(page.contains(r#"<p class="ready">"#), "{page}");
        assert!(page.contains(r#"class="verdict ok""#), "{page}");
        assert!(
            page.contains(r#"<span id="verdict-text">Configured</span>"#),
            "{page}"
        );
        assert!(page.contains(r#"id="model-change""#), "{page}");
        assert!(page.contains(r#"id="quit""#), "{page}");
        // Two zones of the same shape, each a heading that carries its own count.
        assert!(page.contains(r#"<div class="zone-head">"#), "{page}");
        assert!(
            page.contains(r#"<span id="apps-count" class="tally">2</span>"#),
            "{page}"
        );
        // The app list is a container the script fills, and the row that adds one is a details
        // under it — not a fifth app-shaped row inside a box of rows.
        assert!(page.contains(r#"<div id="apps">"#), "{page}");
        assert!(
            page.contains(r#"<details id="create-box" class="create">"#),
            "{page}"
        );
        // Skills are the same list, one row per skill.
        assert!(page.contains(r#"<div class="skill-rows">"#), "{page}");
        assert!(
            page.contains(r#"<span id="skills-count" class="tally">1 installed</span>"#),
            "{page}"
        );
    }

    /// A saved endpoint is not a working one, and the page does not say it is.
    ///
    /// The panel holds one fact about the endpoint — whether `config.toml` names a model — because
    /// that is the fact the design gives it: "the model endpoint that is configured or is not".
    /// Whether anything answers at that address is the transport's question, asked on a turn: the
    /// binary starts on a config it never probed, and `POST /api/config` runs the checks a start
    /// runs and no more. So the verdict is *Configured*, and what a save confirms is the save.
    ///
    /// It used to read *Ready*, over a message saying deepnest was using an endpoint nothing had
    /// sent a byte to. A format-valid but dead address — `http://127.0.0.1:9/v1` — was saved,
    /// called *Ready*, and the form closed behind it, so the next thing the user knew was a turn
    /// failing at an endpoint the page had already told them worked.
    #[test]
    fn a_saved_endpoint_is_not_reported_as_a_ready_one() {
        let page = page(&panel());
        assert!(
            page.contains(r#"<span id="verdict-text">Configured</span>"#),
            "{page}"
        );
        // The script draws the same word, and it is the half that answers a save.
        assert!(
            SCRIPT.contains(r#"configured ? "Configured" : "No model""#),
            "the script's verdict is not the page's word"
        );
        // Neither half claims a readiness or a use that never happened: a word that means "tested"
        // and a sentence that means "in use" are the two shapes this defect had.
        assert!(
            !page.contains("Ready"),
            "the page claims a readiness it never measured: {page}"
        );
        assert!(
            !SCRIPT.contains("Ready") && !SCRIPT.contains("is using it now"),
            "the script claims a readiness or a use it never measured: {SCRIPT}"
        );
        // What a save may say is what it proved, and where the rest is found out.
        assert!(
            SCRIPT.contains("Saved. The first turn is what finds out whether it answers."),
            "the save message does not name what it left untested: {SCRIPT}"
        );
    }

    /// The expansion is a list of rows, and the prose about what a skill is sits under it.
    ///
    /// The order is the point, and it is why this is a test rather than a sentence: what a skill is
    /// gets read once, while the list is what a reader comes back to. The previous page put three
    /// paragraphs between the summary line and the first skill's name.
    #[test]
    fn the_skills_expansion_is_rows_with_the_prose_underneath() {
        let page = page(&panel());
        let rows = page.find(r#"<div class="skill-rows">"#).expect("no rows");
        let foot = page.find(r#"<div class="zone-foot">"#).expect("no foot");
        assert!(
            rows < foot,
            "the explanation is above the list it explains: {page}"
        );
        // The prose is still there, and still says the one thing the list cannot: that this page
        // belongs to no app.
        assert!(page.contains("is not in this list"), "{page}");
        assert!(page.contains(".agent/skills/"), "{page}");
        // A row carries three positions, and only one of them is written by the server.
        assert!(
            page.contains(r#"<div class="st"></div>"#),
            "the state line is not reserved for the script: {page}"
        );
        assert!(
            page.contains(r#"<div class="acts"></div>"#),
            "the press has nowhere to go: {page}"
        );
        // The row is addressable by name, without the name being interpolated into a selector.
        assert!(
            page.contains(r#"<div class="skill-row" data-skill="notes">"#),
            "{page}"
        );
    }

    /// A skill's name is a directory or a header line, so the script must never build a selector
    /// out of one.
    ///
    /// `querySelectorAll("[data-skill=\"" + name + "\"]")` is a name with a quote in it away from
    /// selecting another row or throwing, and the name is input like any other. The lookup compares
    /// attribute values instead, which cannot be escaped wrong because nothing is parsed.
    #[test]
    fn the_script_finds_a_skill_row_by_comparing_names_not_by_building_a_selector() {
        assert!(
            SCRIPT.contains(r#"rows[i].getAttribute("data-skill") === name"#),
            "the row lookup does not compare the attribute: {SCRIPT}"
        );
        assert!(
            !SCRIPT.contains(r#"[data-skill=""#),
            "a skill name is being interpolated into a selector: {SCRIPT}"
        );
    }

    #[test]
    fn first_run_says_so_and_opens_the_form_that_fixes_it() {
        let unset = page(&Panel {
            model: None,
            ..panel()
        });
        let page = unset;
        assert!(page.contains(r#"class="verdict warn""#), "{page}");
        assert!(
            page.contains(r#"<span id="verdict-text">No model</span>"#),
            "{page}"
        );
        // The fact says what is missing instead of being blank, and says it in the warn colour.
        assert!(
            page.contains(
                r#"<span id="model-fact" class="fact unset"><code>none yet</code></span>"#
            ),
            "{page}"
        );
        // The form is the first thing on the page with no model configured, and closed with one:
        // `hidden` is what the script toggles, and a reader with script off gets the right half of
        // that without running any.
        assert!(
            page.contains(r#"<section id="first-run" class="first-run">"#),
            "the form must be open on the first run: {page}"
        );
        assert!(
            super::page(&panel()).contains(r#"<section id="first-run" class="first-run" hidden>"#),
            "the form must start closed once a model exists"
        );
    }

    /// A process with no apps directory has no count, and that is not zero.
    ///
    /// `0 apps` is a claim about a directory that was read and found empty. A page that made it
    /// about a directory this process was never given would be telling a reader their apps are
    /// gone.
    #[test]
    fn no_apps_directory_is_a_dash_rather_than_a_zero() {
        let page = page(&Panel {
            apps_count: None,
            ..panel()
        });
        assert!(
            page.contains(r#"<span id="apps-count" class="tally">—</span>"#),
            "{page}"
        );
        assert!(
            page.contains(r#"<span id="apps-fact" class="fact">no apps directory</span>"#),
            "{page}"
        );
    }

    #[test]
    fn the_script_is_a_file_rather_than_an_inline_block() {
        // What `script-src 'self'` buys: a string from the filesystem — an app's name — cannot
        // become code, because no inline script would ever run.
        let page = page(&panel());
        assert!(
            page.contains(r#"<script src="/panel.js"></script>"#),
            "{page}"
        );
        assert!(
            !page.contains("<script>"),
            "an inline script would need 'unsafe-inline' in the policy"
        );
        assert!(CSP.contains("script-src 'self'"), "{CSP}");
        assert!(!CSP.contains("script-src 'unsafe-inline'"), "{CSP}");
    }

    #[test]
    fn the_page_loads_its_stylesheet_rather_than_carrying_one() {
        // `style-src 'self'` is the whole point of the file: under `'unsafe-inline'` any string
        // that reaches the page — an app's name, a skill's description — can carry styling of its
        // own, and the policy is what stops it. The href is pinned against the constant rather
        // than against the word `/panel.css`, so a rename breaks here instead of in a browser.
        let page = page(&panel());
        assert!(
            page.contains(&format!(r#"<link rel="stylesheet" href="{STYLE_PATH}">"#)),
            "{page}"
        );
        assert!(
            !page.contains("<style"),
            "an inline block would need 'unsafe-inline' in the policy"
        );
        assert!(
            !page.contains(r#"style=""#),
            "a style attribute would need 'unsafe-inline' too: {page}"
        );
        assert!(CSP.contains("style-src 'self'"), "{CSP}");
        assert!(!CSP.contains("style-src 'unsafe-inline'"), "{CSP}");
        // And the bytes the route serves are the ones the page draws.
        assert!(STYLE.contains(".badge.running"), "{STYLE}");
    }

    #[test]
    fn a_path_is_text_on_the_row_and_not_a_band_across_it() {
        // `.mono` carried a background, which is right for a word inside a line and wrong for a
        // block: on the path line it painted a grey band the width of the card, which reads as
        // progress rather than as where the app lives. What the app is now sits in one span of its
        // own on the collapsed line — the slug, the template, and where it lives — built as text,
        // so nothing in a path can become markup.
        assert!(
            SCRIPT.contains(r#"line.appendChild(whatLine);"#),
            "what the app is is not on its collapsed line: {SCRIPT}"
        );
        assert!(
            SCRIPT.contains(r#"what += " · " + app.path;"#),
            "the path is not on the app's own line: {SCRIPT}"
        );
        assert!(!SCRIPT.contains(r#""note mono""#), "{SCRIPT}");
        assert!(
            STYLE.contains(".app-what"),
            "nothing styles the class the script gives the app's line"
        );
        assert!(
            STYLE.contains("text-overflow: ellipsis"),
            "a path too long for the line pushes the row's height around instead of being cut"
        );
        assert!(
            SCRIPT.contains("whatLine.title = what;"),
            "a cut path leaves the rest unreachable"
        );
    }

    #[test]
    fn a_declared_workdir_that_is_not_a_directory_is_drawn_on_the_agent() {
        // `workdir` is the one path a manifest declares that the panel said nothing about: the
        // absence surfaced as a `409` on a turn, long after the spelling was typed. Both fields are
        // asserted because they answer different questions — where the manifest said, and where
        // that turned out to be.
        assert!(
            SCRIPT.contains("where.is_directory"),
            "a declared workdir is drawn without saying whether it is there: {SCRIPT}"
        );
        assert!(
            SCRIPT.contains("where.path || where.declared"),
            "the report names one spelling where the reader needs the other: {SCRIPT}"
        );
        assert!(
            SCRIPT.contains("fix `workdir` in the app's deepnest.toml"),
            "the report says something is wrong without saying what to do: {SCRIPT}"
        );
    }

    #[test]
    fn an_apps_own_skills_and_its_refusals_are_on_its_own_object() {
        // A refused skill is one the agent silently does not get, so the app's object is where "why
        // does my app's skill do nothing" has to be answerable — and the user's skills stay in the
        // page's own section rather than being copied into every app.
        assert!(
            SCRIPT.contains(r#""Its skills""#),
            "the app's object does not name the section: {SCRIPT}"
        );
        assert!(
            SCRIPT.contains("own.skipped || []"),
            "the refusals are not drawn beside the loaded skills: {SCRIPT}"
        );
        assert!(
            SCRIPT.contains("own === null"),
            "an app whose skills cannot be read is drawn as one with none: {SCRIPT}"
        );
        assert!(
            SCRIPT.contains("own.root ||"),
            "the empty list does not say where it looked: {SCRIPT}"
        );
        // A directory an agent names is the other place this app's skills come from, and the only
        // place the page shows it: the turn that builds the app never reads those declarations.
        assert!(
            SCRIPT.contains("own.declared || []"),
            "the directories an app's agents name are not on its object: {SCRIPT}"
        );
        assert!(
            SCRIPT.contains("also reads"),
            "nothing says which agent reads a declared directory: {SCRIPT}"
        );
    }

    /// One `:root` block's custom properties, as declared.
    ///
    /// Reads the stylesheet rather than a copy of it, so the values this file is measured against
    /// are the ones the browser gets.
    fn tokens_in(css: &str, marker: &str) -> Vec<(String, String)> {
        let at = css
            .find(marker)
            .unwrap_or_else(|| panic!("the stylesheet has no {marker}"));
        let open = at + css[at..].find('{').expect("the marker opens no block") + 1;
        let close = open + css[open..].find('}').expect("the block never closes");
        css[open..close]
            .lines()
            .filter_map(|line| {
                let (name, value) = line.trim().strip_prefix("--")?.split_once(':')?;
                Some((
                    format!("--{name}"),
                    value.trim().trim_end_matches(';').trim().to_string(),
                ))
            })
            .collect()
    }

    /// A `#rrggbb` token as three channels in 0..=255.
    fn hex(token: &str) -> [f64; 3] {
        let digits = token
            .strip_prefix('#')
            .unwrap_or_else(|| panic!("{token} is not a hex colour"));
        assert_eq!(digits.len(), 6, "{token} is not a six-digit hex colour");
        let channel = |from: usize| {
            u8::from_str_radix(&digits[from..from + 2], 16).expect("two hex digits") as f64
        };
        [channel(0), channel(2), channel(4)]
    }

    /// An `rgba(r, g, b, a)` token as its colour and its alpha.
    fn rgba(token: &str) -> ([f64; 3], f64) {
        let inside = token
            .strip_prefix("rgba(")
            .and_then(|rest| rest.strip_suffix(')'))
            .unwrap_or_else(|| panic!("{token} is not an rgba colour"));
        let parts: Vec<f64> = inside
            .split(',')
            .map(|part| part.trim().parse().expect("a number"))
            .collect();
        assert_eq!(parts.len(), 4, "{token} is not r, g, b, a");
        ([parts[0], parts[1], parts[2]], parts[3])
    }

    /// What WCAG calls the contrast ratio, from relative luminance.
    fn contrast(one: [f64; 3], other: [f64; 3]) -> f64 {
        fn luminance(rgb: [f64; 3]) -> f64 {
            let channel = |value: f64| {
                let v = value / 255.0;
                if v <= 0.039_28 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
        }
        let (one, other) = (luminance(one), luminance(other));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    /// Every step of the ink ramp, and every verdict colour a chip can carry as text, clears AA on
    /// the ground its own scheme declares.
    ///
    /// This is the scheme a first page is read in on most desktops, and the panel had it as a
    /// second rendering of the dark tokens rather than a measured one: an alpha ramp keeps the same
    /// *ink* but not the same *contrast*, because compositing it over a near-white ground leaves far
    /// less room than compositing it over a near-black one. Measured, `--dn-ink-4` — the line under
    /// every app name — came out at 3.5:1 and `--dn-ink-5` at 2.5:1 in the light scheme while both
    /// sat near 6:1 in the dark, which is the same stylesheet reading two different ways.
    ///
    /// 4.5:1 is the AA floor for text this size. The ramps are also asserted to stay ordered: a fix
    /// that made every step pass by making them all the same colour would say the reading order is
    /// gone, and the reading order is the reason there are five steps.
    #[test]
    fn every_text_token_clears_aa_in_the_scheme_that_declares_it() {
        const AA: f64 = 4.5;
        let light = tokens_in(STYLE, "\n:root {");
        let dark = tokens_in(STYLE, "@media (prefers-color-scheme: dark) {");
        let value = |block: &[(String, String)], name: &str| {
            block
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
                .unwrap_or_else(|| panic!("the block declares no {name}"))
        };

        for (scheme, block) in [("light", &light), ("dark", &dark)] {
            let grounds = [
                ("surface", hex(&value(block, "--dn-surface"))),
                ("well", hex(&value(block, "--dn-well"))),
            ];
            let mut ladder: Vec<(String, f64)> = Vec::new();
            // `--dn-ink` is spelled opaque and the five steps below it are alpha, so the reader
            // takes either: one colour, and how much of it shows.
            let ink = |name: &str| -> ([f64; 3], f64) {
                let token = value(block, name);
                if token.starts_with('#') {
                    (hex(&token), 1.0)
                } else {
                    rgba(&token)
                }
            };
            let step = |name: &str| -> f64 {
                let (colour, alpha) = ink(name);
                grounds
                    .iter()
                    .map(|(_, ground)| {
                        let composited: [f64; 3] =
                            [0, 1, 2].map(|i| colour[i] * alpha + ground[i] * (1.0 - alpha));
                        contrast(composited, *ground)
                    })
                    .fold(f64::INFINITY, f64::min)
            };
            for name in [
                "--dn-ink",
                "--dn-ink-1",
                "--dn-ink-2",
                "--dn-ink-3",
                "--dn-ink-4",
                "--dn-ink-5",
            ] {
                let worst = step(name);
                assert!(
                    worst >= AA,
                    "in the {scheme} scheme {name} reads at {worst:.2}:1 on its own ground, below AA"
                );
                ladder.push((name.to_string(), worst));
            }
            for name in ["--dn-ok", "--dn-bad", "--dn-warn"] {
                let colour = hex(&value(block, name));
                let worst = grounds
                    .iter()
                    .map(|(_, ground)| contrast(colour, *ground))
                    .fold(f64::INFINITY, f64::min);
                assert!(
                    worst >= AA,
                    "in the {scheme} scheme {name} reads at {worst:.2}:1 on its own ground, below AA"
                );
            }
            for pair in ladder.windows(2) {
                let ((louder, one), (quieter, other)) = (&pair[0], &pair[1]);
                assert!(
                    one > other,
                    "in the {scheme} scheme {quieter} is not quieter than {louder}: {other:.2} vs {one:.2}"
                );
            }
        }
    }

    /// The two surfaces are one system, and a token is the thing that says so.
    ///
    /// The panel's colours were written as literals while the dialog had a named block, so the two
    /// halves of deepnest's own interface looked related by accident. Copying the dialog's values
    /// into the panel is a debt; this test is what keeps the copy from drifting — a name that moves
    /// in one file has to move in the other or the build says so.
    #[test]
    fn the_panel_and_the_dialog_share_one_token_block() {
        for name in [
            "--dn-surface",
            "--dn-ink",
            "--dn-ink-1",
            "--dn-line",
            "--dn-accent",
            "--dn-accent-tint",
            "--dn-ok",
            "--dn-bad",
            "--dn-warn",
            "--dn-radius-m",
            "--dn-space-m",
            "--dn-text-body",
        ] {
            assert!(
                STYLE.contains(&format!("{name}:")),
                "the panel's token block has no {name}"
            );
            assert!(
                !DIALOG_STYLE.is_empty() && DIALOG_STYLE.contains(&format!("{name}:")),
                "the dialog's token block has no {name}"
            );
        }
        // And the panel draws its rules out of those names rather than out of literals: a raw hex
        // in a rule is a colour that no scheme can move.
        assert!(
            !STYLE.contains("#c0392b") && !STYLE.contains("#2d7a46"),
            "a rule still carries the literal colour the token block replaced"
        );
    }

    #[test]
    fn a_value_that_reaches_the_page_is_escaped() {
        let page = page(&Panel {
            port: 4270,
            token: "\"><script>alert(1)</script>".to_string(),
            model: Some("<img onerror=x>".to_string()),
            apps: "</p><script>alert(2)</script>".to_string(),
            apps_count: Some(2),
            skills: "</p><script>alert(3)</script>".to_string(),
            // A skill's name is a directory or a header line, and its description is whatever the
            // user typed: both are input, and both land in markup.
            skill_list: vec![(
                "<b>name</b>".to_string(),
                "</li><script>alert(4)</script>".to_string(),
            )],
            skill_problems: vec![("<i>path</i>".to_string(), "<img onerror=y>".to_string())],
            // The catalog is a file the user edits: its names, descriptions and reasons are input
            // like any other, and one of them reaching the page as markup would be the same bug.
            skill_offered: vec![Offered {
                name: "<em>offered</em>".to_string(),
                description: "<script>alert(5)</script>".to_string(),
                why_not: Some("<u>why</u>".to_string()),
            }],
            catalog_problems: vec!["<s>problem</s>".to_string()],
        });
        assert!(!page.contains("<script>alert"), "{page}");
        assert!(!page.contains("<img onerror"), "{page}");
        assert!(!page.contains("<b>name</b>"), "{page}");
        assert!(!page.contains("<i>path</i>"), "{page}");
        assert!(!page.contains("<em>offered</em>"), "{page}");
        assert!(!page.contains("<u>why</u>"), "{page}");
        assert!(!page.contains("<s>problem</s>"), "{page}");
        assert!(!page.contains("<script>alert(5)"), "{page}");
        assert!(page.contains("&quot;&gt;&lt;script&gt;"), "{page}");
    }

    #[test]
    fn the_page_lists_the_skills_the_loader_found() {
        // Rendered, not fetched: this is the page a user looks at right after editing a skill.
        let page = page(&panel());
        assert!(
            page.contains("1 skill in /home/u/.deepnest/skills"),
            "{page}"
        );
        assert!(page.contains(r#"<div class="nm">notes</div>"#), "{page}");
        assert!(page.contains("Use when writing a note"), "{page}");
    }

    #[test]
    fn the_page_says_which_skills_it_does_not_list() {
        // The panel belongs to no app, so this list is the user's skills only, and it says so. An
        // app's own are on that app's object instead; what the page must never do is leave a reader
        // holding neither.
        let page = page(&panel());
        assert!(page.contains("is not in this list"), "{page}");
        assert!(page.contains(".agent/skills/"), "{page}");
    }

    #[test]
    fn a_skill_that_could_not_be_used_is_reported_beside_the_ones_that_could() {
        let page = page(&Panel {
            skill_problems: vec![(
                "/home/u/.deepnest/skills/broken/SKILL.md".to_string(),
                "the header has no description".to_string(),
            )],
            ..panel()
        });
        assert!(
            page.contains("1 entry under the skills root is not a skill"),
            "{page}"
        );
        assert!(page.contains("the header has no description"), "{page}");
        // And the one that did load is still there: a fault in one skill is not a reason to hide
        // the others.
        assert!(page.contains(r#"<div class="nm">notes</div>"#), "{page}");
    }

    #[test]
    fn a_description_that_looks_like_a_placeholder_is_left_alone() {
        // The skills list is substituted last for this reason: `@@APPS@@` in a description is a
        // description, not a request to repeat the app count inside a skill's line.
        let page = page(&Panel {
            skill_list: vec![("odd".to_string(), "@@APPS@@".to_string())],
            ..panel()
        });
        assert!(page.contains(r#"<div class="ds">@@APPS@@</div>"#), "{page}");
    }

    #[test]
    fn an_entry_the_catalog_offers_is_listed_with_a_place_for_the_press() {
        // The catalog ships to tell a user that a capability exists before they have it. An entry
        // that is not on disk is therefore the one case the page has to show, not hide.
        let page = page(&Panel {
            skill_offered: vec![Offered {
                name: "browser-harness".to_string(),
                description: "Drive the browser".to_string(),
                why_not: None,
            }],
            ..panel()
        });
        // One list for both: a reader scanning it should not have to notice which paragraph a
        // name fell under, and the row's own state line is what says which of the two it is.
        assert!(
            page.contains(r#"<div class="skill-row" data-offer="browser-harness">"#),
            "{page}"
        );
        assert!(page.contains("Drive the browser"), "{page}");
        assert!(
            page.contains("in the catalog, not installed here"),
            "{page}"
        );
    }

    #[test]
    fn an_entry_the_catalog_cannot_fetch_still_gets_the_agents_press() {
        // The dead end this change is about: a name, a description, and nothing the panel could
        // run. The press used to be a disabled button under a sentence saying deepnest could not
        // fetch it — which was true of the *catalog* and false of the machine, because an agent
        // can go and find what the catalog does not know.
        let page = page(&Panel {
            skill_offered: vec![Offered {
                name: "baoyu-design".to_string(),
                description: "Designs".to_string(),
                why_not: Some("it names no `repo`, so the agent has to find it".to_string()),
            }],
            ..panel()
        });
        // The hook the script binds its press to, on this row like any other.
        assert!(
            page.contains(r#"<div class="skill-row off" data-offer="baoyu-design">"#),
            "{page}"
        );
        assert!(page.contains("it names no `repo`"), "{page}");
        // And no press in the markup at all: the script draws it, exactly as it does for a row the
        // catalog *can* describe. One press, one behaviour, one place it is bound.
        assert!(!page.contains("disabled>Install"), "{page}");
        assert!(!page.contains("btn small off"), "{page}");
    }

    /// The press opens a conversation instead of calling an install route.
    ///
    /// The route it used to call is still there and still right for an Update: `installer::install`
    /// writes the file and says which happened. What it cannot do is *find* an entry the catalog
    /// only names, and that is the case the press exists for now.
    #[test]
    fn the_install_press_opens_the_agent_rather_than_calling_the_install_route() {
        assert!(
            SCRIPT.contains("return talkInstall(name, row);"),
            "the press does not open the conversation: {SCRIPT}"
        );
        assert!(
            !SCRIPT.contains(r#"return askRefresh(name, row, press, "Install");"#),
            "the press still runs the catalog's installer: {SCRIPT}"
        );
        // The Update press on an installed skill is a different job and keeps the route: it is
        // refreshing a file this machine already has.
        assert!(
            SCRIPT.contains(
                r#"return askRefresh(row.getAttribute("data-skill"), row, press, verb);"#
            ),
            "the update press lost its route: {SCRIPT}"
        );
    }

    /// The three routes the box talks to, and the one thing the page must never do with them: put
    /// the token in a URL.
    #[test]
    fn the_agent_box_asks_for_events_and_stops_without_a_body() {
        assert!(SCRIPT.contains(r#"var AGENT = "/api/agent";"#), "{SCRIPT}");
        assert!(
            SCRIPT.contains(r#"var AGENT_CANCEL = "/api/agent/cancel";"#),
            "{SCRIPT}"
        );
        assert!(
            SCRIPT.contains(r#"var AGENT_HISTORY = "/api/agent/history";"#),
            "{SCRIPT}"
        );
        assert!(
            SCRIPT.contains(r#"fetch(AGENT + "?stream=1""#),
            "the turn is not asked for as a stream: {SCRIPT}"
        );
        // A refusal is answered as JSON before a turn starts, so the reply's content type is what
        // decides how it is read; a page that assumed a stream would show a 412 as an empty answer.
        assert!(
            SCRIPT.contains("function wantsEvents(response)"),
            "{SCRIPT}"
        );
        assert!(
            SCRIPT.contains("api(AGENT_CANCEL, { method: \"POST\" })"),
            "the stop is posted: {SCRIPT}"
        );
        // No body on the stop: the route refuses one, and `{}` here is what "pressing stop does not
        // stop" was made of once already.
        assert!(
            !SCRIPT.contains("api(AGENT_CANCEL, { method: \"POST\", body"),
            "the stop is posting a body the route refuses: {SCRIPT}"
        );
        // The token travels as a header, never as part of a path.
        assert!(
            !SCRIPT.contains("/api/agent?token"),
            "the token is in a URL: {SCRIPT}"
        );
    }

    /// No model is a fix on this page, not a dead end: the box says so and opens the form.
    #[test]
    fn a_turn_with_no_model_points_at_the_form_that_configures_one() {
        assert!(
            SCRIPT.contains("error.status === 412"),
            "the first-run refusal is not told apart from a fault: {SCRIPT}"
        );
        assert!(
            SCRIPT.contains("firstRun.hidden = false;"),
            "the form stays shut with no model: {SCRIPT}"
        );
        assert!(
            SCRIPT.contains(r#"fill in the form above, then press Install again"#),
            "{SCRIPT}"
        );
    }

    /// After a turn, the skills section is read again rather than patched: an install writes a
    /// directory under the skills root, and that section is a render of what is there.
    #[test]
    fn a_finished_turn_reads_the_skills_section_again() {
        let turn = SCRIPT
            .lines()
            .position(|line| line.contains("function talkTurn(text)"))
            .unwrap();
        let read_somewhere = SCRIPT
            .lines()
            .any(|line| line.trim() == "return rereadSkills();");
        assert!(read_somewhere, "no turn ever re-reads the section");
        assert!(
            SCRIPT
                .lines()
                .skip(turn)
                .any(|line| line.contains("return rereadSkills();")),
            "the re-read is not after the turn was added"
        );
    }

    #[test]
    fn the_panel_carries_the_conversation_an_install_press_opens() {
        // The press has nowhere to put a turn unless the page carries one. Markup rather than
        // script, because the box, the field and the stop are what a reader without script still
        // sees as the place this page talks to its agent.
        let page = page(&panel());
        assert!(page.contains(r#"id="talk-log""#), "{page}");
        assert!(page.contains(r#"id="talk-form""#), "{page}");
        assert!(page.contains(r#"id="talk-text""#), "{page}");
        assert!(page.contains(r#"id="talk-stop""#), "{page}");
        // One line of state under the field, and no second place that says the same thing.
        assert!(page.contains(r#"id="talk-state""#), "{page}");
    }

    #[test]
    fn a_catalog_line_that_could_not_be_read_is_reported() {
        let page = page(&Panel {
            catalog_problems: vec!["catalog entry `notes` has no description".to_string()],
            ..panel()
        });
        assert!(page.contains("could not read"), "{page}");
        assert!(page.contains("has no description"), "{page}");
    }

    #[test]
    fn the_page_does_not_claim_the_dialog_exists() {
        // The floating dialog and escalation approvals are gateway and agent work. A panel that
        // offered them would be offering a button that does nothing.
        let page = page(&panel()).to_lowercase();
        assert!(!page.contains("escalat"), "{page}");
        assert!(!page.contains("dialog"), "{page}");
    }

    /// What a turn cost is a row at the end of the conversation.
    ///
    /// It used to be an element under the input, and the reading that matters is the one that made
    /// it a row instead: a number about the turn is something the conversation is owed, and every
    /// surface under the input except the status line has been taken away. What this test holds is
    /// the ways the number can go missing — the reply's usage stops being read, the reply stops
    /// being handed over, or the row stops being drawn — because a meter that silently reports
    /// nothing reads exactly like a turn that was free.
    #[test]
    fn the_dialog_draws_what_the_turn_cost_as_a_row_in_the_conversation() {
        assert!(
            DIALOG_SCRIPT.contains("showSpend(result.body)"),
            "the reply's usage is never handed to the row"
        );
        assert!(
            DIALOG_SCRIPT.contains("body.usage") || DIALOG_SCRIPT.contains("body && body.usage"),
            "the row does not read the reply's usage"
        );
        // Read out of the reply rather than summed here: a page multiplying a guessed price by the
        // length of the text would be a second meter disagreeing with the provider's own.
        assert!(
            DIALOG_SCRIPT.contains("usage.prompt_tokens"),
            "the row does not name what the turn spent"
        );
        assert!(
            DIALOG_SCRIPT.contains("spendLine"),
            "the cost is not held anywhere between the reply and the draw"
        );
        assert!(
            DIALOG_STYLE.contains(".deepnest-report-cost"),
            "the row has no style of its own, so it draws as body text"
        );
        // And it is drawn inside the transcript, which is the one surface this dialog draws words
        // on — not appended under the input beside the status line.
        assert!(
            !DIALOG_SCRIPT.contains("panel.appendChild(spend)"),
            "the cost is under the input again"
        );
    }

    /// The conversations drawer is the app window's too. It was gated off with the build watch, on
    /// the grounds that `/sessions` was the app's own control conversation and an app's window had
    /// no conversation of that kind — but it has one: `sessions` answers for the agent the window
    /// names, so the button was the last channel difference with no reason left.
    #[test]
    fn the_conversations_drawer_is_drawn_on_both_channels() {
        assert!(
            DIALOG_SCRIPT.contains("head.appendChild(toggle)"),
            "the drawer's control is created and never drawn, so no channel has conversations"
        );
        assert!(
            !DIALOG_SCRIPT.contains("a list this channel cannot fill"),
            "the drawer is still refused on the app channel, which is where it was missing"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#""?agent=" + encodeURIComponent(agentName)"#),
            "the drawer's route does not name the agent, so an app's window would be shown the \
             app's own control conversation and could not open any of the rows it drew"
        );
    }

    /// The panel a conversation is read in is 22rem wide and `78vh` tall at the most, so a long
    /// exchange could only be read through a 280 px window (#85). `Expand` is the way out of that
    /// box, and what it must not do is grow the panel to the whole screen: `#deepnest-dialog` is a
    /// shrink-to-fit box pinned to the page's own corner, so a panel asking for the room it needs
    /// has to leave that box behind rather than inherit it.
    #[test]
    fn the_dialog_expands_to_the_window_and_gives_it_back() {
        assert!(
            DIALOG_SCRIPT.contains(r#"expand.id = "deepnest-dialog-expand""#),
            "there is no control for the size of the panel"
        );
        assert!(
            DIALOG_SCRIPT.contains("head.appendChild(expand)"),
            "the control is created but never drawn, so the panel cannot be expanded"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"panel.setAttribute("data-expanded""#),
            "nothing the stylesheet can read says the panel is expanded"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"expand.textContent = next ? "Restore" : "Expand""#),
            "the button never says how to get back, so nothing undoes the expansion"
        );

        // Escape backs out one level at a time: the expansion first, because that is the step the
        // person is asking to undo, and the dialog only on the press after it.
        let escape = DIALOG_SCRIPT
            .split(r#"if (event.key === "Escape" && !panel.hidden)"#)
            .nth(1)
            .expect("the dialog answers no Escape at all");
        let restore = escape
            .find("setExpanded(false)")
            .expect("Escape closes the whole dialog and never gives the small window back");
        let close = escape
            .find("show(false)")
            .expect("Escape never closes the dialog");
        assert!(
            restore < close,
            "Escape closes the dialog before it restores the small window, so an expanded panel \
             cannot be backed out of"
        );

        let rest = DIALOG_STYLE
            .split(r#"#deepnest-dialog-panel[data-expanded="yes"] {"#)
            .nth(1)
            .expect("the expanded panel has no style, so the button changes nothing on screen");
        let rule = &rest[..rest.find('}').expect("the expanded rule is never closed")];
        assert!(
            rule.contains("position: fixed"),
            "the panel is still laid out inside the shrink-to-fit root, which cannot give it room"
        );
        assert!(
            rule.contains("max-height: none"),
            "the 78vh ceiling is still there, so the expanded panel is no taller than the small one"
        );
        // `inset: 0` is not enough and was measured not enough: a classic scrollbar — every Windows
        // build — takes 15 px of the layout viewport, so a sheet sized by the offsets stopped 15 px
        // short on a page that scrolls and left a strip of the app down its right-hand edge. The
        // units are the viewport's, which include that gutter, and the page is held still besides.
        assert!(
            rule.contains("width: 100vw") && rule.contains("height: 100vh"),
            "the sheet is sized by the layout viewport, so a classic scrollbar leaves a strip of \
             the app showing down the edge of a page that scrolls"
        );
        assert!(
            rule.contains("max-height: none"),
            "a ceiling survived into the expanded rule"
        );
        assert!(
            DIALOG_STYLE.contains("html.deepnest-dialog-locked"),
            "nothing stops the page scrolling behind a sheet that covers it"
        );
        assert!(
            DIALOG_SCRIPT.contains("deepnest-dialog-locked"),
            "the stylesheet has a lock no code ever takes"
        );
        // Taken and given back from both halves of the state — the expansion and whether the panel is
        // on screen — because an expanded panel that has been closed has to hand the page back.
        assert!(
            DIALOG_SCRIPT.contains("expanded && !panel.hidden"),
            "the page stays locked after the panel is closed, so the app cannot scroll at all"
        );

        // The measure the sheet gave up did not disappear: it moved to the column inside it, which
        // is where it belongs — a full-screen sheet whose text ran edge to edge on a 1400 px window
        // is a paragraph the eye loses its place in.
        let column = DIALOG_STYLE
            .split(r#"#deepnest-dialog-panel[data-expanded="yes"] > * {"#)
            .nth(1)
            .expect(
                "the expanded sheet has no column, so its text runs the full width of the window",
            );
        let column = &column[..column.find('}').expect("the column rule is never closed")];
        assert!(
            column.contains("max-width"),
            "the column has no ceiling, so the prose runs the width of the window"
        );
        assert!(
            column.contains("margin-left: auto") && column.contains("margin-right: auto"),
            "the column is not centred in the sheet"
        );

        // And the ball does not float on top of the sheet it opened.
        assert!(
            DIALOG_STYLE.contains(
                r#"#deepnest-dialog-panel[data-expanded="yes"]:not([hidden]) ~ #deepnest-dialog-ball"#
            ),
            "the ball paints over the full-screen sheet's bottom corner"
        );
    }

    #[test]
    fn the_dialog_sends_a_message_and_holds_no_credential_of_its_own() {
        // The box exists, and the one route it calls is the chat route whose path the server scopes
        // the cookie to. What it must never contain is the token: the app's script shares this
        // origin, so a token here is a token the app can read and spend everywhere.
        assert!(DIALOG_SCRIPT.contains("/api/apps/"), "the box never posts");
        assert!(
            DIALOG_SCRIPT.contains("/chat"),
            "the box posts to some other route"
        );
        assert!(
            DIALOG_SCRIPT.contains("credentials"),
            "the cookie rides on that attribute"
        );
        assert!(
            DIALOG_SCRIPT.contains("same-origin"),
            "any other credentials mode stops the cookie being sent"
        );
        assert!(DIALOG_SCRIPT.contains(r#""Content-Type": "application/json""#));
        assert!(
            !DIALOG_SCRIPT.contains("deepnest-token"),
            "the dialog must not read the panel's token meta"
        );
        assert!(
            !DIALOG_SCRIPT.contains("authorization"),
            "the dialog must not carry the control token"
        );
    }

    #[test]
    fn the_dialog_takes_a_pasted_picture_and_sends_it_with_the_message() {
        // The core page could carry words only, and "look at this" is what a screenshot is for.
        // What a screenshot is *for* is the part that is easy to get wrong: `this bit is wrong, do
        // it like that one` is two pictures and one sentence, and a picture parked beside the box
        // has nothing tying it to the sentence it is about. Three things have to hold at once — the
        // paste is caught, the picture lands where the caret was, and its bytes travel in the same
        // body as the message — because any one of them missing is a paste that silently does
        // nothing.
        assert!(
            DIALOG_SCRIPT.contains("clipboardData"),
            "nothing reads the clipboard"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"addEventListener("paste""#),
            "the paste event is never bound"
        );
        assert!(
            DIALOG_SCRIPT.contains("readAsDataURL"),
            "a pasted file is never read"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"indexOf("image/")"#),
            "everything pasted would be taken for a picture"
        );
        // The place, not a list. `setRangeText` is what keeps the marker inside the words: it
        // inserts at the caret and it keeps the box's undo history, which an assignment to `value`
        // would throw away along with the ability to cut the marker back out.
        assert!(
            DIALOG_SCRIPT.contains("setRangeText"),
            "the marker is not inserted into the text"
        );
        assert!(
            DIALOG_SCRIPT.contains("selectionStart"),
            "the insertion point is not the caret"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"return "[image " + id + "]""#),
            "the marker has no number to be referred to by"
        );
        // Read back out of the words: a marker that was deleted is a picture the person decided
        // against, and the order of the markers is the order the request must carry.
        assert!(
            DIALOG_SCRIPT.contains("picturesReferredTo("),
            "the pictures are not read out of the message"
        );
        assert!(
            DIALOG_SCRIPT.contains("ask(text, picturesReferredTo(text)"),
            "the request does not carry the pictures the words mention"
        );
        // The same body the route already reads, with one more key, and only when it is needed.
        assert!(DIALOG_SCRIPT.contains("body.images = images"));
        // Nothing left behind once the message is away, because a picture nobody chose to resend
        // is tokens spent on every later turn of the app's life.
        assert!(
            DIALOG_SCRIPT.contains("forgetAttachments();"),
            "the pictures are still in the box after the message was sent"
        );
        // The strip is gone: a picture beside the box is the shape this change exists to remove.
        assert!(
            !DIALOG_SCRIPT.contains("deepnest-dialog-pictures"),
            "the picture strip is still in the script"
        );
        assert!(
            !DIALOG_STYLE.contains("#deepnest-dialog-pictures"),
            "the picture strip is still in the stylesheet"
        );
        // The token rule from the test above holds here too: a picture does not need a credential.
        assert!(!DIALOG_SCRIPT.contains("deepnest-token"));
        // Colours and layout come from the stylesheet, never from an inline style.
        assert!(DIALOG_STYLE.contains("#deepnest-dialog-picture-note"));
    }

    #[test]
    fn a_picture_travels_with_the_words_that_point_at_it() {
        // The reason the marker is in the text and not in a list: the request's `message` is what
        // the model reads in order, so the reference and the thing referenced arrive in one piece.
        // A message whose picture has been taken out is a message with no marker for it, and the
        // two readings — what the words say and what the request carries — cannot disagree.
        assert!(
            DIALOG_SCRIPT.contains("var pattern = /\\[image (\\d+)\\]/g"),
            "the marker is not parsed out of the words"
        );
        assert!(
            DIALOG_SCRIPT.contains("found.push(attached[index].url)"),
            "a marker does not resolve to the picture it numbers"
        );
        // Deleted marker, deleted picture: `attached` is consulted only through the markers, so an
        // entry nothing refers to is never sent.
        assert!(
            !DIALOG_SCRIPT.contains("body.images = attached"),
            "the request sends every picture that was ever pasted"
        );
        // A marker typed twice is one picture, because one question does not become two by being
        // pointed at twice.
        assert!(
            DIALOG_SCRIPT.contains("if (!taken[id])"),
            "a repeated marker would send its picture twice"
        );
    }

    #[test]
    fn a_picture_joins_the_message_in_one_place_however_it_arrived() {
        // Three ways in — the clipboard, the file picker, the screenshot — and one landing place.
        // This is the assertion that keeps it that way, and it earns its place because the failure
        // it prevents is silent: a picture pushed into `attached` from somewhere else still gets a
        // marker, and the marker is what the request is read from, so the two can name different
        // pictures and nothing on the page would say so.
        assert_eq!(
            DIALOG_SCRIPT.matches("attached.push(").count(),
            1,
            "a picture is attached in more than one place"
        );
        // The reader the clipboard and the picker share, and the two callers that hand it a URL.
        assert_eq!(
            DIALOG_SCRIPT
                .matches("attachPicture(reader.result)")
                .count(),
            1,
            "the clipboard and the file picker no longer land where a picture is attached"
        );
        assert!(
            DIALOG_SCRIPT.contains("attachPicture(url)"),
            "the screenshot does not land where a picture is attached"
        );
        // And the limit is asked at the landing place rather than at each entrance, so a caller
        // written later cannot arrive without it.
        let body = DIALOG_SCRIPT
            .split("function attachPicture(url) {")
            .nth(1)
            .and_then(|rest| rest.split("function takePicture(file, next) {").next())
            .expect("the landing place has no body to read");
        assert!(
            body.contains("MAX_PICTURES"),
            "the picture limit is not checked where every picture arrives: {body}"
        );
    }

    #[test]
    fn a_screenshot_is_taken_by_this_machine_and_not_by_a_browser_picker() {
        // The whole reason the route exists: a page can ask for the screen with `getDisplayMedia`,
        // and what that costs is a browser picker for every single press, plus a system prompt no
        // page can answer for the person in front of it. The picture is taken by the deepnest
        // process instead, which is one press.
        for forbidden in ["getDisplayMedia", "mediaDevices", "getUserMedia"] {
            assert!(
                !DIALOG_SCRIPT.contains(forbidden),
                "{forbidden} puts a picker and a screen-recording prompt in front of every press"
            );
        }
        assert!(
            DIALOG_SCRIPT.contains(
                r#"fetch(routeFor("capture"), { method: "POST", credentials: "same-origin" })"#
            ),
            "the picture is not asked for from the route that takes it"
        );
        // The panel is on the screen the picture is of, so it goes first — and the request goes
        // after it, not before. Read as an order, because the two are one line apart.
        let hidden = DIALOG_SCRIPT
            .find("ball.hidden = true;")
            .expect("nothing makes the dialog disappear before the capture");
        let asked = DIALOG_SCRIPT.find(r#"routeFor("capture")"#).unwrap();
        assert!(
            hidden < asked,
            "the picture is asked for while the dialog is still over the screen"
        );
        // And it waits for the frame that carries that, because asking on the next tick is asking
        // before the browser has painted.
        assert!(
            DIALOG_SCRIPT.contains("window.requestAnimationFrame(function () {"),
            "the capture does not wait for a frame at all"
        );
        assert!(
            DIALOG_SCRIPT.contains("window.requestAnimationFrame(next);"),
            "the capture waits one frame, which was measured to be enough on a warm tab and not \
             on one that had just loaded"
        );
    }

    #[test]
    fn the_cropped_screenshot_fits_what_a_message_may_carry() {
        // The whole screen arrives as a `data:` URL — 8.3 megapixels of 4K — and the largest
        // message this server accepts is bounded. What the crop produces is scaled on its long edge
        // before it becomes an attachment, and never scaled up: a small region is already the size
        // to send it at.
        assert!(
            DIALOG_SCRIPT.contains("var CAPTURE_LONGEST = 1600;"),
            "the capture has no ceiling on its long edge"
        );
        assert!(
            DIALOG_SCRIPT.contains("Math.min(1, CAPTURE_LONGEST / Math.max(width, height))"),
            "the crop is scaled up, or not scaled at all"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"canvas.toDataURL("image/png")"#),
            "the region is not turned into the form an attachment is carried in"
        );
        assert!(
            DIALOG_SCRIPT.contains("object-fit: contain")
                || DIALOG_STYLE.contains("object-fit: contain"),
            "the frame is cropped to the viewport, so part of the screen is unreachable"
        );
        // The rectangle is dragged over the frame as it is drawn, and `contain` letterboxes it: the
        // element's box and the picture's box are different rectangles, so the selection has to be
        // mapped back through the scale before it is cropped.
        assert!(
            DIALOG_SCRIPT.contains("function drawnFrame()"),
            "the selection is not mapped from the viewport back to picture pixels"
        );
    }

    #[test]
    fn the_screenshot_sheet_is_its_own_surface_with_its_own_escape() {
        assert!(
            DIALOG_SCRIPT.contains(r#""deepnest-dialog-shot""#),
            "there is no sheet to drag a region on"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"shot.addEventListener("pointerdown""#)
                && DIALOG_SCRIPT.contains(r#"shot.addEventListener("pointermove""#),
            "nothing reads the drag"
        );
        // One Escape must do one thing. The page underneath binds Escape to closing the panel, so
        // the sheet stops the event rather than letting both answers run.
        assert!(
            DIALOG_SCRIPT.contains("event.stopPropagation();"),
            "the sheet's keyboard handling leaks to the page under it"
        );
        assert!(
            DIALOG_STYLE.contains("#deepnest-dialog-shot {"),
            "the sheet is styled nowhere"
        );
        // `all: initial` resets `display`, so a hidden surface is only hidden if the sheet says so
        // — the same trap the picker has above.
        assert!(
            DIALOG_STYLE.contains("#deepnest-dialog-shot[hidden]"),
            "`all: initial` resets `[hidden]`, so the sheet would be drawn"
        );
        // A press on the bar must not start a region. Measured in Chrome: the first version of the
        // drag handler took the press on "Use this part" for the start of a selection, and its
        // release cleared that selection and disabled the button — so the button was disabled by
        // the very event that was about to press it, and the crop never happened.
        assert!(
            DIALOG_SCRIPT.contains("shotBar.contains(event.target)"),
            "a press on the bar is taken for the start of a region"
        );
        // The button is a sibling of Attach in the row, because both mean "point at something".
        let attach = DIALOG_SCRIPT.find("form.appendChild(attach);").unwrap();
        let capture = DIALOG_SCRIPT.find("form.appendChild(capture);").unwrap();
        assert!(
            attach < capture,
            "the screenshot button is not in the input row beside Attach"
        );
        assert!(
            DIALOG_STYLE.contains("#deepnest-dialog-capture"),
            "the button is styled nowhere"
        );
    }

    #[test]
    fn cancelling_the_screenshot_gives_the_dialog_back() {
        // Measured in Chrome from a cold start: press Screenshot, press Cancel, and the ball and the
        // panel are both still hidden — the page is left looking like an app that has no dialog, and
        // reloading it is the only way back. The capture hides them so they are not in their own
        // picture, so every way out of the sheet has to put them back, and Cancel was the one exit
        // that passed `closeShot(true)` — an argument the function never took — instead of calling
        // the restore its three neighbours call beside it.
        let anchor = r#"shotCancel.addEventListener("click""#;
        let start = DIALOG_SCRIPT
            .find(anchor)
            .expect("the sheet has no cancel of its own");
        let handler = &DIALOG_SCRIPT[start..];
        let handler = &handler[..handler.find("\n  });").expect("the handler ends")];
        assert!(
            !handler.contains("closeShot(true)"),
            "Cancel hands `closeShot` an argument it does not take: {handler}"
        );
        assert!(
            handler.contains("restorePanel()"),
            "cancelling the screenshot takes the ball and the panel with it: {handler}"
        );
    }

    #[test]
    fn the_dialog_takes_a_file_the_same_way_it_takes_a_picture() {
        // A file is the picture case with one difference that decides the whole design: it has a
        // name. `[file report.csv]` is the marker, so what the person's sentence points at and what
        // the model matches the contents to are the same string. The three ways a file arrives —
        // pasted, dropped, chosen — all have to reach that one insertion point, because a feature
        // that works from the clipboard and does nothing from the file picker reads as broken.
        assert!(
            DIALOG_SCRIPT.contains(r#"return "[file " + name + "]""#),
            "a file's marker does not carry its name"
        );
        assert!(
            DIALOG_SCRIPT.contains("filesReferredTo("),
            "the files are not read back out of the message"
        );
        assert!(
            DIALOG_SCRIPT.contains("ask(text, picturesReferredTo(text), filesReferredTo(text))"),
            "the request does not carry the files the words name"
        );
        assert!(
            DIALOG_SCRIPT.contains("body.files = files.map("),
            "the files key is added whether or not there are files"
        );
        // Markers have to be tellable apart, and by the same reading that resolves them: the words
        // in front of the bracket.
        assert!(
            DIALOG_SCRIPT.contains("var pattern = /\\[file ([^\\]\\n]+)\\]/g"),
            "the file marker is not parsed, or is parsed the same shape as a picture's"
        );
        // Dropping: without `preventDefault` the browser navigates to the file instead.
        assert!(
            DIALOG_SCRIPT.contains(r#"addEventListener("dragover""#),
            "a dropped file would open in the browser"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"addEventListener("drop""#),
            "nothing takes a dropped file"
        );
        // Choosing: a hidden input a button drives, so the dialog keeps its shape and a keyboard
        // still reaches it.
        assert!(
            DIALOG_SCRIPT.contains(r#""deepnest-dialog-picker""#)
                && DIALOG_SCRIPT.contains(r#""deepnest-dialog-attach""#),
            "there is no way to choose a file that is not on the clipboard"
        );
        assert!(
            DIALOG_STYLE.contains("#deepnest-dialog-picker[hidden]"),
            "`all: initial` resets `[hidden]`, so the picker would be drawn"
        );
        assert!(
            DIALOG_STYLE.contains("#deepnest-dialog-attach"),
            "the button is styled nowhere"
        );
        // The paste path no longer insists on `image/*`: a spreadsheet copied out of a file manager
        // arrives the same way, and dropping it was a paste that silently did nothing.
        assert!(
            DIALOG_SCRIPT.contains(r#"if (item.kind === "file") {"#),
            "only pictures survive a paste"
        );
        // The bytes go in the body, not a path: nothing here names a file on disk for the server to
        // open, and the base64 prefix the data URL carries is dropped before it travels.
        assert!(
            DIALOG_SCRIPT.contains("readAsDataURL"),
            "a file's bytes are never read"
        );
        assert!(
            DIALOG_SCRIPT.contains("reader.result.slice(comma + 1)"),
            "the data: prefix travels to the server instead of being dropped here"
        );
        assert!(
            !DIALOG_SCRIPT.contains("file_path"),
            "the dialog names a path for the server to read"
        );
        // The name is cleaned where the person can see the marker that results, because the server
        // refuses a name a marker cannot hold.
        assert!(
            DIALOG_SCRIPT.contains("function fileNameOf("),
            "a name is used without the characters a marker cannot hold being taken out"
        );
    }

    #[test]
    fn the_dialog_draws_a_message_that_was_only_a_picture() {
        // The read-back half of the paste: a message sent as a screenshot alone has no text in the
        // record, so a transcript that drew `turn.user` drew an empty row and the answer hung
        // under nothing. The picture is what the turn was about, and the page has to say so.
        assert!(
            DIALOG_SCRIPT.contains("turn.pictures"),
            "the transcript never reads the picture count"
        );
        assert!(
            DIALOG_SCRIPT.contains("picturesIn("),
            "there is no phrase for a number of pictures"
        );
        // The words are used when they are there — the file has no text only sometimes. A message
        // that was a picture, or a file, and nothing else still gets a line saying what it was.
        assert!(
            DIALOG_SCRIPT.contains("turn.user || (pictures + files > 0"),
            "an empty question is drawn as an empty line"
        );
        // And a question that had both says what came with it.
        assert!(DIALOG_SCRIPT.contains("\"with \" + withWhat(pictures, files)"));
        assert!(DIALOG_SCRIPT.contains("deepnest-pictures"));
        // `all: initial` means an unstyled line inherits nothing, so it has to be in the sheet.
        assert!(DIALOG_STYLE.contains("#deepnest-dialog-transcript .deepnest-pictures"));
    }

    #[test]
    fn the_dialog_stops_refusing_pictures_on_the_apps_own_channel() {
        // What this can and cannot prove, stated rather than implied: it is a search of the script,
        // so it sees the sentence that told a person pictures go through the other dialog and it
        // does not see which element a `appendChild` sits inside. The channel's own behaviour — the
        // screenshot button drawn, the picture in the body the agent route accepts — is measured in
        // a real browser, not here. What is pinned is the refusal coming back.
        assert!(
            !DIALOG_SCRIPT.contains("pictures and files go through"),
            "the dialog still tells the app's channel that pictures have to go elsewhere"
        );
        assert!(
            DIALOG_SCRIPT.contains("files go through deepnest's own dialog"),
            "nothing says what happens to a file on the app's channel"
        );
    }

    #[test]
    fn the_transcript_counts_files_instead_of_pouring_them_into_the_chat() {
        // The record holds what the model was shown: the words, then the files' contents. The page
        // is showing a person what they said. A csv inside a chat line is a screen of data where a
        // sentence used to be, so the count is what is drawn — the same trade `pictures` makes.
        assert!(
            DIALOG_SCRIPT.contains("turn.files || 0"),
            "the transcript never reads the file count"
        );
        assert!(
            DIALOG_SCRIPT.contains("function filesIn("),
            "there is no phrase for a number of files"
        );
        assert!(
            DIALOG_SCRIPT.contains("function withWhat(pictures, files)"),
            "a message with both kinds says only one of them"
        );
        assert!(
            DIALOG_SCRIPT.contains("\"with \" + withWhat(pictures, files)"),
            "a question that named files does not say so"
        );
    }

    /// A turn read as one list of calls with the answer under it says nothing about why the agent
    /// changed what it was doing. The record has a line per round that spoke, and the host reading
    /// the transcript set the rule on 2026-11-02T21:14: every message separates one batch of calls
    /// from the next. So the body of a turn is the rounds in order — words, calls, words, calls —
    /// and only the answer comes last.
    #[test]
    fn the_words_between_the_calls_are_drawn_between_them() {
        assert!(
            DIALOG_SCRIPT.contains("turn.said"),
            "the page never reads the prose the record kept between the calls"
        );
        assert!(
            DIALOG_SCRIPT.contains("renderStream(turn, live)"),
            "the body of the turn is not drawn as one ordered stream"
        );

        // The order inside the stream: a round's words before that round's calls, because a
        // sentence that introduces what it is about to do belongs above it.
        let stream = DIALOG_SCRIPT
            .split("function renderStream(turn, live)")
            .nth(1)
            .expect("the stream is never built");
        let said = stream
            .find("renderNarrated(turn, round, text)")
            .expect("a round's words are never drawn");
        let calls = stream
            .find("renderCalls(turn, mine, live)")
            .expect("a round's calls are never drawn");
        assert!(
            said < calls,
            "the calls are drawn before the sentence that introduced them"
        );
        assert!(
            stream.contains("sort(function (a, b)"),
            "the rounds are not drawn in the order they happened"
        );

        // And the answer after all of it: it is what the turn ended with.
        let turn = DIALOG_SCRIPT
            .split("function renderTurn(turn, live, number)")
            .nth(1)
            .expect("nothing draws a turn");
        let body = turn
            .find("renderStream(turn, live)")
            .expect("the turn's body is never drawn");
        let answer = turn
            .find(r#"said.className = "deepnest-said""#)
            .expect("the answer is never drawn");
        assert!(
            body < answer,
            "the answer is drawn before the calls that led to it"
        );

        // The line is the answer's own renderer, dimmed — not a second renderer of Markdown.
        assert!(
            DIALOG_SCRIPT.contains(r#"box.className = "deepnest-said deepnest-narrated""#),
            "the words between the calls are drawn by something other than the answer's renderer"
        );
        assert!(
            DIALOG_STYLE.contains("#deepnest-dialog .deepnest-narrated"),
            "the line has no style of its own, so it reads as the answer and only looks misordered"
        );
        assert!(
            DIALOG_STYLE.contains("#deepnest-dialog-transcript .deepnest-stream"),
            "`all: initial` leaves the stream inline, so its rounds would share one line"
        );
    }

    /// The two levels the host asked for on 2026-11-02T21:14: a folded batch opens onto rows of
    /// **tool name and intent**, and a row opens onto the **arguments it was given and the answer
    /// it got**. Anything else is either a wall of arguments or a row that cannot be audited.
    #[test]
    fn a_call_is_read_by_its_intent_and_audited_by_its_arguments() {
        let call = DIALOG_SCRIPT
            .split("function renderCall(turn, call, index, live)")
            .nth(1)
            .expect("nothing draws a call");
        let row = &call[..call.find("function callPart").unwrap_or(call.len())];

        // The reason first, with the argument only as the fallback for a call that stated none.
        assert!(
            row.contains("call.intent || call.what"),
            "the row does not lead with what the model said it was trying to do"
        );
        // The argument is still reachable from the same row, without a third press.
        assert!(
            row.contains("what.title = call.what"),
            "the argument the call was about is thrown away when there is an intent"
        );

        // And one disclosure, holding both halves — arguments first, because that is the order
        // they happened in.
        let opened = row
            .find("if (call.input || call.output)")
            .expect("a call that carries arguments cannot be opened");
        let input = row
            .find(r#"callPart("input", call.input)"#)
            .expect("the arguments the call was given are not drawn");
        let output = row
            .find(r#"callPart("output", call.output)"#)
            .expect("the answer the call got is not drawn");
        assert!(
            opened < input && input < output,
            "the disclosure does not hold the arguments and then the answer"
        );
        assert!(
            row.contains(r#"summary.textContent = "input and output""#),
            "the fold still says only `output`, so the arguments are unfindable"
        );
        assert!(
            DIALOG_STYLE.contains(".deepnest-call-part-name"),
            "the two halves are not labelled, so a row of JSON says nothing about which half it is"
        );
    }

    #[test]
    fn the_transcript_shows_each_call_and_not_only_how_many_there_were() {
        // The defect: the transcript said "ran 12 tools" and nothing else, so which file was read,
        // what the shell was told to run, and whether a call was denied or attempted were all
        // unknowable from the page — while the file the route reads had every one of them.
        assert!(
            DIALOG_SCRIPT.contains("renderCalls"),
            "the calls the agent made are not drawn"
        );
        assert!(
            DIALOG_SCRIPT.contains("deepnest-call-name"),
            "a row does not say which tool ran"
        );
        assert!(
            DIALOG_SCRIPT.contains("deepnest-call-what"),
            "a row does not say what the call was about"
        );
        // Three endings and a fourth word for an ending the file does not name. `ok` is never the
        // fallback: a call with no answer is a call with no answer.
        for word in [r#""failed""#, r#""refused""#, r#""done""#, r#""running""#] {
            assert!(
                DIALOG_SCRIPT.contains(&format!("return {word}")) || DIALOG_SCRIPT.contains(word),
                "a row cannot say {word}"
            );
        }
        assert!(
            DIALOG_SCRIPT.contains("turn.calls"),
            "the rows are not read from the turn"
        );
        // The output is behind a disclosure, and a poll must not shut it: the transcript is
        // rebuilt every time the file grows, which while a turn runs is every round.
        assert!(
            DIALOG_SCRIPT.contains(r#"createElement("details")"#),
            "the output is not collapsed"
        );
        assert!(
            DIALOG_SCRIPT.contains("openedCalls"),
            "a disclosure shuts itself on the next poll"
        );
        // Every one of those strings came from a model or from a file, so none of them is markup.
        // The word appears in the file's own comment about the rule; what must not appear is a
        // line that assigns to it.
        assert!(
            !DIALOG_SCRIPT.contains("innerHTML =")
                && !DIALOG_SCRIPT.contains("insertAdjacentHTML("),
            "the transcript builds markup instead of nodes"
        );
        for selector in [
            "#deepnest-dialog-transcript .deepnest-call-name",
            "#deepnest-dialog-transcript .deepnest-call-state",
            "#deepnest-dialog-transcript .deepnest-call-refused .deepnest-call-state",
            "#deepnest-dialog-transcript .deepnest-call-out pre",
        ] {
            assert!(DIALOG_STYLE.contains(selector), "{selector} is unstyled");
        }
    }

    #[test]
    fn the_calls_of_one_response_are_one_group() {
        // A model that asks six things in one answer made one decision, not six. Six equal rows
        // said otherwise, and a turn of twenty calls was twenty rows to read past before the
        // answer underneath them.
        assert!(
            DIALOG_SCRIPT.contains("groupsOf"),
            "the calls are not split by the response that asked"
        );
        assert!(
            DIALOG_SCRIPT.contains("call.round"),
            "a row carries no number to group by"
        );
        // A batch of one keeps its bare row: a fold around a single line hides nothing and costs
        // the person a press.
        assert!(
            DIALOG_SCRIPT.contains("group.calls.length === 1"),
            "a lone call is wrapped in a fold anyway"
        );
        assert!(
            DIALOG_SCRIPT.contains("deepnest-calls-group"),
            "a batch has no group to be drawn into"
        );
        assert!(
            DIALOG_SCRIPT.contains("tool calls"),
            "a closed batch does not say how much is inside it"
        );
        // The rule the calls' own disclosures already follow: while a turn runs the transcript is
        // rebuilt every round, and a batch that shut itself would be one nobody could read.
        assert!(
            DIALOG_SCRIPT.contains("openedGroups"),
            "a batch shuts itself on the next poll"
        );
        assert!(
            !DIALOG_SCRIPT.contains("innerHTML =")
                && !DIALOG_SCRIPT.contains("insertAdjacentHTML("),
            "the batch builds markup instead of nodes"
        );
        for selector in [
            "#deepnest-dialog-transcript .deepnest-calls-group > summary",
            "#deepnest-dialog-transcript .deepnest-calls-group > summary::before",
            "#deepnest-dialog-transcript .deepnest-calls-group-rows",
        ] {
            assert!(DIALOG_STYLE.contains(selector), "{selector} is unstyled");
        }
    }

    #[test]
    fn the_answer_is_drawn_as_markdown_without_turning_it_into_markup() {
        // The model answers in Markdown; the transcript showed the source. Rendering it is the
        // fix, and rendering it by building HTML from a model's words would be a hole in the page.
        for part in [
            "renderWords",
            "withInline",
            "createElement(\"li\")",
            "createElement(\"pre\")",
        ] {
            assert!(DIALOG_SCRIPT.contains(part), "{part} is missing");
        }
        // Links are the one thing a rendered answer can make the page *do*, so only the two
        // schemes that are documents are links, and none of them may reach back into this page.
        assert!(
            DIALOG_SCRIPT.contains("https?:\\/\\/"),
            "the link pattern does not restrict the scheme"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"link.rel = "noopener noreferrer""#),
            "a link in an answer can reach into this page"
        );
        let words = DIALOG_SCRIPT
            .find("function renderWords(text, what)")
            .expect("the renderer exists");
        let body = &DIALOG_SCRIPT[words..];
        let body = &body[..body.find("\n  }").expect("it ends")];
        assert!(
            !body.contains("innerHTML") && !body.contains("insertAdjacentHTML"),
            "the renderer assembles markup"
        );
    }

    #[test]
    fn every_copy_control_says_which_exchange_it_is_in() {
        // Two scopes of copy control (a block, and the whole answer) times six exchanges was
        // twelve controls with two names between them. Measured in Chrome's own accessibility tree
        // against six exchanges: the announced names were "Copy this code block" and "Copy this
        // answer", six of each, with nothing saying which exchange a control belonged to — so a
        // person with a screen reader could copy the wrong answer twice before noticing.
        assert!(
            DIALOG_SCRIPT.contains("function copyNames(turn, number)"),
            "the controls have no per-exchange name to share"
        );
        // Named by what was asked, which is the one thing about a turn a person recognizes; the
        // position is the fallback for a message that carried only a picture and has no words.
        assert!(
            DIALOG_SCRIPT.contains(r#"where: 'the answer to "' + question + '"'"#)
                && DIALOG_SCRIPT.contains(r#"answer: 'Copy the answer to "' + question + '"'"#),
            "the answer is not named by the question it answers"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"answer: "Copy the answer in " + place"#),
            "a message with no words has no name to fall back on"
        );
        // A block says which block, in which answer, and only bothers with an ordinal when there
        // is more than one.
        assert!(
            DIALOG_SCRIPT.contains("function blockLabel(language, what, ordinal, total)"),
            "a block is named without saying which block it is"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"" of " + total + " in " + what"#),
            "two blocks in one answer are named the same"
        );
        assert!(
            DIALOG_SCRIPT.contains("var names = copyNames(turn, number);"),
            "the names are built but never used"
        );
        // The old fixed words are gone from the code. They are quoted in the comment above, which
        // is where this repository records what a fix replaced — so the assertion is about the
        // control's argument, not about the phrase being absent from the file.
        assert!(
            !DIALOG_SCRIPT.contains(r#"copyControl("deepnest-answer-copy", "Copy this answer""#)
                && !DIALOG_SCRIPT.contains(r#""Copy this code block","#),
            "a control still carries the name that said nothing"
        );
    }

    #[test]
    fn the_conversation_can_be_reached_by_a_keyboard() {
        // The transcript is the one box in the dialog that scrolls on its own — `overflow-y: auto`,
        // bounded now by the room the panel has left rather than by a cap of its own — and a box a
        // keyboard cannot focus is a box a keyboard cannot scroll. Measured in Chrome with real key presses, before this: the tab order ran
        // from the ball to "Conversations", then through the twelve copy buttons *inside* the
        // transcript, then on to the jump button and the message box. The transcript itself never
        // took focus, so with a keyboard the answers above the fold could not be read at all.
        //
        // The reading is about reach rather than about scrolling: focused by script, the box did
        // move on PageDown in the same browser. What was missing was the way in.
        assert!(
            DIALOG_SCRIPT.contains(r#"transcript.setAttribute("tabindex", "0")"#),
            "the transcript is not in the tab order, so a keyboard cannot reach the conversation"
        );
        // `role="log"` and its label were already there; the tab stop is what makes them reachable,
        // and a test that dropped either half would leave a box announced to nobody.
        assert!(
            DIALOG_SCRIPT.contains(r#"transcript.setAttribute("role", "log")"#),
            "the conversation is not announced as a log"
        );
        assert!(
            DIALOG_SCRIPT
                .contains(r#"transcript.setAttribute("aria-label", "This app's conversation")"#),
            "the conversation has no name to announce"
        );
        // A box that takes focus has to show it, and inside its own edge: drawn outside, the ring
        // lands on the jump button and the message box beneath.
        assert!(
            DIALOG_STYLE.contains("#deepnest-dialog-transcript:focus-visible"),
            "the transcript takes focus without saying so"
        );
        assert!(
            DIALOG_STYLE.contains("outline-offset: -2px"),
            "the focus ring is drawn outside the box it belongs to"
        );
    }

    #[test]
    fn an_exchange_says_when_it_was_asked_in_the_readers_own_clock() {
        // The record stores UTC (`...Z`) and the page printed its digits unchanged, so on a UTC+8
        // machine a conversation held at 15:10 was listed as `07:10` and an exchange asked at
        // 23:40Z was dated to the previous day. Measured in Chrome with two fixed instants: the
        // drawer read `2026-11-02 07:10` while the browser's own clock said 15:10.
        //
        // The transcript said nothing at all about when anything happened — measured, no element
        // under a turn carried a time — so two exchanges that read the same were told apart by
        // nothing.
        assert!(
            DIALOG_SCRIPT.contains("function instantOf(at)"),
            "the page never turns a record's instant into a clock reading"
        );
        assert!(
            DIALOG_SCRIPT.contains("var instant = new Date(at);"),
            "the instant is not converted, so the page prints the record's zone"
        );
        // The record keeps its own precision where a machine reads it.
        assert!(
            DIALOG_SCRIPT.contains(r#"when.setAttribute("datetime", turn.at)"#),
            "the drawn time is not tied to the instant it came from"
        );
        // Today loses the day, because the reader is in it; another day keeps it, because a bare
        // `15:10` from last week reads as this afternoon.
        assert!(
            DIALOG_SCRIPT.contains("sameLocalDay(instant, new Date())"),
            "every exchange draws the same shape whether it was today or last week"
        );
        assert!(
            DIALOG_SCRIPT.contains("function dayOf(instant)"),
            "a time from another day cannot say which day"
        );
        // A record that cannot be parsed is a record with no time, not a page drawing `NaN`.
        assert!(
            DIALOG_SCRIPT.contains("return isNaN(instant.getTime()) ? null : instant;"),
            "an unreadable timestamp becomes text on the page"
        );
        // The question lives in its own element so the time can share the row: a line of its own
        // would cost every exchange the height #85 and #86 spent two cycles recovering. Measured,
        // the row is 17 px with the time in it and the exchanges stayed 96 and 80 px tall.
        assert!(
            DIALOG_SCRIPT.contains(r#"words.className = "deepnest-asked-words";"#),
            "the question and the time are one text node, so the time cannot be placed"
        );
        assert!(
            DIALOG_STYLE.contains("#deepnest-dialog-transcript .deepnest-asked-words"),
            "the question has no rule of its own to be laid out by"
        );
        // Two halves of the row: the words take what is left and wrap there, the time keeps its own
        // width. Measured against a 192-character question that wrapped to 87 px: the time stayed
        // on one line at the top of it, and nothing crossed the transcript's right edge.
        for needed in [
            "justify-content: space-between",
            "flex: 1 1 auto",
            "#deepnest-dialog-transcript .deepnest-turn-time",
            "flex: none",
            "white-space: nowrap",
        ] {
            assert!(DIALOG_STYLE.contains(needed), "{needed} is missing");
        }
        // `all: initial` resets `display` to `inline` and the font and colour to the page's own,
        // which inside this panel is 16 px black on a dark box — so each of those is written back.
        // The size itself is read from the token block now, so the assertion is that the rule states
        // a font at all rather than that it states a particular one.
        for needed in ["all: initial", "display: block", "font: "] {
            assert!(DIALOG_STYLE.contains(needed), "{needed} is missing");
        }
        let rule = DIALOG_STYLE
            .split("#deepnest-dialog-transcript .deepnest-code-more {")
            .nth(1)
            .expect("the fold control has a selector and no rule");
        let rule = &rule[..rule
            .find('}')
            .expect("the fold control's rule never closes")];
        assert!(
            rule.contains("font: "),
            "the fold control writes no font, so `all: initial` leaves it the browser's"
        );
    }

    #[test]
    fn a_dialog_can_be_opened_without_walking_the_page() {
        // The dialog's root is appended to `body` last, so its ball is the *last* tab stop in the
        // document. Measured in Chrome through the browser's own key pipeline: seven presses of Tab
        // reached it on a page with six app controls, twenty-nine on a page with twenty-eight —
        // the app's own count, plus one, every time. Nothing downstream was broken: Enter on the
        // ball opened the panel with the caret in the message box, Escape closed it and gave the
        // ball its focus back.
        assert!(
            DIALOG_SCRIPT.contains(r#"if (event.key.toLowerCase() !== "k") {"#),
            "nothing on the page answers to a chord"
        );
        assert!(
            DIALOG_SCRIPT.contains("if (!event.metaKey && !event.ctrlKey) {"),
            "a bare `k` would open the panel, taking that letter from every field in the app"
        );
        // Each of these is a case where the panel must stay shut, and every one of them was
        // measured from a closed panel — the first run of that probe read `Ctrl+Shift+K` as
        // opening the panel, which was the earlier chord still holding it open.
        assert!(
            DIALOG_SCRIPT
                .contains("if (event.altKey || event.shiftKey || event.defaultPrevented || event.isComposing) {"),
            "the chord is taken even from the app that had already claimed it"
        );
        // The guard only means something if it runs before the panel opens: an app's own handler
        // runs first and `preventDefault` is how it says the chord is its own. Measured on a page
        // that binds the same chord for a palette: the app's handler fired on every press and the
        // panel never opened.
        let chord = DIALOG_SCRIPT
            .find(r#"if (event.key.toLowerCase() !== "k") {"#)
            .expect("the chord is wired");
        let body = &DIALOG_SCRIPT[chord..];
        let body = &body[..body.find("\n  });").expect("the handler ends")];
        assert!(
            body.find("event.preventDefault();")
                .expect("the chord claims the key")
                < body.find("show(true);").expect("the chord opens the panel"),
            "the panel opens before the key is claimed: {body}"
        );
        assert!(
            !body.contains("\"Escape\""),
            "the chord handler swallows the key that closes the panel"
        );
        // A shortcut only the person who wrote it knows is not a way in: the ball names it, to a
        // screen reader through `aria-keyshortcuts` and to everyone else through its tooltip.
        assert!(
            DIALOG_SCRIPT
                .contains(r#"ball.setAttribute("aria-keyshortcuts", "Control+K Meta+K");"#),
            "the shortcut is not declared to assistive technology"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#""deepnest — " + (appleKeyboard ? "⌘K" : "Ctrl+K")"#),
            "the ball does not say how to reach it, or says it in the wrong modifier"
        );
        // The dialog gets no say over a panel that is closed — the rule the Escape handler above
        // already followed, and the reason a bare `/` or `j` reaches the app's own fields.
        assert!(
            DIALOG_SCRIPT.contains(r#"if (event.key === "Escape" && !panel.hidden) {"#),
            "Escape is taken from the app while the panel is shut"
        );
    }

    #[test]
    fn the_conversation_takes_the_height_the_panel_has_left() {
        // The panel and the conversation each carried a ceiling, and the pair of them kept a single
        // exchange out of sight. Measured in Chrome at 840, 1100 and 1400 px viewports: the panel
        // was 512 px at all three (61%, 47% and 37% of the screen), the conversation's window was
        // 280 px of it, and one exchange came to 365 px once its code block folded (#85) — so the
        // answer that had just been written could not be read whole at any window size.
        //
        // Raising only the panel's ceiling was not the fix: the panel is sized by its content, and
        // the content was capped first. Measured, that bought 280 → 288 px. Both had to move.
        assert!(
            DIALOG_STYLE.contains("max-height: min(44rem, 78vh)"),
            "the panel still refuses the height the viewport has"
        );
        // The declaration form, semicolon and all: the comment above the rule records the cap this
        // replaced, and an assertion that only looked for the words would fail on that record.
        assert!(
            !DIALOG_STYLE.contains("max-height: 18rem;"),
            "the conversation still caps itself, so the panel's room never reaches it"
        );
        // What bounds it instead is the room left after the composer: it flexes, and `min-height: 0`
        // is what lets it shrink below its content when the panel is short.
        assert!(
            DIALOG_STYLE.contains("flex: 1 1 auto"),
            "the conversation does not take the room the panel has left"
        );
        assert!(
            DIALOG_STYLE.contains("min-height: 0"),
            "the conversation cannot shrink below its content, so a short panel overflows"
        );
        // Measured after: window 424 px at an 840 px viewport and 472 px from 1100 up, transcripts
        // 1.7 and 1.5 windows tall, and the newest exchange visible whole for the first time.
        //
        // A ceiling that is only a ceiling must not make an empty conversation taller: measured
        // with nothing to show, the panel is 232 px — the same as before this change.
        assert!(
            !DIALOG_STYLE.contains("min-height: 6rem"),
            "the conversation holds a floor, so an empty panel is taller than its composer needs"
        );
    }

    #[test]
    fn the_transcript_yields_to_a_reader_who_scrolled_up_and_offers_the_way_back() {
        // A transcript that scrolls itself while it is being written to cannot be read while the
        // agent works, which is the one moment reading it is worth something.
        assert!(
            DIALOG_SCRIPT.contains("function atTheLatest()"),
            "there is no single answer to where the reader is"
        );
        assert!(
            DIALOG_SCRIPT.contains("offerTheLatest"),
            "nothing decides whether the way back is offered"
        );
        assert!(
            DIALOG_SCRIPT.contains("deepnest-dialog-jump"),
            "the way back has no control"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"addEventListener("scroll""#),
            "the control does not follow the reader"
        );
        // Offered, not taken: the only thing the button does is move the reader when pressed.
        let press = DIALOG_SCRIPT
            .find("jump.addEventListener(\"click\"")
            .expect("the control is wired");
        let handler = &DIALOG_SCRIPT[press..];
        let handler = &handler[..handler.find("\n  });").expect("the handler ends")];
        assert!(
            handler.contains("transcript.scrollTop = transcript.scrollHeight"),
            "the press does not go to the newest line: {handler}"
        );
        assert!(
            DIALOG_STYLE.contains("#deepnest-dialog-jump"),
            "the control is unstyled"
        );
    }

    #[test]
    fn a_code_block_in_an_answer_can_be_taken_out_of_it() {
        // An answer here is usually code, and code is written to be used somewhere else. Before
        // this, the only way out of a fenced block was to select it by hand — through a `pre` that
        // wrapped, so the selection picked up the dialog's own line breaks.
        assert!(
            DIALOG_SCRIPT.contains("function fencedBlock(language, source, what, ordinal, total)"),
            "a fenced block is drawn without the language its fence named"
        );
        assert!(
            DIALOG_SCRIPT.contains("line.slice(3).trim()"),
            "the language on the fence's own line is dropped"
        );
        // Two scopes, because they are two different jobs: one block of code, or everything the
        // answer said.
        for control in ["deepnest-code-copy", "deepnest-answer-copy"] {
            assert!(
                DIALOG_SCRIPT.contains(control),
                "there is no {control} control"
            );
            assert!(DIALOG_STYLE.contains(control), "{control} is unstyled");
        }
        // `navigator.clipboard` is absent or rejects outside a secure context, and `127.0.0.1`
        // is one while a LAN address a future build is served from is not — so the older route is
        // wired rather than assumed unnecessary.
        assert!(
            DIALOG_SCRIPT.contains("navigator.clipboard.writeText"),
            "the clipboard is written through one route only"
        );
        assert!(
            DIALOG_SCRIPT.contains("document.execCommand(\"copy\")"),
            "a page that is not a secure context has no way to copy"
        );
        // The control reports what the press did. A copy button that looks the same whether it
        // wrote the clipboard or not is a button nobody can trust.
        assert!(
            DIALOG_SCRIPT.contains("data-copied"),
            "the control does not show what the press did"
        );
    }

    #[test]
    fn the_copy_of_an_answer_is_assembled_from_nodes_like_the_answer_itself() {
        // The words being copied came from a model. Building a copy control out of a template
        // string would put them back into markup, which is the hole the renderer exists to avoid.
        let start = DIALOG_SCRIPT
            .find("// ---- Taking the answer out of the page")
            .expect("the copy section exists");
        let section = &DIALOG_SCRIPT[start..];
        let end = section
            .find("\n  function renderTurn(")
            .expect("the section ends where the turn begins");
        let section = &section[..end];
        assert!(
            !section.contains("innerHTML") && !section.contains("insertAdjacentHTML"),
            "the copy controls assemble markup"
        );
        // What is copied is the model's own source, not the drawn nodes: the person pastes it
        // somewhere that reads Markdown, and re-serialising the DOM would be a second renderer.
        // The block is now drawn one element per line, so the text no longer arrives in one
        // assignment — but the control still receives `source` itself, which is the property that
        // matters: what a person copies must not be the boxes the block was laid out with.
        assert!(
            section.contains("code.textContent = source")
                || (section.contains("copyControl(") && section.contains("source,")),
            "the block is not written as text, or the control does not receive the source"
        );
    }

    #[test]
    fn the_answer_is_laid_out_as_blocks_and_not_one_run_on_paragraph() {
        // The renderer built the right nodes and the stylesheet still drew them wrong: the reset at
        // the top of `dialog.css` sets `display` on every descendant and its initial value is
        // `inline`. Measured in Chrome against the running binary, `P`, `H4`, `UL`, `OL` and `LI`
        // all computed to `inline` — the answer's paragraphs ran together, its headings were the
        // size of the text around them, and its lists lost their bullets while keeping their words.
        // So every element the renderer creates says what it is, and this pins the ones that were
        // missing rather than all of them one at a time.
        for selector in [
            "#deepnest-dialog .deepnest-said p",
            "#deepnest-dialog .deepnest-said ul",
            "#deepnest-dialog .deepnest-said ol",
            "#deepnest-dialog .deepnest-said h3",
            "#deepnest-dialog .deepnest-said li",
        ] {
            assert!(DIALOG_STYLE.contains(selector), "{selector} has no layout");
        }
        assert!(
            DIALOG_STYLE.contains("display: list-item"),
            "a list item is not a list item, so it draws no marker"
        );
        // And the `li` carries its own numbering: the reset gives it `disc` whatever the `ol`
        // around it says, so a numbered list drew bullets until this rule existed. The selector and
        // the declaration are asserted separately, and that is not laziness: an assertion written
        // across the line break between them passed on macOS and Linux and failed on Windows, where
        // the file is checked out with CRLF and the `{` is followed by `\r\n` rather than `\n`.
        assert!(
            DIALOG_STYLE.contains("ol > li {"),
            "no rule reaches the items of a numbered list"
        );
        assert!(
            DIALOG_STYLE.contains("list-style-type: decimal"),
            "a numbered list draws bullets"
        );
    }

    #[test]
    fn the_answer_is_drawn_as_blocks_while_it_is_written() {
        // The words in flight used to be a plain line under the input, and it held the answer's own
        // source. Measured in Chrome against a stream that wrote a heading, a bold run, a fenced
        // block and a numbered list: the element held `##`, `**` and both fences as literal
        // characters, with zero headings, zero bold runs, zero code blocks and zero lists inside it
        // — while the transcript above drew the same text as blocks. So a person watched Markdown
        // being typed and read it as Markdown only once the turn had landed.
        //
        // One renderer, one surface: the pieces as they arrive go into the running turn, drawn by
        // the function the transcript draws every other round with.
        let fill = DIALOG_SCRIPT
            .find("function fillWriting()")
            .expect("there is no path that draws the answer while it is written");
        let body = &DIALOG_SCRIPT[fill..];
        let body = &body[..body.find("\n  }").expect("it ends")];
        assert!(
            body.contains("renderWords(writing, null)"),
            "the answer is not drawn by the renderer the transcript uses"
        );
        // `null` is "shown, not copied from": a copy control over a sentence still growing would
        // copy half of it, and the transcript offers one for the round once it is whole.
        assert!(
            body.contains("said.className = \"deepnest-said\""),
            "the answer's blocks sit outside the stylesheet's markdown scope"
        );
        // Redrawing per piece would rebuild every block hundreds of times for one answer; dropping
        // the last would leave a partial answer on screen for good. Coalescing with a trailing draw
        // is the only shape that does neither.
        assert!(
            DIALOG_SCRIPT.contains("writingTask = setTimeout("),
            "nothing coalesces the redraws"
        );
        // A queued draw that runs after the turn ended must find nothing: the round it belonged to
        // is in the file by then, and drawing it again is the duplication this all removed.
        assert!(
            DIALOG_SCRIPT.contains("if (!writing) {"),
            "a draw held back from the last round can paint words that are already in the record"
        );
        // The renderer's body must not copy the model's answer into a control here: the block path
        // that draws one is the path that names one.
        let block = DIALOG_SCRIPT
            .find("function fencedBlock(language, source, what, ordinal, total)")
            .expect("the fenced block exists");
        let body = &DIALOG_SCRIPT[block..];
        let body = &body[..body.find("\n  }").expect("it ends")];
        assert!(
            body.contains("if (what === null)"),
            "a block shown rather than copied still draws a copy control"
        );
        // And the stylesheet has to reach the answer's blocks wherever they are drawn, not only in
        // the transcript.
        for selector in [
            "#deepnest-dialog .deepnest-said p",
            "#deepnest-dialog .deepnest-said pre",
            "#deepnest-dialog .deepnest-said code",
        ] {
            assert!(DIALOG_STYLE.contains(selector), "{selector} has no layout");
        }
    }

    #[test]
    fn the_answer_being_written_keeps_its_newest_line_in_view() {
        // The transcript is the box the answer grows in now, and it must follow what it is writing
        // without taking the page away from a reader who left. The old answer line had three scroll
        // modes for this; the transcript already had the rule — the same 8 px — and the words in
        // flight are drawn into it, so the one rule covers both.
        let fill = DIALOG_SCRIPT
            .find("function fillWriting()")
            .expect("there is no path that draws the answer while it is written");
        let body = &DIALOG_SCRIPT[fill..];
        let body = &body[..body.find("\n  }").expect("it ends")];
        // Read before the words are replaced: replacing them throws the position away, and a
        // position read afterwards is the clamped one.
        assert!(
            body.find("var following = atTheLatest();").unwrap()
                < body.find("writingNode.textContent = \"\";").unwrap(),
            "the position to keep is read after the blocks that made it are gone"
        );
        // Only a reader who was already at the end is carried to the end: pulling the scroll of a
        // page a person scrolled up to read is the one thing this must not do.
        assert!(
            body.contains("if (following) {"),
            "the newest line is followed unconditionally, so a reader cannot read mid-answer"
        );
        assert!(
            body.contains("transcript.scrollTop = transcript.scrollHeight;"),
            "the newest line is never brought into view"
        );
        // And the measurement itself is the transcript's, with the tolerance a scrolled box needs:
        // a box at its end rarely lands on the exact pixel, and demanding that would call a reader
        // who followed by hand a reader who left.
        assert!(
            DIALOG_SCRIPT.contains("transcript.scrollHeight - 8"),
            "the newest line is measured some other way, or demands an exact pixel"
        );
    }

    #[test]
    fn a_list_drawn_under_an_item_stays_under_it() {
        // The renderer took every consecutive bullet line into one list, whatever its indent and
        // whatever its marker. Measured in Chrome against the running binary, on an answer whose
        // steps carried their own sub-points: six `li` in one `ol`, every one of them `decimal`, and
        // no list inside a list anywhere in the answer. So "1. read the file, 2. the header row, 3.
        // the first data row, 4. fix the import" is what a person read back, and the numbering was
        // this page's invention rather than the model's.
        assert!(
            DIALOG_SCRIPT.contains("var BULLET = /^([ \\t]*)([-*+]|\\d+[.)])\\s+(.*)$/;"),
            "a list line is read without the indent that says what it sits under"
        );
        let words = DIALOG_SCRIPT
            .find("function renderWords(text, what)")
            .expect("the renderer exists");
        let body = &DIALOG_SCRIPT[words..];
        let body = &body[..body.find("\n  }").expect("it ends")];
        // The shape is a stack rather than a second renderer: a line either joins the list it is as
        // far in as, opens a list inside the item above it, or closes the lists it is out of.
        assert!(
            body.contains("open.pop()"),
            "a line further out never closes the list it left"
        );
        assert!(
            body.contains("open[open.length - 1].at > at"),
            "the indent is read but nothing does anything about it"
        );
        assert!(
            body.contains("parent.list.lastChild.appendChild(list)"),
            "a sub-list is drawn beside its item rather than inside it"
        );
        // The other marker at the same depth is a second list, not a second item.
        assert!(
            body.contains("innermost.ordered !== ordered"),
            "a bullet under a number is drawn as a numbered step"
        );
        // Both directions: a bulleted list inside a numbered item, and a numbered list inside a
        // bulleted one.
        for selector in [
            "#deepnest-dialog .deepnest-said li > ul",
            "#deepnest-dialog .deepnest-said li > ol",
        ] {
            assert!(DIALOG_STYLE.contains(selector), "{selector} has no layout");
        }
    }

    #[test]
    fn a_table_in_an_answer_is_drawn_as_a_table() {
        // A comparison table is the shape an agent answers with more often than any other, and no
        // branch in the renderer caught one: every row of it fell through to the paragraph branch,
        // which joins its lines with a space. Measured in Chrome against the running binary, on a
        // reply holding a three-column table of four rows — one paragraph, 320 px wide and 88 px
        // tall, whose text ran `| Model | Price per 1M input | Verdict | |---|--:|:--:| | kimi-k2.6 |
        // 4.00 | …`: twenty pipe characters in a single run of prose, the delimiter row included.
        // Nothing on the page was a `table`, so no row lined up under another and the verdict for
        // one model sat beside the price of the next. After: one `table` 320 px wide, twelve
        // `table-cell`s, four rows at four `y` offsets and three columns at three `x` offsets.
        assert!(
            DIALOG_SCRIPT.contains("function tableRule(line)"),
            "the line under a header is never read as a delimiter row, so no table is recognised"
        );
        assert!(
            DIALOG_SCRIPT.contains("function tableCells(line)"),
            "a row is never split into the cells it is made of"
        );
        let words = DIALOG_SCRIPT
            .find("function renderWords(text, what)")
            .expect("the renderer exists");
        let body = &DIALOG_SCRIPT[words..];
        let body = &body[..body.find("\n  }").expect("it ends")];
        assert!(
            body.contains("var align = tableHere(lines, i);"),
            "there is a cell splitter but no branch that draws a table"
        );
        // The delimiter row is scaffolding rather than content: skipping it along with the header
        // is what keeps `|---|--:|:--:|` out of the answer.
        assert!(
            body.contains("i += 2;"),
            "the delimiter row is drawn as a row of the table"
        );
        // A model writes "the numbers are:" and the table on the very next line, and a paragraph
        // that kept reading would swallow the header row before the loop above ever saw it.
        assert!(
            body.contains("!tableHere(lines, i)"),
            "a table written straight under a sentence is read as part of that sentence"
        );
        assert!(
            DIALOG_SCRIPT.contains("\"deepnest-table-\" + align"),
            "a column's alignment is read and then dropped"
        );
        for selector in [
            "#deepnest-dialog .deepnest-said table",
            "#deepnest-dialog .deepnest-said tr",
            "#deepnest-dialog .deepnest-said th",
        ] {
            assert!(DIALOG_STYLE.contains(selector), "{selector} has no layout");
        }
        // The reset at the top of the stylesheet reaches every one of these and puts it back to
        // `inline`, which draws a table as one run of words with its cells side by side. The
        // declarations are asserted one at a time because an assertion written across the line
        // break between a selector and its body failed on Windows, where the file is checked out
        // with CRLF.
        for display in [
            "display: table;",
            "display: table-header-group;",
            "display: table-row;",
            "display: table-cell;",
        ] {
            assert!(
                DIALOG_STYLE.contains(display),
                "{display} is missing, so the parts are drawn inline and the rows run together"
            );
        }
        assert!(
            DIALOG_STYLE.contains("border-collapse: collapse"),
            "the reset leaves `separate`, so every cell is drawn with its own four borders"
        );
    }

    #[test]
    fn the_message_box_sends_on_enter_and_keeps_shift_enter_for_a_new_line() {
        // The box a person types into constantly, and the key every agent front end sends with.
        // Measured in Chrome with a real key press, on the box holding "fix the failing tests":
        // `Enter` reached the textarea as a `keydown`, the browser turned it into a line break
        // (`beforeinput:insertLineBreak`), the form was submitted **0** times and the stub saw **0**
        // chat requests. So the sentence stayed in the box and a second line appeared under it.
        // After: the same press submits **1** time, posts exactly one request carrying that
        // message, and no line break is inserted.
        assert!(
            DIALOG_SCRIPT.contains("input.addEventListener(\"keydown\""),
            "the message box has no key handler, so Enter cannot send"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"if (event.key !== "Enter" || event.shiftKey) {"#),
            "Enter is not the sending key, or Shift+Enter is taken away from the new line"
        );
        // An input method's Enter belongs to the input method. Without this guard a person writing
        // Chinese sends half a word the moment they accept a candidate — the host does write
        // Chinese, so the guard is the difference between the key working and the key losing text.
        assert!(
            DIALOG_SCRIPT.contains("if (event.isComposing || event.keyCode === 229) {"),
            "an Enter that is choosing an input method's candidate would send the message"
        );
        // `requestSubmit` rather than a click on the button: the button is disabled for the length
        // of a turn, and clicking it would turn the key off for exactly the minutes it is used.
        assert!(
            DIALOG_SCRIPT.contains("form.requestSubmit()"),
            "Enter does not go through the form's own send path"
        );
        // Measured after the fix: with a turn running, `send.disabled` is true and the key is left
        // to the browser, so it is a line break rather than a send that the server would refuse.
        assert!(
            DIALOG_SCRIPT.contains("if (send.disabled) {"),
            "Enter during a turn would post a second request instead of leaving the key alone"
        );
        // The handler has to reach the send path, and the send path is the submit handler below it:
        // a key handler defined after it would still work, but one that named the route itself
        // would be a second place that knows what sending means. This pins the arrangement the
        // comment above describes.
        let keyed = DIALOG_SCRIPT
            .find("input.addEventListener(\"keydown\"")
            .expect("the handler exists");
        let submitted = DIALOG_SCRIPT
            .find("form.addEventListener(\"submit\"")
            .expect("the send path exists");
        assert!(
            keyed < submitted,
            "the Enter handler sits after the submit handler it is supposed to route into"
        );
    }

    #[test]
    fn up_in_an_empty_box_brings_back_the_message_just_sent() {
        // The box is emptied the moment a message goes, and before this the sentence could not be
        // reached again from it. Measured in Chrome with a real key press, after a message had been
        // sent and the stub had it: `Up` on the empty box left it empty (`value: ""`). After: the
        // same key returns `{"value":"now the second one","caret":18}` — the message, with the caret
        // at its end — and a second `Up` reaches the one before it
        // (`{"value":"fix the failing tests","caret":21}`).
        assert!(
            DIALOG_SCRIPT.contains("var sentByHand = [];"),
            "the dialog keeps no record of what was sent, so there is nothing to bring back"
        );
        assert!(
            DIALOG_SCRIPT.contains("function remember(text)"),
            "a sent message is never written down"
        );
        // Written where the message leaves, not where the answer arrives: a turn that fails still
        // leaves the person wanting the sentence back to fix and resend.
        let remembered = DIALOG_SCRIPT
            .find("remember(text)")
            .expect("the message is remembered");
        let answered = DIALOG_SCRIPT
            .find("if (result.status === 200 && result.body")
            .expect("the answer path exists");
        assert!(
            remembered < answered,
            "a message is only remembered once its answer arrived, so a failed turn loses it"
        );
        assert!(
            DIALOG_SCRIPT
                .contains(r#"if (event.key !== "ArrowUp" && event.key !== "ArrowDown") {"#),
            "the box does not listen for the two keys that walk its own history"
        );
        // A half-typed paragraph must survive a stray arrow key. Measured against a box holding
        // "half a thought": the browser itself kept the text, and this guard is what keeps a walk
        // from replacing it.
        assert!(
            DIALOG_SCRIPT.contains(r#"if (input.value !== "" && !recalled) {"#),
            "the history walk takes the arrow keys away from a message being written"
        );
        // Without the flag the walk stops after one step: the box is no longer empty, so the guard
        // above would refuse every `Up` after the first. Measured: two presses returned the same
        // message and never reached the one before it.
        assert!(
            DIALOG_SCRIPT.contains("var recalled = false;"),
            "a recalled message is indistinguishable from one the person typed, so the walk stops"
        );
        assert!(
            DIALOG_SCRIPT.contains("recalled = text !== \"\";"),
            "putting a message back does not record that it may be walked past"
        );
        // The person's own edit ends the walk; a recalled message must not reset its own position,
        // and setting `value` from script does not fire this event.
        assert!(
            DIALOG_SCRIPT.contains("input.addEventListener(\"input\""),
            "an edited box keeps a stale walk position, so the next Up goes somewhere unexpected"
        );
        // The caret belongs at the end. Position 0 is what setting `value` leaves behind, and it
        // puts the next word typed in front of the sentence that was just recalled.
        assert!(
            DIALOG_SCRIPT.contains("input.setSelectionRange(end, end)"),
            "a recalled message leaves the caret at its start"
        );
    }

    #[test]
    fn the_box_remembers_the_conversation_it_was_loaded_onto() {
        // `sentByHand` covers one page's lifetime, and this product reloads the page constantly: the
        // agent changes code, the browser comes back, and the conversation returns because it is
        // read from the file. The messages did not. Measured in Chrome on a page loaded onto a
        // conversation with two exchanges in it — the state every rebuild leaves behind — `Up`
        // answered `""`, `""`, `""`, while the two exchanges were drawn and the three key events had
        // demonstrably arrived. After: `"sort by due date"`, then `"add a due date column"`.
        assert!(
            DIALOG_SCRIPT.contains("var fromTheFile = [];"),
            "the box holds no part of the conversation, so a reload takes the messages with it"
        );
        assert!(
            DIALOG_SCRIPT.contains("function seedFromTheFile(turns) {"),
            "nothing turns the conversation into messages the box can hand back"
        );
        // The word for the field is the record's own: `Turn.user` is documented as "what the person
        // typed", which is the thing this key gives back.
        assert!(
            DIALOG_SCRIPT.contains(r#"String((turns[i] && turns[i].user) || "").trim()"#),
            "the seeded messages are not the ones the person typed"
        );
        // Seeded where the file is read, or the list and the transcript would be two different
        // accounts of the same conversation.
        let read = DIALOG_SCRIPT
            .find("function readHistory() {")
            .expect("the history read exists");
        let body = &DIALOG_SCRIPT[read..];
        let body = &body[..body.find("\n  }").expect("the read ends")];
        assert!(
            body.contains("seedFromTheFile(turns);"),
            "the file is read without the box learning what it holds"
        );
        // Before the transcript is drawn, because the seeded list is the same read's answer: a
        // person can press `Up` the moment the panel opens.
        assert!(
            body.find("seedFromTheFile(turns);").expect("seeded")
                < body
                    .find("showTurns(turns")
                    .expect("the transcript is drawn"),
            "the box is told after the transcript is drawn: {body}"
        );
        // Two lists, and the merge between them. A message is remembered when it leaves the box and
        // reaches the file after the turn is recorded, so appending both into one list would put an
        // old turn *after* the sentence just sent whenever an earlier read landed later.
        assert!(
            DIALOG_SCRIPT.contains("function recallList() {"),
            "there is no exception-safe order between the file and this page"
        );
        assert!(
            DIALOG_SCRIPT.contains("var joined = fromTheFile.slice();"),
            "the conversation is not walked before what this page typed"
        );
        // The seam: by the time the next read lands, the sentence this page sent is in the file as
        // well, and one press must not return it twice.
        assert!(
            DIALOG_SCRIPT.contains("if (i === 0 && joined[joined.length - 1] === sentByHand[0]) {"),
            "the two lists meet at a duplicate, so a message would be walked twice"
        );
        // Both arrow keys go through the merge — the walk is one list or the other, never one of
        // them for `Up` and the raw array for `Down`.
        assert_eq!(
            DIALOG_SCRIPT.matches("var back = recallList();").count(),
            1,
            "`Up` does not walk the merged list"
        );
        assert!(
            DIALOG_SCRIPT.contains("var forward = recallList();"),
            "`Down` walks only what this page typed, so it cannot come back out of the conversation"
        );
        assert!(
            !DIALOG_SCRIPT.contains("sentByHand[sentByHand.length - recallAt]"),
            "a key still indexes the page's own list directly, so the conversation is not reachable"
        );
    }

    #[test]
    fn an_exchange_can_be_found_in_a_conversation_the_window_does_not_reach() {
        // The transcript draws the newest twenty turns, so in a long conversation the rest is not
        // in the page at all. Measured in Chrome against forty exchanges: the panel opened with
        // twenty drawn, the first exchange on screen was number 21, and the browser's own find for
        // a phrase in exchange 7 answered `false` — a page cannot be searched for words it does not
        // contain. Two hundred exchanges took nine presses of "Show the N earlier messages" to
        // reach. After: typing the phrase into the field answered
        // `{"drawn":1,"note":"Showing 1 of 40 exchanges","wantedInPage":true}`, and a phrase nothing
        // says answered "No exchange matches that."
        assert!(
            DIALOG_SCRIPT.contains(r#"find.id = "deepnest-dialog-find";"#),
            "there is no way to look for an exchange in a conversation the window does not reach"
        );
        // A search is not a page: with a phrase in the field the window is not applied, or the
        // answer would be "not in the twenty on screen", which is a different answer from "not in
        // the conversation" and the wrong one to give.
        assert!(
            DIALOG_SCRIPT.contains("recent = numbered.filter(function (entry) {"),
            "a search only looks through the turns the window is already drawing"
        );
        // The window itself stays, for the reading that is not a search.
        assert!(
            DIALOG_SCRIPT.contains("recent = numbered.slice(-shownTurns);"),
            "the transcript no longer draws a window when nothing is being searched for"
        );
        // The memo decides whether the transcript is redrawn at all, so a phrase that does not
        // change what is drawn still has to change the answer under it.
        assert!(
            DIALOG_SCRIPT.contains(r#""|" + finding + "|" + writing;"#),
            "typing more of a phrase that matches the same turns does not redraw the count"
        );
        // Measured: on a conversation of twenty — the window is the whole of it — the field was
        // not on screen at all (`findShown: false`), and after a search was cleared it went away
        // again. A search box over a conversation that fits is furniture.
        assert!(
            DIALOG_SCRIPT.contains("find.hidden = older === 0 && !finding;"),
            "the find field is offered even when the window withholds nothing"
        );
        // A searched-for exchange keeps the number it has in the conversation. Without that the
        // transcript numbers a match "exchange 1" because it is first on screen, and the drawer
        // calls the same turn by its real number.
        assert!(
            DIALOG_SCRIPT.contains(
                "renderTurn(entry.turn, live && entry.number === numbered.length, entry.number)"
            ),
            "a found exchange is numbered by its place on screen rather than in the conversation"
        );
        // The panel closes on Escape through a handler on the document. Measured in Chrome with a
        // real key press while the field held a phrase: after the field took the key, the panel was
        // still open (`panelOpen: true`) and the window was back (twenty drawn). Without the stop,
        // the one key that means "clear the search" is the key that takes the whole panel away.
        let stopped = DIALOG_SCRIPT
            .find("event.stopPropagation();")
            .expect("the field stops the key it handles");
        let closes = DIALOG_SCRIPT
            .find(r#"if (event.key === "Escape" && !panel.hidden) {"#)
            .expect("the panel closes on Escape");
        assert!(
            stopped < closes,
            "the find field's Escape reaches the panel's own handler, so clearing a search closes \
             the panel"
        );
    }

    #[test]
    fn the_box_empties_when_the_message_goes_rather_than_when_the_answer_comes() {
        // The box used to keep the message for the whole length of a turn, because the clearing sat
        // in the branch that runs when the answer arrives. Two things followed, both measured in
        // Chrome against a stub holding the chat POST open for eight seconds: the box read as "not
        // sent" while the turn ran (`value` still held the message at T+1s), and a sentence typed
        // into it during the turn was deleted by the answer — `value` went from "build me a page
        // that lists the invoices and add a total row" to `""` the moment the reply landed. After:
        // the box is empty at T+0.3s, and the same typed sentence is still there after the answer.
        let cleared = DIALOG_SCRIPT
            .find("input.value = \"\";")
            .expect("the box is emptied somewhere");
        let asked = DIALOG_SCRIPT
            .find("ask(text, picturesReferredTo(text), filesReferredTo(text))")
            .expect("the request is made somewhere");
        assert!(
            cleared < asked,
            "the box is emptied only once the answer arrived, so the panel reads as not sent for \
             the whole turn and anything typed into it meanwhile is deleted"
        );
        // The one thing that clearing early costs: a turn that could not be sent would take the
        // sentence with it, so every exit that is not an answer has to give it back.
        assert!(
            DIALOG_SCRIPT.contains("function giveBack(text)"),
            "a message whose turn was refused is lost from the box, and the reload one of those \
             refusals asks for would lose it for good"
        );
        // Measured, both refusals: `{"value":"build me a page that lists the invoices","caret":39}`
        // after a `500` carrying `{"error":"the model refused this one"}` and after a `401`.
        assert_eq!(
            DIALOG_SCRIPT.matches("giveBack(text);").count(),
            3,
            "the refusals that give the message back are not the three that leave without an \
             answer — and the one that must not is the stream that died mid-answer, because that \
             turn did run and a box holding the message again asks it a second time"
        );
        // The box is emptied when the message leaves, so a person may have typed the next sentence
        // by the time a turn fails. That sentence is theirs.
        assert!(
            DIALOG_SCRIPT.contains("if (input.value.trim() !== \"\") {"),
            "the given-back message replaces a sentence the person typed while the turn failed"
        );
        // Not `putBack`: that one records the text as a recalled message, so the next `Up` would
        // walk over a sentence the person is about to fix and resend.
        let given = DIALOG_SCRIPT
            .find("function giveBack(text)")
            .expect("the message is given back");
        let walked = DIALOG_SCRIPT
            .find("recalled = text !== \"\";")
            .expect("a recalled message is recorded");
        assert!(
            walked < given,
            "the message that comes back from a failed turn is marked recalled, so `Up` replaces \
             it instead of protecting it"
        );
        // The inner name shadowed the outer one for the whole callback, which is why no failure
        // exit below it could have reached the message that was sent.
        assert!(
            !DIALOG_SCRIPT.contains("var text = result.body.text;"),
            "the answer's own text shadows the message the turn was asked"
        );
        // The caret belongs after what came back, or the next word typed lands in front of it.
        assert!(
            DIALOG_SCRIPT.contains("function caretAtTheEnd()"),
            "a message given back leaves the caret at its start"
        );
    }

    #[test]
    fn the_drawer_lists_the_conversations_and_says_which_one_the_next_message_would_join() {
        // The gap this closes: an app had one conversation and no way to start a clean second one
        // without deleting the first. The page's part is the list and the choice, and the choice
        // has to be visible — a drawer that draws rows without marking the open one leaves the
        // person guessing where their next sentence lands.
        assert!(
            DIALOG_SCRIPT.contains("deepnest-dialog-sessions-toggle"),
            "there is no way into the conversations"
        );
        assert!(
            DIALOG_SCRIPT.contains("deepnest-dialog-sessions-list"),
            "the drawer has no list"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"setAttribute("aria-current""#),
            "the open conversation is drawn but not announced"
        );
        assert!(
            DIALOG_SCRIPT.contains("deepnest-dialog-sessions-new"),
            "there is no way to start a conversation"
        );
        // One route, two verbs, and the body is what differs — the answer to both is the list, so
        // the two choices cannot end up rendering two different things.
        assert!(
            DIALOG_SCRIPT.contains("function sessionsRoute()"),
            "the drawer does not name its route"
        );
        for asked in [r#"{ open: id }"#, r#"{ new: true }"#] {
            assert!(
                DIALOG_SCRIPT.contains(asked),
                "the page never asks for {asked}"
            );
        }
        // The transcript belongs to the conversation it was read from: switching empties it and
        // asks again rather than appending a second conversation under the first.
        let adopt = DIALOG_SCRIPT
            .find("function adopt(body)")
            .expect("the switch is not written");
        let body = &DIALOG_SCRIPT[adopt..];
        let body = &body[..body
            .find(
                "
  }",
            )
            .expect("adopt ends")];
        assert!(
            body.contains("transcript.textContent = \"\""),
            "the transcript of the session being left stays on screen: {body}"
        );
        assert!(
            body.contains("readHistory()"),
            "the new conversation is never read: {body}"
        );
        // And built as nodes: a title is the person's own first sentence. The assignment forms and
        // not the bare word, because this file's headers name `innerHTML` while forbidding it.
        assert!(
            !DIALOG_SCRIPT.contains(".innerHTML") && !DIALOG_SCRIPT.contains("innerHTML ="),
            "the drawer puts somebody's words into markup"
        );
    }

    #[test]
    fn every_part_of_the_drawer_is_styled() {
        // The dialog's stylesheet opens with `all: initial`, so an element it forgets is not
        // "unstyled" but invisible: a `button` loses its border, its padding and its size.
        for selector in [
            "#deepnest-dialog-head",
            "#deepnest-dialog-sessions-toggle",
            "#deepnest-dialog-sessions",
            "#deepnest-dialog-sessions[hidden]",
            "#deepnest-dialog-sessions-list",
            "#deepnest-dialog-sessions .deepnest-session",
            "#deepnest-dialog-sessions .deepnest-session-current",
            "#deepnest-dialog-sessions .deepnest-session-title",
            "#deepnest-dialog-sessions .deepnest-session-meta",
            "#deepnest-dialog-sessions-new",
        ] {
            assert!(
                DIALOG_STYLE.contains(selector),
                "{selector} is unstyled, which under `all: initial` means invisible"
            );
        }
        // The hidden attribute has to be spelled out for the same reason.
        assert!(
            DIALOG_STYLE.contains("#deepnest-dialog-sessions[hidden]"),
            "the closed drawer stays on screen"
        );
    }

    #[test]
    fn the_dialog_reads_the_conversation_back_instead_of_remembering_it() {
        // The defect this route fixes: a turn that rewrites the app reloads the page, and the
        // answer the person was reading was a variable that died with it. So the transcript is
        // asked for, from the route the server scopes a read-only cookie to.
        assert!(
            DIALOG_SCRIPT.contains(r#"/history"#),
            "the box never asks what the app's agent has already said"
        );
        assert!(
            DIALOG_SCRIPT.contains("fetch(historyRoute()"),
            "the transcript has to be fetched from its own route"
        );
        // A read: no method, no body. A `POST` here would mean the box could change something
        // merely by opening, and it is the one route on this page that must not.
        let read = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find("fetch(historyRoute()")
            .expect("just asserted")..];
        let read = &read[..read.find("})").expect("the fetch call ends")];
        assert!(
            !read.contains("method"),
            "the transcript request names a method, so it is not the read it claims: {read}"
        );
        assert!(!read.contains("body"), "a read has no body: {read}");
        assert!(
            read.contains(r#"credentials: "same-origin""#),
            "without the cookie the route answers 401: {read}"
        );
    }

    #[test]
    fn a_stop_is_said_when_it_is_pressed_and_not_when_the_reply_arrives() {
        // The reported defect: "pressing stop does not stop". The handler was wired — the press
        // reached `POST .../cancel` and the server set the flag — but the route's whole answer is
        // "the turn was asked to stop; it ends before its next request or tool call" (the wording
        // then — a running command is killed now, see `crates/tools::shell`), and the page
        // waited for that reply before saying anything while the button went on reading "Stop".
        // For the tens of seconds a model call takes, the page said nothing at all.
        let press = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find(r#"stop.addEventListener("click""#)
            .expect("the control has no press handler")..];
        let press = &press[..press.find("fetch(stoppingRoute()").expect("it posts")];
        // What the button says is the second half of the defect, and this is the first: the
        // request itself. `POST .../cancel` reads no body, and this router refuses a body on a
        // route that reads none — so the `body: "{}"` this call once carried turned every press
        // into a `400`, the flag was never set, and the turn went on spending. Nothing in the
        // page could notice: the reply was a refusal the control reset itself from, which looks
        // exactly like a stop that was asked for and is still in flight.
        let request = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find("fetch(stoppingRoute(),")
            .expect("the stop is posted somewhere")..];
        let request = &request[..request.find("})").expect("the call ends")];
        assert!(
            !request.contains("body"),
            "the stop posts a body to a route that reads none, so it is refused: {request}"
        );
        assert!(
            press.contains("STOPPING_LABEL"),
            "the control does not say it is stopping: {press}"
        );
        assert!(
            press.contains("stopping = true"),
            "the press is not recorded until the reply arrives: {press}"
        );
        // The counter is a claim that work is progressing, and after a stop that claim is false —
        // left alone it rewrites the stop line every second and the press reads as ignored again.
        let progress = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find("function showProgress(text)")
            .expect("the progress line is written somewhere")..];
        let progress = &progress[..progress.find("\n  }").expect("the function ends")];
        assert!(
            progress.contains("if (stopping)"),
            "the progress counter overwrites the stop: {progress}"
        );
        // A writer of its own, because `showProgress` is what refuses now.
        assert!(
            DIALOG_SCRIPT.contains("function showStopping("),
            "the stop has no line of its own to say it on"
        );
        // The turn comes back `cancelled`, and the loop's note cannot say by whom. A stop the
        // person asked for must not read like a turn that failed on its own.
        assert!(
            DIALOG_SCRIPT.contains("Stopped at your request"),
            "a stopped turn is not told apart from a broken one"
        );
        // And every exit puts the control back, or the next turn's progress line is silenced.
        let watching = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find("function stopWatching()")
            .expect("the turn is watched somewhere")..];
        let watching = &watching[..watching.find("\n  }").expect("the function ends")];
        assert!(
            watching.contains("stopping = false"),
            "a stop is left standing after its turn ended: {watching}"
        );
        assert!(
            watching.contains("STOP_LABEL"),
            "the control does not read Stop again for the next turn: {watching}"
        );
    }

    #[test]
    fn a_stop_pressed_before_the_turn_was_registered_reaches_it_when_it_is() {
        // Measured against the real binary and a stub model on 2026-11-20: a message and a stop
        // posted back to back answer `{"stopping":0,"note":"no turn is running for `cold`"}` --
        // the turn had not been registered yet -- and the model call then ran to its end, 25.51 s
        // of spending after the press. The page read any 200 as a stop (it looked for `note` and
        // nothing else), so it left the control disabled and reading `Stopping…` for a turn that
        // was still on its way, and the press was gone.
        //
        // What the page has that the route does not is the request itself: the route begins the
        // turn and only then writes the head of its answer (`crates/deepnest/src/router.rs::chat`),
        // so an answer's head arriving is the exact moment that turn can be stopped. The count is
        // read, an early zero arms a second ask, and the send handler makes it — no timer, and
        // nothing guessed about how long a request takes to arrive.
        let answer = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find("fetch(stoppingRoute(),")
            .expect("the stop is posted somewhere")..];
        let answer = &answer[..answer
            .find("allow.addEventListener")
            .expect("the stop handler ends")];
        assert!(
            answer.contains("result.body.stopping"),
            "the route's count is not read, so a stop that stopped nothing reads as a stop: {answer}"
        );
        let early = &answer[..answer
            .find("had already ended")
            .expect("a press that found nothing is answered")];
        assert!(
            early.contains("stopWhenItStarts = true"),
            "a press that arrives before the turn is registered is dropped: {early}"
        );
        // And the same zero can arrive in the other order — the answer's head first — which is the
        // order the first run of this page took: two round trips, and the page cannot choose which
        // finishes first.
        assert!(
            early.contains("askedSinceRegistered"),
            "a zero that arrives after the head is taken for a finished turn, so which reply lands \
             first decides whether the press does: {early}"
        );
        // And it is made again where the turn is known to exist, because that is where the page
        // knows it too: the head it is holding came after the registration.
        let sent = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find("ask(text, picturesReferredTo(text), filesReferredTo(text))")
            .expect("the message is sent somewhere")..];
        let sent = &sent[..sent
            .find("readEvents(response")
            .expect("the answer is read")];
        assert!(
            sent.contains("turnIsRegistered = true"),
            "the page never records that its turn exists once the head arrives: {sent}"
        );
        assert!(
            sent.contains("askToStop()"),
            "the press is never made again, so the turn it meant runs to its end: {sent}"
        );
        // The arming leaves with the turn. A flag that outlived it would stop the next message
        // before it started, which is a worse defect than the one this fixes.
        let watching = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find("function stopWatching()")
            .expect("the turn is watched somewhere")..];
        let watching = &watching[..watching.find("\n  }").expect("the function ends")];
        assert!(
            watching.contains("stopWhenItStarts = false"),
            "an armed press outlives its turn and stops the next message: {watching}"
        );
    }

    #[test]
    fn the_dialog_says_what_a_running_turn_is_doing_and_stops_when_it_ends() {
        // The measured defect: one turn ran 112 seconds and 24 rounds and the page said a single
        // word for all of it, so a turn that had rewritten the app read as a turn that never ran.
        // The reader is the transcript route, re-read on a timer for as long as the request is out
        // — nothing new is stored and the server is not told it is being watched.
        assert!(
            DIALOG_SCRIPT.contains("PROGRESS_MS"),
            "nothing re-reads the turn while it runs"
        );
        assert!(
            DIALOG_SCRIPT.contains("setInterval(readHistory"),
            "the timer does not read the transcript, so it cannot say how far the turn has got"
        );
        // The two numbers that separate "working" from "stuck": the rounds spent and the calls made.
        assert!(
            DIALOG_SCRIPT.contains("last.rounds"),
            "the round count is not shown"
        );
        assert!(
            DIALOG_SCRIPT.contains("last.tools"),
            "the tool count is not shown"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#""Working — round ""#)
                || DIALOG_SCRIPT.contains("\"Working — round \""),
            "the line does not name the round it is on"
        );
        // Every exit from a turn goes through `stopPolling` — the answer, the refusal, the expired
        // grant, the dead server — so that is where the watcher has to stop. A watcher that
        // outlived its turn would poll a file nothing is writing.
        let stop = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find("function stopPolling()")
            .expect("the box stops its timers somewhere")..];
        let stop = &stop[..stop.find("\n  }").expect("the function ends")];
        assert!(
            stop.contains("stopWatching()"),
            "stopPolling does not stop the progress watcher: {stop}"
        );
        // A line that changes every second must not be announced every second: the progress line
        // turns the live region off, and the answer that finally matters turns it back on.
        assert!(
            DIALOG_SCRIPT.contains(r#"setAttribute("aria-live", "off")"#),
            "a line that rewrites itself every second is announced every second"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"setAttribute("aria-live", "polite")"#),
            "the answer never gets its announcement back"
        );
        // `all: initial` leaves both of them invisible without a rule of their own. The status line
        // is one of them: it is the only thing this dialog writes under the box, and it is a
        // reading of the machine rather than the agent's words.
        for selector in ["#deepnest-dialog-status", ".deepnest-running"] {
            assert!(DIALOG_STYLE.contains(selector), "{selector} is unstyled");
        }
    }

    #[test]
    fn the_dialog_offers_a_stop_only_while_a_turn_is_running() {
        // The measured defect: a turn ran 112 seconds and 24 rounds, and the only thing the page
        // could do about it was wait. The stop reaches the loop on its own cookie, through the
        // route the server mints beside the four it already hands the page.
        assert!(
            DIALOG_SCRIPT.contains("deepnest-dialog-stop"),
            "the box has no stop control"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"type = "button""#),
            "a stop inside the form that submitted it would start a second turn"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#""/cancel""#),
            "the control does not post to the route that stops a turn"
        );
        // It starts hidden and is put away again by `stopWatching`, which every exit from a turn
        // goes through — so a page never shows a stop for a turn that has already ended.
        assert!(
            DIALOG_SCRIPT.contains("stop.hidden = true;"),
            "the control is never hidden"
        );
        let watching = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find("function stopWatching()")
            .expect("the box stops its watcher somewhere")..];
        let watching = &watching[..watching.find("\n  }").expect("the function ends")];
        assert!(
            watching.contains("stop.hidden = true"),
            "a finished turn leaves its stop button on screen: {watching}"
        );
        let started = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find("function watchTheTurn()")
            .expect("the box watches a turn somewhere")..];
        let started = &started[..started.find("\n  }").expect("the function ends")];
        assert!(
            started.contains("stop.hidden = false"),
            "a running turn offers no way out of it: {started}"
        );
        // `all: initial` resets `display`, so the attribute alone would leave it visible.
        assert!(
            DIALOG_STYLE.contains("#deepnest-dialog-stop[hidden]"),
            "the control is unstyled, so hiding it does nothing"
        );
    }

    #[test]
    fn one_dialog_holds_either_conversation() {
        // An app's window is this dialog, not a second one: `/agent-chat.js` names the agent and
        // loads this file. So this file reaches both conversations, and what separates them is a
        // route and a body — never a second transcript, a second reader or a second Stop.
        for fact in [
            r#""/agent?agent="#,
            "body.agent = agentName",
            "window.deepnestDialogTarget",
        ] {
            assert!(
                DIALOG_SCRIPT.contains(fact),
                "the dialog cannot hold an app's own conversation — {fact} is missing"
            );
        }
        // The three things an app's window has no route for are gated rather than drawn and refused:
        // a control whose request would 404 is a broken control, and one whose request would be
        // ignored is worse.
        assert!(
            DIALOG_SCRIPT.contains("if (!agentName)"),
            "nothing is gated on the channel, so the app's window draws controls it cannot use"
        );
    }

    #[test]
    fn the_dialog_reads_the_answer_as_it_is_written() {
        // The measured shape of the defect: a turn spends most of its minutes in tools and then
        // writes its answer, and the page held nothing until the whole body arrived — so the end of
        // a long turn and a turn that had hung read the same. The route has answered as an event
        // stream since it was written; what was missing was the reader.
        assert!(
            DIALOG_SCRIPT.contains(r#"Accept: STREAM"#),
            "the box never asks for the answer as it is written"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"var STREAM = "text/event-stream""#),
            "the stream's own type is not named, so nothing can ask for or recognise it"
        );
        // Read as it arrives, not collected and then parsed: the reader and the decoder are the two
        // pieces that make a piece of an answer visible while the rest is still being written.
        for piece in ["getReader()", "TextDecoder", "decoder.decode("] {
            assert!(
                DIALOG_SCRIPT.contains(piece),
                "the stream is not read as it arrives — {piece} is missing"
            );
        }
        // The three kinds the route writes, and the fact that only `text` is the answer: `done` and
        // `error` carry the reply the JSON path would have given whole, and both end the turn.
        for kind in [r#""text""#, r#""done""#, r#""error""#] {
            assert!(
                DIALOG_SCRIPT.contains(kind),
                "the reader does not know the {kind} event"
            );
        }
        // Which reading applies is the *reply's* content type, never the request's: a refusal is
        // answered with a JSON body even when the page asked for events, and reading that as a
        // stream would turn the sentence saying what to do into a parse error.
        assert!(
            DIALOG_SCRIPT.contains(r#"response.headers.get("content-type")"#),
            "the box decides how to read the answer by something other than what came back"
        );
        assert!(
            DIALOG_SCRIPT.contains("response.json()"),
            "the refusal path was removed, so a 401 or a 412 has nothing to read it"
        );
        // The line under the box and the words in flight are two different surfaces, and that is
        // the whole reading: the status says which round the turn is on, the transcript says what
        // the turn said. A guard used to keep one from overwriting the other because they shared an
        // element — with two surfaces there is nothing to guard, and nothing that could drift.
        let progress = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find("function showProgress(")
            .expect("the box says what a turn is doing somewhere")..];
        let progress = &progress[..progress.find("\n  }").expect("the function ends")];
        assert!(
            progress.contains("status.textContent = text;"),
            "the progress line no longer writes the status line: {progress}"
        );
        assert!(
            !progress.contains("answer"),
            "the progress line writes the answer's surface again: {progress}"
        );
        assert!(
            !progress.contains("if (typing)"),
            "a guard is left over from the shared element it was protecting: {progress}"
        );
        // The one exit every turn goes through takes the reading away with it: a status left behind
        // is a claim about a turn that ended.
        let stop = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find("function stopWatching()")
            .expect("the box stops its watcher somewhere")..];
        let stop = &stop[..stop.find("\n  }").expect("the function ends")];
        assert!(
            stop.contains("clearStatus()"),
            "the status line outlives the turn it describes: {stop}"
        );
        // The deltas are handed to the one writer that puts them where the words belong.
        assert!(
            DIALOG_SCRIPT.contains(r#"readEvents(response, typeMore)"#),
            "the deltas are read but never shown"
        );
        assert!(
            DIALOG_SCRIPT.contains("function typeMore(piece)"),
            "the writer the reader hands its deltas to does not exist"
        );
        // The bar at the end of a sentence still being written. It belongs to the words, wherever
        // they are drawn, and they are drawn in the transcript now.
        assert!(
            DIALOG_STYLE.contains(".deepnest-writing::after"),
            "an answer still being written is unstyled, so nothing says more is coming"
        );
    }

    #[test]
    fn a_wrapped_line_of_code_reads_as_a_continuation_and_not_a_new_line() {
        // A fenced block wraps on purpose — the column is 19rem wide and a real line of Rust does
        // not fit — but every row used to begin at the block's own left edge. Measured in Chrome
        // against a five-line block whose third line was 122 characters: the browser drew seven rows
        // and all seven began at the same x, so one statement read as three, the last of them
        // starting mid-expression at `…sum::<i64>();`.
        //
        // One element per line, and the stylesheet pulls the first row back by what it pushes the
        // wrapped rows in, is what tells them apart.
        assert!(
            DIALOG_SCRIPT.contains("line.className = \"deepnest-code-line\""),
            "a line of a block has no element of its own to be laid out by"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#".split("\n")"#),
            "the block is still written as one text node"
        );
        // A blank line is a line: an empty block generates no line box, so it would vanish and the
        // code under it would move up into its place.
        assert!(
            DIALOG_SCRIPT.contains(r#"one === "" ? "\u200b" : one"#),
            "the blank lines of a block are dropped"
        );
        // The two halves of the hanging indent, and the three declarations `all: initial` costs.
        for needed in [
            "#deepnest-dialog .deepnest-said pre .deepnest-code-line",
            "#deepnest-dialog .deepnest-code pre .deepnest-code-line",
            "padding-left: 2ch",
            "text-indent: -2ch",
            "white-space: pre-wrap",
            "display: block",
        ] {
            assert!(DIALOG_STYLE.contains(needed), "{needed} is missing");
        }
        // A block reaches the page in two shapes — a bare `pre` inside a sentence, and a fenced block
        // with its head above it — and the rule has to cover both, since the renderer draws code
        // through one path or the other: a continuation that reads right in one shape and not the
        // other is half a fix.
        assert!(
            DIALOG_STYLE.contains("#deepnest-dialog .deepnest-code pre"),
            "the fenced block is not covered by the line rule"
        );
    }

    #[test]
    fn a_very_long_block_in_the_transcript_is_folded_until_it_is_asked_for() {
        // A tool call is already capped (`max-height: 12rem` behind a disclosure), and the answer's
        // own block was capped by nothing. Measured in Chrome against two answers that each wrote a
        // sixty-line module: one exchange came to 1076 px inside a 280 px transcript window, the two
        // of them to 2154 px — 7.7 windows — and with the transcript at its newest end, where every
        // turn leaves it, the exchange before the last sat at -1874 px. An answer that wrote a file
        // buried the conversation it was part of.
        assert!(
            DIALOG_SCRIPT.contains("var BLOCK_LINES_SHOWN = 14;"),
            "there is no measure for how much of a long block is drawn"
        );
        assert!(
            DIALOG_SCRIPT.contains("rows.length > BLOCK_LINES_SHOWN * 2"),
            "a block is folded without being long enough to be worth folding"
        );
        assert!(
            DIALOG_SCRIPT.contains("draw(rows.slice(0, BLOCK_LINES_SHOWN));"),
            "the fold draws the whole block anyway"
        );
        // The transcript is rebuilt whenever the record grew, which while a turn runs is every
        // round. A block that folded itself back up under the reader is a block nobody can read
        // past, so what was opened is remembered by the answer's own name and the block's position
        // in it — the DOM those turn into is replaced on every redraw.
        assert!(
            DIALOG_SCRIPT
                .contains(r#"var key = what === null ? null : what + "\u0000" + ordinal;"#),
            "the fold does not know which answer and which block it belongs to"
        );
        assert!(
            DIALOG_SCRIPT.contains("openedBlocks[key] = true;"),
            "a block folded back up at the next redraw"
        );
        // The sentence being written goes through the same renderer with `what` null, and it must
        // not fold: the one thing a reader watching a turn needs is its newest line.
        assert!(
            DIALOG_SCRIPT.contains("if (key !== null && !openedBlocks[key]"),
            "a block being written can be folded away while it is being written"
        );
        // The press puts the rest of the block back without asking the server for anything: the
        // lines are already in this page and the record has not changed.
        assert!(
            DIALOG_SCRIPT.contains("draw(rows.slice(BLOCK_LINES_SHOWN));"),
            "the press redraws the block from the server instead of from what it already has"
        );
        assert!(
            DIALOG_SCRIPT.contains("more.remove();"),
            "the control stays after the whole block has been drawn"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"more.className = "deepnest-code-more";"#),
            "the fold control has no class for the stylesheet or a test to find it by"
        );
        // A control with no name is a control a screen reader reads as "button", beside however many
        // other buttons this panel holds.
        assert!(
            DIALOG_SCRIPT.contains(r#""aria-label","#),
            "the fold control carries no name"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"of the " +"#),
            "the fold control's name does not say which block it opens"
        );
        // `all: initial` resets `display` to `inline` and the font and colour to the page's own,
        // which inside this panel is black on a dark box — so each of those is written back.
        for needed in [
            "#deepnest-dialog-transcript .deepnest-code-more {",
            "all: initial",
            "display: block",
            "cursor: pointer",
            ":focus-visible",
        ] {
            assert!(DIALOG_STYLE.contains(needed), "{needed} is missing");
        }
        // The colour and the ground are asked for as declarations rather than as values: the rules
        // read them from the token block now, and a test that repeated the literal would be a second
        // place the colour is named — which is the thing this change removed.
        let rule = DIALOG_STYLE
            .split("#deepnest-dialog-transcript .deepnest-code-more {")
            .nth(1)
            .expect("the fold control has a selector and no rule");
        let rule = &rule[..rule
            .find('}')
            .expect("the fold control's rule never closes")];
        for written in ["background:", "color:", "border:"] {
            assert!(
                rule.contains(written),
                "the fold control does not write its own `{written}`, so `all: initial` keeps the page's"
            );
        }
    }

    #[test]
    fn the_answer_is_drawn_in_one_place_and_what_is_under_the_box_is_a_status_line() {
        // Reported twice by the owner: while a turn ran, the region under the input accumulated
        // text — the same words the transcript above was already drawing, in a different order and
        // with no round boundaries, because every round's prose was appended to one string that was
        // only emptied when the turn ended. It was visible exactly when the turn was unfinished,
        // for the reason that ended it: handing the answer over once the record held it.
        //
        // This dialog has one surface for words and it is the transcript. What is left under the
        // input is a status line: which round, how many calls, how long.
        assert!(
            !DIALOG_SCRIPT.contains("yieldToTranscript"),
            "the hand-over is back, which means there is a second surface to hand an answer between"
        );
        assert!(
            !DIALOG_STYLE.contains("clip-path: inset(50%)"),
            "a box is being taken out of the layout again, so something is drawn twice"
        );
        // The words in flight are the round the turn is on, drawn at the end of that turn: the same
        // block, in the same place, that the record will draw them in when the round ends.
        let render = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find("function renderTurn(")
            .expect("the transcript draws a turn somewhere")..];
        let render = &render[..render.find("\n  }").expect("the function ends")];
        assert!(
            render.contains("deepnest-writing"),
            "the running turn does not draw the words being written into it"
        );
        // And nothing accumulates. A round is recorded the moment it ends, so a round count that
        // has moved means the words held here are in the file: keeping them draws them twice, and
        // that is the growth the owner saw.
        assert!(
            DIALOG_SCRIPT.contains("if (rounds !== writingBase) {"),
            "nothing notices that a round has been recorded, so its words are drawn twice"
        );
        let more = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find("function typeMore(")
            .expect("the words in flight arrive somewhere")..];
        let more = &more[..more.find("\n  }").expect("the function ends")];
        assert!(
            !more.contains("status."),
            "the words in flight are written to the line under the box, which is the defect"
        );
        // And the memo that decides whether anything is redrawn at all counts them: without this a
        // redraw asked for because the sentence had grown compared equal to the one before it and
        // was skipped, so a stream could run to its end with nothing on screen but the question.
        assert!(
            DIALOG_SCRIPT.contains(r#""|" + finding + "|" + writing;"#),
            "the memo leaves out the words in flight, so a growing sentence redraws nothing"
        );
        // One line, and it is a reading of the machine rather than the agent's words: clipped
        // rather than wrapped, because a status that grew would push the box a person is typing in
        // up the panel.
        assert!(
            DIALOG_STYLE.contains("#deepnest-dialog-status"),
            "the line under the box has no rule of its own"
        );
        assert!(
            !DIALOG_STYLE.contains("max-height: 9rem"),
            "the line under the box is sized like a text box again"
        );
    }

    #[test]
    fn a_finished_rebuild_reloads_the_app_rather_than_the_page_the_conversation_is_on() {
        // Reported by the owner: "every time the agent finishes, the whole page refreshes, the dialog
        // is gone, and I have to open it again". A turn that writes a file marks the app changed, so
        // the rebuild watch fires on most turns — and a reload cannot spare a subtree of the document
        // it replaces, which is why the conversation has to be outside the document that reloads.
        //
        // The dialog now stands on deepnest's own page and the app is a frame in it, so the reload
        // is the frame's.
        assert!(
            DIALOG_SCRIPT.contains(r#"document.getElementById("deepnest-app-frame")"#),
            "the dialog does not know whether the app is in a frame, so it cannot spare it"
        );
        assert!(
            DIALOG_SCRIPT.contains("stage.contentWindow.location.reload()"),
            "a finished rebuild does not reload the app, so it reloads the conversation with it"
        );
        // What the rebuild watch calls: not `location.reload()` itself, which reloads the page the
        // conversation is drawn on.
        let watch = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find("function watch(route, patience, started) {")
            .expect("the rebuild is watched somewhere")..];
        let watch = &watch[..watch.find("\n  }").expect("the watch ends")];
        assert!(
            watch.contains("reloadTheApp();"),
            "the finished build does not reload the app"
        );
        assert!(
            !watch.contains("location.reload()"),
            "the finished build reloads the tab, which is the defect"
        );
        // The fallback stays, for the client that sent no `Sec-Fetch-Dest` and so got the older
        // shape — the app is the page there, and there is no frame to reload.
        let reload = &DIALOG_SCRIPT[DIALOG_SCRIPT
            .find("function reloadTheApp() {")
            .expect("the reload is named somewhere")..];
        let reload = &reload[..reload.find("\n  }").expect("it ends")];
        assert!(
            reload.contains("location.reload()"),
            "a page with no frame has no way to come back on the new build"
        );
    }

    #[test]
    fn the_dialog_hears_the_app_it_frames() {
        // A frame is a document boundary, and two things the dialog had while it stood in the app's
        // page are on the wrong side of it: the chord that opens the panel, and the click in the app
        // that closes it. Neither crosses on its own.
        assert!(
            DIALOG_SCRIPT.contains(r#"stage.addEventListener("load", adoptTheFrame)"#),
            "nothing looks at the frame it framed"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"window.addEventListener("message""#),
            "the frame's messages arrive nowhere"
        );
        // Same origin, checked rather than assumed: any page can post to this window.
        assert!(
            DIALOG_SCRIPT.contains("event.origin !== window.location.origin"),
            "a message from anywhere is taken for the app's"
        );
        assert!(
            DIALOG_SCRIPT.contains("said.deepnest !== \"frame\""),
            "any message at all is taken for the app's"
        );
        // The two things, and the script in the frame says the same two.
        for needed in ["said.kind === \"chord\"", "said.kind === \"press\""] {
            assert!(DIALOG_SCRIPT.contains(needed), "{needed} is not handled");
        }
        for needed in ["tell(\"chord\")", "tell(\"press\")"] {
            assert!(
                DIALOG_FRAME_SCRIPT.contains(needed),
                "{needed} is not forwarded"
            );
        }
        // And the frame's script is the path the router answers, named in the dialog that loads it.
        assert!(
            DIALOG_SCRIPT.contains(DIALOG_FRAME_PATH),
            "the frame is handed a path nothing serves"
        );
        // Once per document: a reload brings a new one, and a second copy forwards every chord
        // twice — which for a click is a panel that closes and opens again.
        assert!(
            DIALOG_SCRIPT.contains(r#"app.getElementById("deepnest-dialog-frame")"#),
            "the forwarder is added again on every load"
        );
    }

    #[test]
    fn the_frame_script_forwards_and_does_nothing_else() {
        // The app's page is the agent's to rewrite, so the less of deepnest that stands in it the
        // better. This asserts the shape of that restraint: one listener for the chord, one for the
        // click, one message posted to the parent, and nothing that reads or writes the page.
        assert!(!DIALOG_FRAME_SCRIPT.contains("innerHTML"));
        assert!(
            DIALOG_FRAME_SCRIPT.contains("window.parent.postMessage"),
            "the frame reports nothing to the dialog"
        );
        assert!(
            DIALOG_FRAME_SCRIPT.contains(r#"deepnest: "frame""#),
            "the message is not the one the dialog recognises"
        );
        // The chord's own guards, the same ones the dialog's handler has.
        for needed in [
            "event.defaultPrevented",
            "event.isComposing",
            "event.altKey",
            "event.shiftKey",
        ] {
            assert!(DIALOG_FRAME_SCRIPT.contains(needed), "{needed} is missing");
        }
        // Named origin rather than `"*"`: a frame that is not on deepnest's own origin must not have
        // its messages readable by whoever is on the other side.
        assert!(
            DIALOG_FRAME_SCRIPT.contains("window.location.origin"),
            "the frame posts to anyone listening"
        );
        assert!(
            !DIALOG_FRAME_SCRIPT.contains(r#", "*")"#),
            "the frame posts to anyone listening"
        );
    }

    #[test]
    fn the_stage_is_laid_out_by_the_stylesheet_the_dialog_already_ships() {
        // Both documents load this stylesheet. Every rule for the stage is scoped to the stage's own
        // class or to the frame's id, because a rule that reset a `body` unconditionally would move
        // every app's page the moment the older shape injected it into one.
        assert!(
            DIALOG_STYLE.contains(".deepnest-stage {"),
            "the stage's own body is not laid out"
        );
        assert!(
            DIALOG_STYLE.contains("#deepnest-app-frame {"),
            "the frame has no box of its own"
        );
        // Fixed rather than a percentage height: a percentage needs the `html` element sized, and
        // sizing every `html` would reach the app's page too.
        let frame = &DIALOG_STYLE[DIALOG_STYLE
            .find("#deepnest-app-frame {")
            .expect("the frame has a rule")..];
        let frame = &frame[..frame.find('}').expect("the rule closes")];
        assert!(frame.contains("position: fixed"), "{frame}");
        assert!(frame.contains("inset: 0"), "{frame}");
        // And nothing in the stylesheet moves an app's own body: the stage's reset is named.
        for rule in DIALOG_STYLE.lines() {
            let rule = rule.trim_start();
            assert!(
                !(rule.starts_with("body") || rule.starts_with("html {")),
                "an unscoped `{rule}` would move every app's page"
            );
        }
    }

    #[test]
    fn a_window_inside_the_frame_takes_the_corner_the_stage_does_not() {
        // An app whose own markup asked for a window gets a second dialog, drawn inside the frame
        // while the stage's own dialog stands over it. A nested document cannot paint over the
        // stage's root — that root carries the largest `z-index` a page can name — so at the same
        // offsets the framed window was invisible and a click there was the stage's. Measured in
        // Chrome before this rule: one press at the shared pixel opened the stage's panel, titled
        // with the slug, while the app's own stayed shut (#140).
        //
        // The marker comes from the one fact the dialog has without asking the page it is in: a
        // document that is not its own top is inside a frame.
        assert!(
            DIALOG_SCRIPT.contains("if (window.top !== window) {"),
            "the framed window does not know it is in a frame"
        );
        assert!(
            DIALOG_SCRIPT.contains(r#"root.setAttribute("data-deepnest-in-frame", "")"#),
            "the framed window carries no marker for the stylesheet"
        );
        // The corner, and then the panel: a panel left anchored to `right: 0` under a root that
        // moved to the left would open across the ball it had just been moved away from.
        let framed = &DIALOG_STYLE[DIALOG_STYLE
            .find("#deepnest-dialog[data-deepnest-in-frame] {")
            .expect("a window inside the frame has no corner of its own")..];
        let framed = &framed[..framed.find('}').expect("the rule closes")];
        assert!(framed.contains("right: auto"), "{framed}");
        assert!(framed.contains("left: 1rem"), "{framed}");

        let panel = &DIALOG_STYLE[DIALOG_STYLE
            .find("#deepnest-dialog[data-deepnest-in-frame] #deepnest-dialog-panel {")
            .expect("the framed window's panel opens the way its ball did not go")..];
        let panel = &panel[..panel.find('}').expect("the rule closes")];
        assert!(panel.contains("right: auto"), "{panel}");
        assert!(panel.contains("left: 0"), "{panel}");

        // And the corner the stage's own window has always had, unchanged: what moves is the window
        // that had never been reachable, not the one people have been using.
        //
        // Read off the rule that positions the root rather than matched as one literal spanning
        // lines: a Windows checkout gives this file CRLF, so `include_str!` hands over `\r\n` and a
        // literal with `\n` in it matches only where the checkout uses LF. Measured on the Windows
        // runner, where exactly that assertion failed on this change (#141) while the same test was
        // green here. `lines()` and single-line fragments read the same on both.
        let mut root_rule = None;
        let mut rest = DIALOG_STYLE;
        while let Some(at) = rest.find("#deepnest-dialog {") {
            let body = &rest[at..];
            let body = &body[..body.find('}').expect("the rule closes")];
            if body.contains("position: fixed") {
                root_rule = Some(body);
                break;
            }
            rest = &rest[at + "#deepnest-dialog {".len()..];
        }
        let corner = root_rule.expect("the stage's own window has no corner");
        for needed in ["right: 1rem", "bottom: 1rem"] {
            assert!(
                corner.contains(needed),
                "the stage's own window no longer stands in its corner: {corner}"
            );
        }
        // Two balls on one page, so each one has to say which window it opens.
        assert!(
            DIALOG_SCRIPT.contains(r#"var ballName = (wanted && wanted.label) || "deepnest";"#),
            "both balls announce themselves as deepnest"
        );
    }

    #[test]
    fn the_panel_hands_its_own_type_to_every_node_the_reset_touches() {
        // `#deepnest-dialog *` starts with `all: initial`, which is what stops an app's stylesheet
        // from reaching in. It also put every descendant that relied on inheriting its type back to
        // the browser's *default*, which is not what this panel is: measured in Chrome, 22 kinds of
        // node — the answer's paragraphs, list items, table cells and links, the spans of a tool
        // call, the disclosure above a call's output, the composer's form — came out Times, 16px,
        // rgb(0, 0, 0) inside a 12–13px sans panel. The agent's answer was the largest and oldest
        // type in the dialog.
        //
        // One rule, and `inherit` rather than a copied font: a rule per tag answers only for the
        // tags someone remembered, and this file has already had to grow such a list twice.
        let reset = DIALOG_STYLE
            .find("#deepnest-dialog * {")
            .expect("the reset no longer separates the root from its descendants");
        let after = &DIALOG_STYLE[reset..];
        let block = &after[..after.find('}').expect("the reset rule ends")];
        assert!(
            block.contains("font: inherit;"),
            "every descendant is still left at the browser's own family, size and line-height"
        );
        assert!(
            block.contains("color: inherit;"),
            "every descendant is still left at the browser's initial colour, which is black"
        );
        // Neither property is inherited from the parent's *rule*, only from its value — emphasis
        // and a link marker are therefore two things the reset takes that no `inherit` can give
        // back, so each states its own.
        for rule in [
            "#deepnest-dialog .deepnest-said strong",
            "#deepnest-dialog .deepnest-said em",
        ] {
            assert!(
                DIALOG_STYLE.contains(rule),
                "{rule} is unstyled, so emphasis draws like the words around it"
            );
        }
        assert!(
            DIALOG_STYLE.contains("text-decoration: underline;"),
            "a link is marked by colour alone, which a reader who cannot see blue does not get"
        );
    }

    #[test]
    fn the_dialog_says_what_went_wrong_instead_of_failing_silently() {
        // Three failures a user can hit, each with a different next step, and the box has to name
        // the step: the grant expired, the server is gone, and the answer was a refusal.
        assert!(DIALOG_SCRIPT.contains("reload the page"));
        assert!(
            DIALOG_SCRIPT.contains("result.status === 401"),
            "the expired capability has to be recognised by its own status: without that test the \
             box falls through to the server's raw refusal and never names the reload that mints \
             another grant"
        );
        assert!(DIALOG_SCRIPT.contains("did not reach deepnest"));
        assert!(DIALOG_SCRIPT.contains("result.body.error"));
    }

    #[test]
    fn the_dialog_builds_its_box_without_inner_html() {
        // The agent's answer is model output, and a slug is a directory name: both are text.
        // The assignment forms, not the bare word: this file's own header names `innerHTML` while
        // explaining why it is not used, and an assertion on the word would fail on that sentence
        // rather than on a mistake.
        assert!(
            !DIALOG_SCRIPT.contains(".innerHTML"),
            "text from a model or a filesystem must not become markup"
        );
        assert!(
            !DIALOG_SCRIPT.contains("innerHTML ="),
            "text from a model or a filesystem must not become markup"
        );
        assert!(DIALOG_SCRIPT.contains("textContent"));
        // And the stylesheet has to style the box it builds: `all: initial` leaves a textarea
        // with no border and no size, so a box with no rule would be invisible.
        for selector in [
            "#deepnest-dialog-input",
            "#deepnest-dialog-send",
            "#deepnest-dialog-status",
        ] {
            assert!(DIALOG_STYLE.contains(selector), "{selector} is unstyled");
        }
    }

    #[test]
    fn the_dialog_shows_the_widening_request_and_answers_it_only_when_clicked() {
        // The route, what it asks, the reason it gives, and the answer — all four, or the person is
        // clicking a button whose object they cannot see.
        assert!(
            DIALOG_SCRIPT.contains("/escalation"),
            "the dialog never asks for a question"
        );
        assert!(
            DIALOG_SCRIPT.contains("pending"),
            "it does not read the question"
        );
        assert!(
            DIALOG_SCRIPT.contains("justification"),
            "the reason the agent gave is not shown"
        );
        assert!(DIALOG_SCRIPT.contains("approve"), "it never answers");
        // Buttons, not a timer: nothing in this file may answer without a person.
        assert!(
            DIALOG_SCRIPT.contains("disable") || DIALOG_SCRIPT.contains("disabled"),
            "a second click during the answer is not guarded against"
        );
        // Polling while the turn is in flight, and stopped when it is not: a poll that outlives the
        // turn is a page asking for a question nobody is asking.
        assert!(DIALOG_SCRIPT.contains("setInterval"), "nothing polls");
        assert!(
            DIALOG_SCRIPT.contains("clearInterval"),
            "a poll outlives the turn it was started for"
        );
        for selector in [
            "#deepnest-dialog-asked",
            "#deepnest-dialog-asked-what",
            "#deepnest-dialog-asked-why",
            "#deepnest-dialog-allow",
            "#deepnest-dialog-refuse",
        ] {
            assert!(DIALOG_STYLE.contains(selector), "{selector} is unstyled");
        }
        // `all: initial` leaves a button with no border and no size, so a hidden block that becomes
        // visible needs its own rule for `[hidden]` as well as for itself.
        assert!(
            DIALOG_STYLE.contains("#deepnest-dialog-asked[hidden]"),
            "the question cannot be hidden again"
        );
    }

    #[test]
    fn a_refusal_carries_the_words_the_person_typed_and_an_approval_does_not() {
        // `Answer::Denied { reason }` reaches the model as "They said: …", and an empty reason
        // leaves it reading a bare refusal — the one answer it cannot act on, since `Denied` and
        // `Unanswered` are kept apart precisely because the next move differs. So there has to be
        // a field to type into, and the route has to receive it.
        assert!(
            DIALOG_SCRIPT.contains("deepnest-dialog-reason"),
            "there is nowhere to say why"
        );
        assert!(
            DIALOG_STYLE.contains("#deepnest-dialog-reason"),
            "the field is unstyled, and `all: initial` left it with no border and no size"
        );
        // The body is built once, from a verdict that may or may not carry the words. Pinned as a
        // shape rather than as a word, so the read is "the reason reaches the request" and not
        // "the string 'reason' appears somewhere in this file".
        assert!(
            DIALOG_SCRIPT.contains("JSON.stringify(verdict)"),
            "the answer is not built from the verdict"
        );
        assert!(
            DIALOG_SCRIPT.contains("verdict.reason"),
            "the words never reach the request"
        );
        // And only on a refusal, only when there are some: the route's verdict refuses a key it
        // does not know, so an approval must not carry a `reason` at all.
        assert!(
            DIALOG_SCRIPT.contains("if (!approved)") && DIALOG_SCRIPT.contains("if (whyText)"),
            "a reason is sent with an approval, or an empty one is sent as if it were words"
        );
        // A reason left in the box would answer the next question with the previous refusal.
        assert!(
            DIALOG_SCRIPT.contains(r#"whyNot.value = """#),
            "the field keeps the last refusal"
        );
    }

    #[test]
    fn the_dialog_watches_the_route_that_reports_a_rebuild() {
        // The dialog's own copy of the route, beside the panel's: both are strings on this side and
        // verbs on the server's, so the only thing that can keep them equal is a line like this.
        // `build` is the route a turn that changed the app leaves behind, and the dialog is what
        // turns its answer into a reload.
        assert!(
            DIALOG_SCRIPT.contains("/build"),
            "the dialog never asks whether the rebuild finished, so a turn that changed the app \
             leaves the page showing the binary from before it"
        );
        assert!(DIALOG_SCRIPT.contains("location.reload()"));
    }

    #[test]
    fn the_panel_asks_for_the_update_check_outside_the_markup() {
        // The check is a request per skill to somebody else's server, so the page must not be
        // waiting on it: the script asks after the markup is already readable, and the answer is
        // appended rather than rendered. Both halves are asserted, because either one alone would
        // pass while the panel still blocked on a network it does not need.
        assert!(
            SCRIPT.contains("/api/skills/updates"),
            "the panel never asks whether a newer skill release exists"
        );
        assert!(
            !PAGE.contains("/api/skills/updates"),
            "the update check is rendered into the markup, which makes the page wait for a network"
        );
        assert!(
            PAGE.contains("id=\"skills-section\""),
            "the script appends into a section the markup does not have"
        );
    }

    #[test]
    fn the_panel_asks_for_a_refresh_with_a_post_that_names_one_skill() {
        // A refresh runs a program on the user's machine, so the script must ask for it with a verb a
        // browser never prefetches and a body naming the skill: a link would make the request by
        // being pointed at, and one button that refreshed everything would act on a set nobody saw.
        assert!(
            SCRIPT.contains("/api/skills/refresh"),
            "the panel has no way to ask for a refresh, so the route is unreachable from the product"
        );
        assert!(
            SCRIPT.contains("JSON.stringify({ name: name })"),
            "the refresh is asked for without naming the skill it is about"
        );
        // The server answers `202` and the publisher takes as long as the package does, so the script
        // has to read the same route back for the outcome.
        assert!(
            SCRIPT.matches("/api/skills/refresh").count() >= 2,
            "the script asks for a refresh and never reads its outcome back"
        );
    }

    #[test]
    fn the_panel_reads_the_skills_section_again_after_a_refresh() {
        // A refresh changes what that section says: the skill moves out of the offer list into the
        // installed one, both counts in the summary change, and the line under its name stops
        // saying the catalog has it and this machine does not. A page that never read those again
        // showed a successful install as a press that did nothing, and kept offering Install for a
        // skill that was already on disk — so the section is re-read from the page rather than
        // patched here, and both halves cannot disagree about it.
        assert!(
            SCRIPT.contains("new DOMParser()"),
            "the panel never reads the skills section again, so an install leaves the offer row \
             standing next to the file it just wrote"
        );
        assert!(
            SCRIPT.contains(r#"getElementById("skills-section")"#),
            "the section the script re-reads is not the one the markup carries"
        );
        assert!(
            PAGE.contains(r#"<section id="skills-section" class="zone">"#),
            "the script looks the section up by an id the markup does not have"
        );
        // The way out, which the bundle's `LSUIElement` makes load-bearing: with no Dock icon there
        // is no Dock Quit item. The menu-bar item (`crates/deepnest/src/menubar.rs`) is the other
        // one, and it is macOS's alone — a full-screen app, a hidden menu bar, another platform and
        // any session with no window server all lack it. A page whose button the markup does not
        // carry would be a program with no way to stop it short of `kill` in every one of those.
        assert!(
            PAGE.contains(r#"id="quit""#),
            "the page carries no quit control, so a hidden app has no way to be stopped"
        );
        assert!(
            SCRIPT.contains(r#"api(QUIT"#),
            "the quit button is drawn without anything that sends the request it exists for"
        );
        // Only that section: the dialog had to give up a whole-tab reload because it took the
        // conversation with it, and a half-typed app name is the same loss one page over.
        assert!(
            !SCRIPT.contains("location.reload()"),
            "the panel reloads the tab to show one new skill, taking every other field with it"
        );
    }

    #[test]
    fn the_script_calls_the_routes_the_server_has() {
        // Cheap guard against a script and a router drifting apart: every path the script fetches
        // is one this repository serves.
        for path in [
            "/api/health",
            "/api/apps",
            "/api/config",
            "/api/skills/updates",
            "/api/skills/refresh",
        ] {
            assert!(
                SCRIPT.contains(path),
                "the script never calls {path}, so either it is dead or this test is stale"
            );
        }
        // And the one route the markup names is the one the server answers.
        assert_eq!(SCRIPT_PATH, "/panel.js");
    }

    #[test]
    fn the_panel_asks_before_a_delete_and_names_what_goes_with_it() {
        // The one control on this page whose press cannot be undone, and the reason it is checked
        // as text rather than as a shape: a delete button that posted without asking is one
        // mis-click away from deleting a database, and nothing else on the page would notice.
        assert!(
            SCRIPT.contains("window.confirm"),
            "the delete control posts without asking"
        );
        // The question has to name the loss, not just the app: "delete notes?" is a question
        // nobody can answer well.
        for loss in ["database", "agent's conversation", "no undo"] {
            assert!(SCRIPT.contains(loss), "the question never mentions {loss}");
        }
        // And the request carries the app's own name, which is what the server checks.
        assert!(
            SCRIPT.contains("/delete?confirm="),
            "the delete request would be refused for naming nothing"
        );
        // Deleting is not one of the verbs: those are re-runnable, and this one is not, so it is
        // drawn after them and outside the set the state decides.
        let verbs = SCRIPT
            .find(r#"(app.state === "running" ? ["stop", "restart"] : ["build"])"#)
            .expect("the verbs inside an object are not decided by the state");
        let deleting = SCRIPT
            .find(r#"button("delete", "btn quiet small danger""#)
            .expect("there is no delete control, so this test is stale");
        assert!(
            verbs < deleting,
            "delete is drawn among the verbs a state can re-run"
        );
    }

    #[test]
    fn the_panel_offers_only_the_verbs_the_state_can_use() {
        // The server's rule, and the reason this is worded as a rule rather than as a shape:
        // `POST /api/apps/<slug>/start` on an app that is already running answers `409`, and
        // `stop` on one that is not answers `stopped` again having done nothing. Every row used to
        // carry build, start, stop and restart regardless, so four of the five controls on screen
        // were presses whose only possible outcome was an error or a no-op.
        assert!(
            !SCRIPT.contains(r#"["build", "start", "stop", "restart"].forEach"#),
            "every app still gets the same four verbs, whatever state it is in"
        );
        assert!(
            SCRIPT.contains(r#"(app.state === "running" ? ["stop", "restart"] : ["build"])"#),
            "the verbs inside an object are not decided by whether it is running"
        );
        // Start left that set: it is the collapsed line's one press for an app that is not
        // running, and offering it again under the object would be one press drawn twice.
        assert!(
            SCRIPT.contains(r#"return button("Start", "btn primary small""#),
            "an app that is not running has no press that starts it"
        );
        // A failure carries the reason the supervisor recorded, on the row it belongs to: that one
        // fact decides whether the next press is Start or a look at the log, and it used to arrive
        // only as the answer to a press that failed.
        assert!(
            SCRIPT.contains("app.reason"),
            "the reason an app failed never reaches its row"
        );
    }

    #[test]
    fn open_is_a_link_only_when_something_is_listening() {
        // `GET /app/<slug>/` answers `503` in plain text for an app that is not running, so "Open"
        // was a link to an error page — the first control on the row and the one that could not
        // work. The word stays where it was, so a row does not change shape between states.
        // The press is the state's and is decided before it is drawn: an app that is stopped or
        // failed gets Start, and anything else gets the door. A supervisor that answered nothing is
        // not evidence the app is down, so the link stays where it may work.
        let guard = SCRIPT
            .find(r#"if (app.state !== "stopped" && app.state !== "failed") {"#)
            .expect("the press is drawn without asking what state the app is in");
        let href = SCRIPT
            .find(r#"open.href = "/app/""#)
            .expect("the link has no target, so this test is stale");
        assert!(
            guard < href,
            "the href is set before the state is consulted, so a stopped app links to a 503"
        );
        assert!(
            SCRIPT.contains(r#"return button("Start", "btn primary small""#),
            "an app that cannot be opened is offered no press that starts it"
        );
    }

    #[test]
    fn a_state_nobody_could_determine_is_not_drawn_as_stopped() {
        // `/api/apps` answers null in every process field when the process that serves it has no
        // supervisor to ask. A chip saying "stopped" there would be a guess, and the guess sends
        // someone to start an app that may be serving already — so nothing is drawn, and every
        // verb is offered because none of the four is refused in that state.
        assert!(
            SCRIPT.contains(
                r#"if (app.state !== "running" && app.state !== "stopped" && app.state !== "failed") {"#
            ),
            "the chip is drawn without checking that there is a state to draw"
        );
        let badge = SCRIPT
            .find("function stateBadge(app) {")
            .expect("the state badge has no definition this test can reach");
        let body = &SCRIPT[badge..];
        let none = body
            .find("return null;")
            .expect("an unknown state still produces a badge, and a badge is a claim");
        let built = body
            .find(r#"element("span", "badge ""#)
            .expect("the badge is never built, so this test is stale");
        assert!(
            none < built,
            "the badge is built before the state is checked, so an unknown state draws one"
        );
        // And the unknown state keeps the press the page can still honestly offer: the door.
        assert!(
            SCRIPT.contains(r#"if (app.state !== "stopped" && app.state !== "failed") {"#),
            "an unknown state is drawn as one that needs starting, which is a guess"
        );
    }

    #[test]
    fn a_long_conversation_can_be_read_back_to_its_first_exchange() {
        // The server sends every turn the app has, and the transcript draws a window of them. The
        // window is what a long session needs; a window nothing can move is the first exchange —
        // the one that says what the app was asked to be — drawn nowhere and said to be nowhere.
        // `numbered` rather than `turns`: the slice is taken over the conversation with each turn
        // carrying its own number, which is what lets a searched-for exchange keep it. The window
        // itself is the same window, and this test is about the window.
        assert!(
            DIALOG_SCRIPT.contains("numbered.slice(-shownTurns)"),
            "the transcript draws a fixed slice, so nothing can reach past it"
        );
        assert!(
            DIALOG_SCRIPT.contains("shownTurns += TURNS_SHOWN;"),
            "the window has no way to grow, so the oldest turns stay unreachable"
        );
        assert!(
            DIALOG_SCRIPT.contains("deepnest-dialog-earlier"),
            "the turns the window has not reached are offered by no control"
        );
        assert!(
            DIALOG_SCRIPT.contains("earlier message"),
            "the control does not say how much of the conversation is behind it"
        );
        assert!(
            !DIALOG_SCRIPT.contains("turns.slice(-TURNS_SHOWN)"),
            "one call site still draws the fixed window the control cannot move"
        );

        // Reaching them adds turns above the ones on screen, and the reader is looking at one of
        // those: the box grows under them, so the place is held against what was added.
        assert!(
            DIALOG_SCRIPT.contains("holdingPlace = true;"),
            "revealing earlier turns redraws without marking where they were added"
        );
        assert!(
            DIALOG_SCRIPT.contains("wasTop + (transcript.scrollHeight - wasTall)"),
            "a prepend restores the offset from the top, which scrolls the reader up"
        );

        // And a conversation left for another one starts at the window, not at whatever the last
        // one had been opened out to.
        assert!(
            DIALOG_SCRIPT.matches("shownTurns = TURNS_SHOWN;").count() >= 2,
            "switching conversations keeps the previous one's window"
        );

        // The control is a button inside a box whose every element starts at `all: initial`, which
        // resets `display` along with everything else: without a `display` of its own it is an
        // inline button that cannot fill the line it sits on.
        let rule = DIALOG_STYLE
            .split("#deepnest-dialog-earlier {")
            .nth(1)
            .expect("the earlier-turns control has no rule of its own");
        let rule = &rule[..rule.find('}').expect("the rule never closes")];
        assert!(
            rule.contains("display: block"),
            "the control declares no display, so `all: initial` leaves it inline"
        );
        assert!(
            DIALOG_STYLE.contains(".deepnest-turn:first-of-type"),
            "the first turn drawn still matches `:first-child`, which the control broke"
        );
    }

    /// The stylesheet with every comment taken out, so a value quoted in prose — and this file
    /// quotes several, on purpose — is not counted as a value in use.
    fn without_comments(css: &str) -> String {
        let mut out = String::with_capacity(css.len());
        let mut rest = css;
        while let Some(open) = rest.find("/*") {
            out.push_str(&rest[..open]);
            match rest[open..].find("*/") {
                // An unclosed comment swallows what follows it, exactly as a browser would.
                Some(close) => rest = &rest[open + close + 2..],
                None => return out,
            }
        }
        out.push_str(rest);
        out
    }

    /// Every colour the stylesheet spells out: the `#`-forms long enough to be one, and the
    /// functional ones. A selector is not a colour: `#deepnest-dialog` starts with a run that is not
    /// all hex digits, and no id in this file is.
    fn colour_literals(css: &str) -> Vec<String> {
        let mut found = Vec::new();
        let bytes = css.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'#' {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len() && (bytes[end] as char).is_ascii_alphanumeric() {
                    end += 1;
                }
                let run = &css[start..end];
                if matches!(run.len(), 3 | 4 | 6 | 8) && run.chars().all(|c| c.is_ascii_hexdigit())
                {
                    found.push(format!("#{run}"));
                }
                i = end;
                continue;
            }
            for form in ["rgb(", "rgba(", "hsl(", "hsla("] {
                if css[i..].starts_with(form) {
                    let end = css[i..].find(')').map(|n| i + n + 1).unwrap_or(bytes.len());
                    found.push(css[i..end].to_string());
                    i = end;
                    break;
                }
            }
            i += 1;
        }
        found
    }

    /// The custom property names a piece of CSS declares, and the ones it reads through `var()`.
    fn names_in(css: &str, marker: &str) -> Vec<String> {
        let mut found = Vec::new();
        let mut rest = css;
        while let Some(at) = rest.find("--") {
            rest = &rest[at + 2..];
            let mut end = 0;
            while end < rest.len() {
                let c = rest.as_bytes()[end];
                if c.is_ascii_alphanumeric() || c == b'-' {
                    end += 1;
                } else {
                    break;
                }
            }
            let tail = &rest[end..];
            if tail.starts_with(marker) {
                found.push(format!("--{}", &rest[..end]));
            }
        }
        found
    }

    #[test]
    fn the_dialogs_colours_are_named_once_and_read_by_name() {
        // `docs/design.md` sets the standard for the apps deepnest generates — "the look is one token
        // block, not a stylesheet" — and this panel was the one stylesheet in the repository that
        // broke it: 155 colour expressions written as 70 literals, among them eighteen evenly-spaced
        // opacities of one ink and two blues two units apart. A colour written into a rule is a
        // colour nobody can restyle, which costs more here than anywhere else in the page: the panel
        // is a guest on a page deepnest does not own.
        //
        // Four things are checked, because a block that exists is not a block that is used, and a
        // block that leaks is not a block at all.
        let css = without_comments(DIALOG_STYLE);

        // 1. It exists, and it is the dialog's own root rather than `:root`. A generated app declares
        //    its palette on `:root` (`docs/design.md`), so a block written there would restyle the
        //    app's page instead of the panel on top of it.
        let at = css
            .find("--dn-")
            .expect("the stylesheet names no colour at all");
        let open = css[..at]
            .rfind('{')
            .expect("the first token is outside any rule");
        let line = css[..open].rfind('\n').map(|n| n + 1).unwrap_or(0);
        assert_eq!(
            css[line..open].trim(),
            "#deepnest-dialog",
            "the token block is declared somewhere other than the dialog's own root"
        );
        assert!(
            !css.contains(":root"),
            "the stylesheet declares onto `:root`, which is the app's own palette"
        );

        // 2. Every name in the block carries the prefix, so no two palettes can meet by name.
        let close = at + css[at..].find('}').expect("the token block never closes");
        let rules = &css[close..];
        // Every name the stylesheet declares anywhere, and every name it reads anywhere: there is
        // more than one block now, and a check that looked inside one of them would call the other
        // one's tokens undeclared.
        let declared = names_in(&css, ":");
        assert!(declared.len() > 20, "the token block is not a vocabulary");
        for name in &declared {
            assert!(
                name.starts_with("--dn-"),
                "{name} is unprefixed, so it can collide with the app's own tokens"
            );
        }

        // 3. No rule outside the block names a colour. This is the assertion the whole change is
        //    for: a literal added below it in a later change fails here.
        let literals = colour_literals(rules);
        assert!(
            literals.is_empty(),
            "colours are still written into the rules: {literals:?}"
        );

        // 4. The two directions of use agree: nothing is read that was never declared — a typo here
        //    is not a compile error, it is a property that silently resolves to nothing — and nothing
        //    is declared that nothing reads, which is a colour described and then abandoned.
        let read = names_in(&css, ")");
        for name in &read {
            assert!(
                declared.iter().any(|d| d == name),
                "{name} is read but never declared"
            );
        }
        for name in &declared {
            assert!(
                read.iter().any(|r| r == name),
                "{name} is declared and never read"
            );
        }
    }

    /// Every `prop: value` pair in a stylesheet, with the selector in front of it dropped and
    /// anything after the rule's closing brace cut away. Enough to ask what a declaration says.
    fn declarations(css: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for chunk in css.split(';') {
            let chunk = chunk.rsplit('{').next().unwrap_or(chunk);
            let Some(colon) = chunk.find(':') else {
                continue;
            };
            let value = &chunk[colon + 1..];
            out.push((
                chunk[..colon].trim().to_string(),
                value.split('}').next().unwrap_or(value).trim().to_string(),
            ));
        }
        out
    }

    /// The value with every `var(...)` taken out, so what is left is what the rule spells itself.
    fn without_var(value: &str) -> String {
        let mut out = String::new();
        let mut rest = value;
        while let Some(at) = rest.find("var(") {
            out.push_str(&rest[..at]);
            match rest[at..].find(')') {
                Some(close) => rest = &rest[at + close + 1..],
                None => return out,
            }
        }
        out.push_str(rest);
        out
    }

    fn spells_a_length(value: &str) -> bool {
        let bytes = value.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i].is_ascii_digit() {
                let mut end = i;
                while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
                    end += 1;
                }
                let number: f64 = value[i..end].parse().unwrap_or(0.0);
                let tail = &value[end..];
                // A one-pixel offset is a hairline that overlaps its neighbour — `margin: -1px`
                // pulls a rule up onto the one above it. That is a border, not a step on a spacing
                // scale, and naming it would put a value in the block that means nothing.
                if tail.starts_with("px") && number > 1.0 {
                    return true;
                }
                if tail.starts_with("rem") {
                    return true;
                }
                i = end;
                continue;
            }
            i += 1;
        }
        false
    }

    #[test]
    fn the_dialogs_type_and_rhythm_are_named_too() {
        // The colour half of this block landed first. This is the rest of it, and the argument is the
        // same one layer down: 6 sizes, 5 leadings, 9 radii and 18 spacings are not a scale, and the
        // spacings ran at 0.05rem — 0.8 px — apart, which is a grid nothing could have been designed
        // to. What they were was the residue of many separate afternoons.
        let css = without_comments(DIALOG_STYLE);

        // 1. The block is the dialog's own, for the reason the colour block states: a generated app
        //    declares its palette and its rhythm on `:root`, and this panel is a guest on that page.
        let at = css
            .find("--dn-space-2xs")
            .expect("the stylesheet names no spacing at all");
        let open = css[..at]
            .rfind('{')
            .expect("the first spacing token is outside any rule");
        let line = css[..open].rfind('\n').map(|n| n + 1).unwrap_or(0);
        assert_eq!(
            css[line..open].trim(),
            "#deepnest-dialog",
            "type and rhythm are declared somewhere other than the dialog's own root"
        );

        // 2. Each family is a vocabulary rather than one value renamed.
        for (prefix, least) in [
            ("--dn-text-", 6),
            ("--dn-leading", 4),
            ("--dn-radius-", 5),
            ("--dn-space-", 9),
        ] {
            let names: Vec<&str> = css
                .match_indices(prefix)
                .map(|(at, _)| {
                    let rest = &css[at..];
                    let end = rest
                        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                        .unwrap_or(rest.len());
                    &rest[..end]
                })
                .collect();
            let distinct: std::collections::BTreeSet<&&str> = names.iter().collect();
            assert!(
                distinct.len() >= least,
                "{prefix} holds {} names, not the {least} the scale needs",
                distinct.len()
            );
        }

        // 3. Nothing in the four families spells a length of its own. This is the assertion the
        //    change is for: a value added below the block in a later change fails here.
        let families = |prop: &str| {
            prop == "font"
                || prop == "font-size"
                || prop == "gap"
                || prop == "row-gap"
                || prop == "column-gap"
                || prop.ends_with("radius")
                || prop.starts_with("padding")
                || prop.starts_with("margin")
        };
        let spelled: Vec<String> = declarations(&css)
            .into_iter()
            .filter(|(prop, _)| families(prop))
            .filter(|(_, value)| spells_a_length(&without_var(value)))
            .map(|(prop, value)| format!("{prop}: {value}"))
            .collect();
        assert!(
            spelled.is_empty(),
            "lengths are still written into the rules: {spelled:?}"
        );

        // 4. Every name the rules read is one the block declares. A typo here is not a compile error
        //    — it is a property that silently resolves to nothing.
        let declared: std::collections::BTreeSet<String> = declarations(&css)
            .into_iter()
            .filter(|(prop, _)| prop.starts_with("--dn-"))
            .map(|(prop, _)| prop)
            .collect();
        for name in names_in(&css, ")") {
            assert!(
                declared.contains(&name),
                "{name} is read but never declared"
            );
        }

        // 5. The two list indents stay apart. Measured: the answer's list indented 1.15rem and a list
        //    nested inside it 0.85rem, and collapsing both onto one token made the nesting invisible
        //    — a design regression no colour-and-contrast check would have caught, because nothing
        //    about it is a colour.
        let value_of = |name: &str| {
            let needle = format!("{name}:");
            let found = css
                .find(&needle)
                .unwrap_or_else(|| panic!("{name} is not declared"));
            let rest = &css[found + needle.len()..];
            rest[..rest.find(';').expect("the token never ends")]
                .trim()
                .to_string()
        };
        let outer = value_of("--dn-space-4xl");
        let nested = value_of("--dn-space-3xl");
        assert_ne!(
            outer, nested,
            "a list inside a list indents the same as its parent, so the nesting is invisible"
        );
    }
}
