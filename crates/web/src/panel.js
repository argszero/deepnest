// The panel's script. No framework and no build step: this file is served as written, so what a
// user's browser runs is what is in the repository.
//
// Two rules hold throughout, and both are about the fact that the strings this page renders come
// from the filesystem — an app's directory name, an error the server wrote:
//
// 1. Text from anywhere is inserted with `textContent`, never `innerHTML`. The policy forbids inline
//    script, so a string cannot execute on its own; `textContent` is what stops it from becoming
//    markup that a later mistake could act on.
// 2. The control token is read from the DOM and sent as a bearer credential. It is never put in a
//    URL, so it never lands in the browser's history or in a `Referer`.

(function () {
  "use strict";

  function meta(name) {
    var element = document.querySelector('meta[name="' + name + '"]');
    return element ? element.getAttribute("content") : "";
  }

  var TOKEN = meta("deepnest-token");
  var PORT = meta("deepnest-port");

  // Where the panel asks the process to stop. A literal here for the same reason the paths below
  // are literals: this file is served as written, and a constant shared with the server would need
  // a build step this page does not have.
  var QUIT = "/api/quit";

  var status = document.getElementById("status");
  var firstRun = document.getElementById("first-run");
  var appsBox = document.getElementById("apps");
  var appsFact = document.getElementById("apps-fact");
  var appsCount = document.getElementById("apps-count");
  var verdict = document.getElementById("verdict");
  var verdictText = document.getElementById("verdict-text");
  var modelFact = document.getElementById("model-fact");
  var modelValue = document.getElementById("model-value");

  // One place the answer is parsed, so a refusal the server wrote reaches the user as text rather
  // than as "[object Object]" or as silence.
  function api(path, options) {
    options = options || {};
    options.headers = options.headers || {};
    options.headers["Authorization"] = "Bearer " + TOKEN;
    if (options.body) {
      options.headers["Content-Type"] = "application/json";
    }
    options.mode = "same-origin";
    options.cache = "no-store";
    return fetch(path, options).then(function (response) {
      return response.text().then(function (text) {
        var body = null;
        if (text) {
          try {
            body = JSON.parse(text);
          } catch (error) {
            body = { error: text };
          }
        }
        if (!response.ok) {
          var reason =
            body && (body.error || body.detail)
              ? body.error || body.detail
              : response.status + " " + response.statusText;
          throw new Error(reason);
        }
        return body;
      });
    });
  }

  function say(text, kind) {
    status.textContent = text || "";
    status.className = "note" + (kind ? " " + kind : "");
  }

  function element(tag, className, text) {
    var node = document.createElement(tag);
    if (className) {
      node.className = className;
    }
    if (text !== undefined && text !== null) {
      node.textContent = String(text);
    }
    return node;
  }

  function button(label, className, onClick) {
    var node = element("button", className || "", label);
    node.type = "button";
    node.addEventListener("click", function () {
      node.disabled = true;
      Promise.resolve(onClick()).then(
        function () {
          node.disabled = false;
        },
        function (error) {
          node.disabled = false;
          say(String(error.message || error), "bad");
        }
      );
    });
    return node;
  }

  // ---- the model endpoint -------------------------------------------------------------------

  // The verdict is one word and one colour, and both come from the single fact this page has:
  // whether `config.toml` names a model. It is not a verdict about whether the endpoint answers —
  // nothing on this page has asked it anything, and the design leaves that question to the first
  // turn, because a config the binary starts on is a config it never probed. "Configured" is the
  // whole of what a save proves.
  function setVerdict(kind, text) {
    verdict.className = "verdict " + kind;
    verdictText.textContent = text;
  }

  function renderEndpoint(state) {
    var configured = !!(state && state.configured);
    var model = configured ? state.model || "unnamed model" : "none yet";
    setVerdict(configured ? "ok" : "warn", configured ? "Configured" : "No model");
    modelFact.textContent = "";
    modelFact.appendChild(element("code", "", model));
    modelValue.textContent = model;
    modelValue.className = "value" + (configured ? "" : " unset");
    if (configured) {
      firstRun.hidden = true;
    }
  }

  // The form is behind the row rather than always open. On the first run it is already open,
  // because the markup says so — the server knows whether a model exists, and a reader with script
  // off needs the one form that has to be filled in.
  document.getElementById("model-change").addEventListener("click", function () {
    firstRun.hidden = !firstRun.hidden;
  });

  function refreshEndpoint() {
    // `/api/config` rather than `/api/health`: the health probe carries no user data and therefore
    // names no model, which is exactly why it can be read without the token.
    return api("/api/config").then(renderEndpoint);
  }

  document.getElementById("endpoint-form").addEventListener("submit", function (event) {
    event.preventDefault();
    var payload = {
      base_url: document.getElementById("base-url").value.trim(),
      api_key: document.getElementById("api-key").value,
      model: document.getElementById("model").value.trim()
    };
    say("Saving the endpoint…");
    api("/api/config", { method: "POST", body: JSON.stringify(payload) })
      .then(function (saved) {
        // The key's own field is cleared: it is in `config.toml` now, and a password input that
        // still holds it is one screenshot away from being a leak.
        document.getElementById("api-key").value = "";
        say("Saved. The first turn is what finds out whether it answers.", "good");
        return renderEndpoint(saved);
      })
      .catch(function (error) {
        say("Could not save: " + (error.message || error), "bad");
      });
  });

  // ---- the app list -------------------------------------------------------------------------

  // What each state may be offered. This is the server's own rule rather than a preference:
  // `start` on a running app is refused with `409`, and `Open` on one that is not running answers
  // `503` in plain text, so a row that drew both for every app was offering presses whose only
  // possible outcome was an error.
  //
  // A restart is a stop then a start, so once the app is down it means what Start means and is not
  // drawn beside it. A build is what makes a stopped app startable at all; on a running app it
  // replaces a binary the live process will not pick up until it is restarted, which is why it
  // belongs with Start rather than with Open.
  var VERBS = {
    running: ["stop", "restart"],
    stopped: ["start", "build"],
    failed: ["start", "build"]
  };

  // Offered when the process cannot be asked at all: `/api/apps` answers null in every process
  // field then, and none of the four is refused in that state, so drawing only some of them would
  // be a guess in the one case where guessing is wrong.
  var VERBS_UNKNOWN = ["build", "start", "stop", "restart"];

  // The chip, or nothing at all.
  //
  // Null means the listing could not reach a supervisor, and that is deliberately *not* drawn as
  // "stopped": a chip is a claim, and the wrong claim here sends someone to start an app that may
  // be answering requests already.
  function stateChip(app) {
    if (app.state !== "running" && app.state !== "stopped" && app.state !== "failed") {
      return null;
    }
    var text = app.state;
    if (app.state === "running" && app.port) {
      text = "running :" + app.port;
    }
    var chip = element("span", "chip " + app.state);
    chip.appendChild(element("span", "pip"));
    chip.appendChild(document.createTextNode(text));
    return chip;
  }

  // A row, not a card. Three columns on a wide page — what it is, what state it is in, what may be
  // done to it — so the list reads down one edge instead of through five equal-weight buttons
  // repeated per app.
  function renderApp(app) {
    var running = app.state === "running";
    var failed = app.state === "failed";
    var known = running || app.state === "stopped" || failed;

    var row = element("div", failed ? "app-row broken" : "app-row");

    var who = element("div", "who");
    who.appendChild(element("div", "name", app.name || app.slug));
    // Where it lives and which template built it, as one meta line: the path is the only thing here
    // a person copies, and the template is the one fact that explains what they will find inside.
    var meta = element("div", "meta", app.slug);
    if (app.template) {
      meta.appendChild(element("span", "arch", " · " + app.template));
    }
    if (app.path) {
      meta.appendChild(document.createTextNode(" · " + app.path));
    }
    who.appendChild(meta);

    // A failed app says why on its own row. That reason is the one fact deciding whether the next
    // press is Start or a look at the log, and it used to arrive only after a press that failed.
    if (failed && app.reason) {
      who.appendChild(element("div", "reason", app.reason));
    }
    row.appendChild(who);

    var chip = stateChip(app);
    if (chip) {
      row.appendChild(chip);
    }

    var actions = element("div", "verbs");
    if (running || !known) {
      var open = element("a", "btn primary small", "Open");
      open.href = "/app/" + encodeURIComponent(app.slug) + "/";
      open.target = "_blank";
      open.rel = "noopener";
      actions.appendChild(open);
    } else {
      // The same word in the same place, so the row does not change shape between states — but a
      // disabled button rather than a link: following one answers `503` with a page whose text says
      // to start the app. Disabled is the shape the rest of the page already uses for a control that
      // is not available, and it is what makes the row say so without being pressed.
      var shut = element("button", "btn off small", "Open");
      shut.type = "button";
      shut.disabled = true;
      shut.title = "not running — start it first";
      actions.appendChild(shut);
    }

    // Each verb names the route it calls, so a failure reports which one failed rather than
    // "something went wrong".
    (known ? VERBS[app.state] : VERBS_UNKNOWN).forEach(function (action) {
      actions.appendChild(
        button(action, "btn quiet small", function () {
          say("Requesting " + action + " for " + app.slug + "…");
          var path = "/api/apps/" + encodeURIComponent(app.slug) + "/" + action;
          return api(path, { method: "POST" }).then(
            function (answer) {
              var state = answer && answer.state ? answer.state : "ok";
              say(app.slug + ": " + action + " answered " + state, "good");
              return refreshApps();
            },
            function (error) {
              throw new Error(app.slug + ": " + (error.message || error));
            }
          );
        })
      );
    });
    // Deleting is deliberately not one of the verbs. Those are all reversible or at least
    // re-runnable — start, stop, build — and this one is neither, so it does not sit in the same
    // row of equal-weight buttons. It is last, it is the only control that asks first, and the
    // question names the app and what goes with it, because that is what the person is agreeing to.
    actions.appendChild(
      button("delete", "btn quiet small danger", function () {
        var yes = window.confirm(
          "Delete " + app.slug + "?\n\n" +
            "This removes the app's whole directory: the database, the files, " +
            "the agent's conversation. There is no undo."
        );
        if (!yes) {
          return;
        }
        say("Deleting " + app.slug + "…");
        var path =
          "/api/apps/" + encodeURIComponent(app.slug) + "/delete?confirm=" +
          encodeURIComponent(app.slug);
        return api(path, { method: "POST" }).then(function (answer) {
          // What went, in the page's own words: a delete that answered "ok" and removed nothing
          // would be indistinguishable from one that worked.
          say(
            app.slug + ": removed " + answer.entries + " entries, " + answer.bytes + " bytes",
            "good"
          );
          return refreshApps();
        });
      })
    );

    row.appendChild(actions);
    return row;
  }

  // The count is stated twice on the page — beside the section's own heading, and in the line of
  // facts at the top — and both are the same number or they are a bug. Written from the listing
  // that was just read, not from the one the server rendered, because a directory can appear
  // between the two.
  function setAppCount(n) {
    appsFact.textContent = n === 1 ? "1 app" : n + " apps";
    appsCount.textContent = String(n);
  }

  function renderApps(listing) {
    appsBox.textContent = "";
    var apps = (listing && listing.apps) || [];
    setAppCount(apps.length);
    if (!apps.length) {
      var empty = element("div", "app-row");
      empty.appendChild(element("p", "note", "No apps yet. Use “+ New app” below."));
      appsBox.appendChild(empty);
    }
    apps.forEach(function (app) {
      appsBox.appendChild(renderApp(app));
    });

    // Directories that are not apps are reported by path and reason: an app that failed to parse
    // must not look like an app that does not exist.
    var skipped = (listing && listing.skipped) || [];
    if (skipped.length) {
      var box = element("div", "app-row broken");
      box.appendChild(element("h3", "bad", "Not usable as apps"));
      skipped.forEach(function (entry) {
        box.appendChild(element("p", "note", entry.path + " — " + entry.reason));
      });
      appsBox.appendChild(box);
    }
  }

  function refreshApps() {
    return api("/api/apps").then(renderApps);
  }

  document.getElementById("create-form").addEventListener("submit", function (event) {
    event.preventDefault();
    var slug = document.getElementById("new-slug").value.trim();
    var name = document.getElementById("new-name").value.trim();
    say("Creating " + slug + "…");
    var path = "/api/apps/" + encodeURIComponent(slug) + "/create?name=" + encodeURIComponent(name);
    api(path, { method: "POST" })
      .then(function (created) {
        say("Created " + created.slug + " in " + created.dir, "good");
        document.getElementById("new-slug").value = "";
        document.getElementById("new-name").value = "";
        return refreshApps();
      })
      .catch(function (error) {
        say("Could not create: " + (error.message || error), "bad");
      });
  });

  // ---- start ---------------------------------------------------------------------------------

  // Health first: it answers without the token, so it is the one call that separates "deepnest is
  // not answering" from "the token was refused".
  api("/api/health")
    .then(refreshEndpoint)
    .catch(function (error) {
      say("Cannot reach deepnest on 127.0.0.1:" + PORT + " — " + (error.message || error), "bad");
    });

  refreshApps().catch(function (error) {
    appsBox.textContent = "";
    appsBox.appendChild(element("p", "bad", "Cannot read the app list: " + (error.message || error)));
  });

  // ---- skill updates -------------------------------------------------------------------------

  // Asked for after the page is already readable, and never rendered into the markup: this is one
  // request per installed skill to somebody else's server, so on a machine with no network it takes
  // until that request fails. A page that waited for it would hide the app list — and stopping a
  // runaway app — behind a question about updates.
  function refreshUpdates() {
    var section = document.getElementById("skills-section");
    if (!section) {
      return;
    }
    api("/api/skills/updates")
      .then(function (report) {
        var published = 0;
        (report.skills || []).forEach(function (skill) {
          var row = skillRow(skill.name);
          if (!row) {
            return;
          }
          if (skill.state === "newer") {
            published += 1;
            sayState(row, "release " + skill.version + " published", "warn");
            addPress(row, "Refresh", "btn small", "Refresh");
          } else if (skill.state === "unknown") {
            published += 1;
            sayState(row, skill.version + " published; no installed version is recorded", "warn");
            addPress(row, "Refresh", "btn small", "Refresh");
          } else if (skill.state === "current") {
            sayState(row, "up to date \u00b7 " + skill.version, "");
          } else if (skill.state === "unchecked") {
            // Said out loud rather than left blank: a missing line and "up to date" would look the
            // same, which is the reading the four-state check exists to prevent.
            sayState(row, "could not check \u2014 " + (skill.detail || "no reason given"), "");
          }
        });
        if (published) {
          countUpdates(published);
        }
      })
      .catch(function () {
        // The check is a courtesy, and a page that reported its failure in red would be shouting
        // about the least important thing on it. The skills themselves are listed above, read from
        // disk with no network at all.
      });
  }

  // A skill's row, looked up by comparing names rather than by building a selector out of one: the
  // name comes from a file on disk, and a name carrying a quote or a bracket would otherwise be a
  // selector that matched another row or threw.
  function skillRow(name) {
    var rows = document.querySelectorAll("[data-skill]");
    for (var i = 0; i < rows.length; i += 1) {
      if (rows[i].getAttribute("data-skill") === name) {
        return rows[i];
      }
    }
    return null;
  }

  function sayState(row, text, kind) {
    var said = row.querySelector(".st");
    if (!said) {
      return;
    }
    said.className = kind ? "st " + kind : "st";
    said.textContent = text;
  }

  function addPress(row, label, className, verb) {
    var acts = row.querySelector(".acts");
    if (!acts || acts.querySelector("button")) {
      return;
    }
    var press = button(label, className, function () {
      return askRefresh(row.getAttribute("data-skill"), row, press, verb);
    });
    acts.appendChild(press);
  }

  // How many updates the check found, appended to the line the server wrote. The server's half is
  // kept as it arrived — read back into `data-base` before the first append — so a second check
  // appends to the same base instead of to its own last answer, and a page whose script never runs
  // still says how many skills are installed.
  function countUpdates(n) {
    var count = document.getElementById("skills-count");
    if (!count) {
      return;
    }
    if (count.getAttribute("data-base") === null) {
      count.setAttribute("data-base", count.textContent);
    }
    count.textContent =
      count.getAttribute("data-base") +
      " \u00b7 " +
      n +
      (n === 1 ? " update published" : " updates published");
  }

  // ---- skill refresh -------------------------------------------------------------------------

  // A refresh runs the package that publishes the skill, so it is one explicit press per skill, and
  // the outcome arrives through the same route: the server starts it and answers at once, because
  // the publisher returns when that program decides to — longer than a browser holds a request.
  var REFRESH_POLL_MS = 500;
  var REFRESH_POLLS = 240;

  function askRefresh(name, row, press, verb) {
    verb = verb || "Refresh";
    press.textContent = verb + "ing " + name + "...";
    return api("/api/skills/refresh", { method: "POST", body: JSON.stringify({ name: name }) })
      .then(function () {
        return awaitRefresh(name, row, REFRESH_POLLS, verb);
      })
      .then(function (installed) {
        // Enabled again either way: a refresh that failed can be asked for again, and one that
        // worked is cheap to repeat.
        press.textContent = verb;
        if (installed) {
          rereadSkills();
        }
      })
      .catch(function (error) {
        press.textContent = verb;
        throw error;
      });
  }

  // Answers whether the file on disk changed, which is the caller's question rather than the
  // row's: the row is told what the outcome was, and the section above it is what says what this
  // machine now has installed.
  function awaitRefresh(name, row, left, verb) {
    // "Refreshed" or "Installed", from the word on the press that was used: a first install
    // reported as a refresh would describe something that never happened.
    var done = (verb || "Refresh").toLowerCase() + "ed";
    return api("/api/skills/refresh").then(function (answer) {
      var refresh = answer && answer.refresh;
      if (refresh && refresh.name === name && refresh.state !== "refreshing") {
        if (refresh.state === "refreshed") {
          reportRefresh(
            row,
            done + (refresh.version ? " to " + refresh.version : ", version still unknown"),
            "note"
          );
          return true;
        }
        reportRefresh(row, "not " + done + ": " + (refresh.detail || "no reason given"), "bad");
        return false;
      }
      if (left <= 0) {
        reportRefresh(row, "still running; reload the page to see how it ended", "note");
        return false;
      }
      return new Promise(function (resolve) {
        setTimeout(function () {
          resolve(awaitRefresh(name, row, left - 1, verb));
        }, REFRESH_POLL_MS);
      });
    });
  }

  // ---- install what the catalog offers -------------------------------------------------------

  // Those rows arrive in the markup, because the catalog is a file the user edits; this draws the
  // one press per entry, and the press opens the conversation below rather than calling an install
  // route. An install that ran here could only run what the catalog already describes in full —
  // `repo`, `install`, `dest` — and the entries that needed anything else were the ones with a
  // name, a description and a disabled button under a sentence saying deepnest could not fetch it.
  // Finding out where something comes from is search, judgement and a few commands: that is the
  // agent's job, so the press is the same press on every row.
  function bindOffers() {
    var rows = document.querySelectorAll("[data-offer]");
    for (var i = 0; i < rows.length; i += 1) {
      bindOffer(rows[i]);
    }
  }

  function bindOffer(row) {
    var name = row.getAttribute("data-offer");
    var acts = row.querySelector(".acts") || row;
    var press = button("Install", "btn small", function () {
      agentTopic.textContent = "installing " + name;
      return agentInstall(name, row);
    });
    acts.appendChild(press);
  }

  // Replaced rather than appended: a second press must not leave the previous answer standing
  // beside the new one.
  function reportRefresh(row, text, kind) {
    var where = row.querySelector(".what") || row;
    var said = where.querySelector(".refresh-outcome");
    if (!said) {
      said = element("span", "");
      where.appendChild(said);
    }
    said.className = kind + " refresh-outcome";
    said.textContent = " " + text;
  }

  // ---- the section after a refresh -----------------------------------------------------------

  // Read the skills section again from the server, rather than patch it here. A refresh changes
  // what that section says: a skill it newly installed moves out of the offer list into the
  // installed one, both counts in the summary change, and the line under its name — "in the
  // catalog, not installed here" — stops being true. Each of those is a render of what is on disk,
  // and this file is not a second place they are written down: it has already been the reader of
  // one section, and a merge of the two would drift the first time the server's half changed.
  //
  // Only the section is replaced, and only its open state is carried over. The rest of the page is
  // none of an install's business — a half-typed app name, a model field, an app row mid-stop —
  // and a reload is exactly what the dialog had to stop doing for that reason.
  function rereadSkills() {
    return fetch("/", { cache: "no-store", mode: "same-origin" })
      .then(function (response) {
        return response.text();
      })
      .then(function (page) {
        var fresh = new DOMParser().parseFromString(page, "text/html");
        var here = document.getElementById("skills-section");
        var there = fresh.getElementById("skills-section");
        if (!here || !there) {
          return;
        }
        var box = document.getElementById("skills-box");
        var freshBox = fresh.getElementById("skills-box");
        if (box && freshBox) {
          freshBox.open = box.open;
        }
        here.replaceWith(there);
        // The presses are the script's half of the section, so the markup that arrived has none:
        // the offers need theirs bound, and the installed rows need their update line asked for.
        bindOffers();
        refreshUpdates();
      })
      .catch(function (error) {
        // The install did happen; only this page's copy of it is behind. Said out loud rather than
        // swallowed, because the row still reads as offered and that is the state that looks broken.
        say("Installed, but this page could not be read back: " + (error.message || error), "bad");
      });
  }

  // ---- the conversation an install press opens ------------------------------------------------

  // deepnest's own agent: it belongs to no app, it may write only under the skills root and the
  // temp directory, and the job it is here for is the one thing a press cannot do — find out where
  // something comes from and install it. An entry the catalog describes in full could be installed
  // by a route; an entry that is a name and a description cannot, and those were the entries with
  // a disabled button and a sentence saying deepnest could not fetch them.
  //
  // The shape is the one every other conversation in deepnest has, because a second shape would be
  // a second thing to learn: the transcript is the canvas, what is written grows in place as it
  // arrives, the field is under it, and the one line under the field says how the turn is going.
  // Nothing that is not the agent's words goes in the transcript except a line this page writes
  // about a turn it could not finish, and that line is tinted so it cannot be read as the agent's.
  var AGENT = "/api/agent";
  var AGENT_CANCEL = "/api/agent/cancel";
  var AGENT_HISTORY = "/api/agent/history";
  var STREAM = "text/event-stream";

  var agentBox = document.getElementById("agent");
  var agentLog = document.getElementById("agent-log");
  var agentForm = document.getElementById("agent-form");
  var agentText = document.getElementById("agent-text");
  var agentSend = document.getElementById("agent-send");
  var agentStop = document.getElementById("agent-stop");
  var agentState = document.getElementById("agent-state");
  var agentTopic = document.getElementById("agent-topic");
  var agentClose = document.getElementById("agent-close");

  // What the DOM does not hold: whether the earlier conversation has been read yet, and whether a
  // turn is running. Both decide whether a press is the first turn, a second one, or a repeat.
  var agentRead = false;
  var agentRunning = false;

  function agentOpen() {
    agentBox.hidden = false;
    if (!agentRead) {
      agentRead = true;
      agentHistory();
    }
    agentText.focus();
  }

  // One line of the transcript, and the node a streamed answer is written into: a turn appends to
  // it as the text arrives rather than replacing the line every second.
  function agentRow(kind, text) {
    var row = element("div", "agent-row " + kind);
    var said = element("div", "said", text || "");
    row.appendChild(said);
    agentLog.appendChild(row);
    agentScroll();
    return said;
  }

  function agentScroll() {
    agentLog.scrollTop = agentLog.scrollHeight;
  }

  // One line, replaced rather than appended: two lines about one turn is a log, and the transcript
  // is the log.
  function agentStateLine(text, kind) {
    agentState.textContent = text || "";
    agentState.className = "note agent-state" + (kind ? " " + kind : "");
  }

  // Seconds since the turn began, as the state line says them. A turn is minutes, not milliseconds,
  // and a reader watching it needs one number that keeps moving.
  function agentTook(from) {
    return Math.max(1, Math.round((Date.now() - from) / 1000)) + "s";
  }

  // A refusal is never a stream: the route answers one before a turn starts. So the reply's own
  // content type is what decides how it is read, and a `412` arriving as JSON is not mistaken for
  // an empty stream.
  function wantsEvents(response) {
    return (response.headers.get("content-type") || "").indexOf(STREAM) !== -1;
  }

  // One event: `event: <kind>` and `data: <json>`, ended by a blank line. The kinds this route
  // writes are `text` for a piece of the answer, then exactly one of `done` or `error` carrying the
  // whole reply. The same reader the app's dialog uses, because it is the same two routes' shape.
  function readEvent(block) {
    var kind = null;
    var data = "";
    block.split("\n").forEach(function (line) {
      if (line.indexOf("event: ") === 0) {
        kind = line.slice(7);
      } else if (line.indexOf("data: ") === 0) {
        data += line.slice(6);
      }
    });
    if (!kind) {
      return null;
    }
    try {
      return { kind: kind, body: JSON.parse(data) };
    } catch (error) {
      // A frame nobody can parse is not worth a line of its own: the turn's own `done`, or the
      // connection ending, is what says how this went.
      return null;
    }
  }

  function readEvents(response, onText) {
    var reader = response.body.getReader();
    var decoder = new TextDecoder();
    var buffered = "";
    var reply = null;

    function take(block) {
      var event = readEvent(block);
      if (event === null) {
        return;
      }
      if (event.kind === "text" && event.body && typeof event.body.text === "string") {
        onText(event.body.text);
      } else if (event.kind === "done" || event.kind === "error") {
        reply = event.body;
      }
    }

    function pump() {
      return reader.read().then(function (step) {
        if (step.done) {
          // A frame the server never finished writing is dropped rather than half-read: half an
          // answer shown as an answer is worse than none, and the missing reply says so.
          return reply;
        }
        // `stream: true` because a chunk may end inside a multi-byte character.
        buffered += decoder.decode(step.value, { stream: true });
        var cut = buffered.indexOf("\n\n");
        while (cut !== -1) {
          take(buffered.slice(0, cut));
          buffered = buffered.slice(cut + 2);
          cut = buffered.indexOf("\n\n");
        }
        return pump();
      });
    }

    return pump();
  }

  // The one request on this page that does not go through `api`: `api` reads the whole body and
  // parses it as JSON, and this answer is events written while the turn runs.
  function agentAsk(text, onText) {
    return fetch(AGENT + "?stream=1", {
      method: "POST",
      headers: {
        Authorization: "Bearer " + TOKEN,
        "Content-Type": "application/json",
        Accept: STREAM
      },
      mode: "same-origin",
      cache: "no-store",
      body: JSON.stringify({ message: text })
    }).then(function (response) {
      if (!response.ok) {
        return response.text().then(function (body) {
          var said = body;
          try {
            var parsed = JSON.parse(body);
            said = (parsed && (parsed.error || parsed.detail)) || body;
          } catch (error) {
            // A body that is not JSON is still the server's sentence about what happened.
          }
          var failure = new Error(said || response.status + " " + response.statusText);
          failure.status = response.status;
          throw failure;
        });
      }
      if (!wantsEvents(response)) {
        return response.json().then(function (body) {
          if (body && typeof body.text === "string" && body.text) {
            onText(body.text);
          }
          return body;
        });
      }
      return readEvents(response, onText);
    });
  }

  // One turn, from the message to the line under the field that says how it ended. The turn is the
  // agent's own: it decides what to search, what to run and when it is done. What this file does is
  // show the answer as it is written, offer the stop, and re-read the skills section afterwards —
  // a skill that landed on disk moves out of the offer list, and that section is the server's to
  // draw, not this file's to patch.
  function agentTurn(text) {
    if (agentRunning) {
      agentStateLine("A turn is already running — stop it or wait for it.", "warn");
      return Promise.resolve();
    }
    agentRunning = true;
    agentSend.disabled = true;
    agentStop.disabled = false;
    agentRow("you", text);
    var where = agentRow("agent", "");

    var began = Date.now();
    var timer = window.setInterval(function () {
      agentStateLine("Working — " + agentTook(began));
    }, 1000);
    agentStateLine("Working…");

    function settle() {
      window.clearInterval(timer);
      agentRunning = false;
      agentSend.disabled = false;
      agentStop.disabled = true;
    }

    return agentAsk(text, function (piece) {
        where.appendChild(document.createTextNode(piece));
        agentScroll();
      })
      .then(function (reply) {
        settle();
        var outcome = (reply && reply.outcome) || "answered";
        if (outcome === "cancelled") {
          agentStateLine("Stopped after " + agentTook(began) + ".", "warn");
        } else if (outcome === "round_limit") {
          agentStateLine("The round limit ended this turn after " + agentTook(began) + ".", "warn");
        } else {
          agentStateLine("Done in " + agentTook(began) + ".", "good");
        }
        return rereadSkills();
      })
      .catch(function (error) {
        settle();
        // An empty answer row is a hole where the answer should be; a refusal gets a line instead,
        // and the line is the page's, so it is drawn in the page's colour rather than the agent's.
        if (!where.textContent) {
          where.parentNode.remove();
        }
        agentPageLine(error);
      });
  }

  // A turn that did not run says so where the answer would have been, and says what to do about
  // it. `412` is the one refusal with a fix on this page: there is no model configured, and the
  // form that configures one is above — opening it is the whole of what the press can do here.
  function agentPageLine(error) {
    var text = String((error && error.message) || error);
    agentRow("page", text);
    if (error && error.status === 412) {
      firstRun.hidden = false;
      agentStateLine("No model yet — fill in the form above, then press Install again.", "warn");
      var base = document.getElementById("base-url");
      if (base) {
        base.focus();
      }
      return;
    }
    agentStateLine("That turn did not run: " + text, "bad");
  }

  // What was already said, so a reloaded page is not a blank conversation. The same file the turn
  // appends to, in the same `{turns: […]}` shape an app's transcript has — one parse in this file,
  // whichever conversation it is drawing.
  function agentHistory() {
    return api(AGENT_HISTORY)
      .then(function (body) {
        var turns = (body && body.turns) || [];
        for (var i = 0; i < turns.length; i += 1) {
          var turn = turns[i];
          if (turn.user) {
            agentRow("you", turn.user);
          }
          var said = turn.said || [];
          for (var j = 0; j < said.length; j += 1) {
            agentRow("agent", said[j].text);
          }
          if (turn.reply) {
            agentRow("agent", turn.reply);
          }
          // The count, not the calls: a turn that ran nine commands produced nine lines of output
          // nobody re-reads, and what a reader wants from an old turn is that it did something.
          if (turn.tools) {
            agentRow("page", "used " + turn.tools + (turn.tools === 1 ? " tool" : " tools"));
          }
        }
        if (turns.length) {
          agentStateLine("Read back " + turns.length + (turns.length === 1 ? " turn" : " turns") +
            " from the conversation on disk.");
        }
      })
      .catch(function (error) {
        // An unread transcript is not a fault to shout about: the next turn still works, and a
        // box that said nothing at all would look like one that had lost the conversation.
        agentStateLine("The earlier conversation could not be read: " + (error.message || error), "warn");
      });
  }

  // The press. It says what it wants in the terms the agent is asked to act on — the name, and the
  // catalog's own line about it — and it does not say *how*: whether that is a clone, a published
  // installer or something found by searching is the judgement the press is buying.
  function agentInstall(name, row) {
    agentOpen();
    var description = row.querySelector(".ds");
    var ask = 'Install the skill "' + name + '" so it is available on this machine.';
    if (description && description.textContent.trim()) {
      ask += " The catalog describes it as: " + description.textContent.trim();
    }
    ask +=
      " If the catalog does not say where it comes from, find out, install it under the skills" +
      " root, and check that it loads.";
    agentText.value = "";
    return agentTurn(ask);
  }

  agentForm.addEventListener("submit", function (event) {
    event.preventDefault();
    var text = agentText.value.trim();
    if (!text) {
      return;
    }
    agentText.value = "";
    agentTopic.textContent = "";
    agentTurn(text);
  });

  agentStop.addEventListener("click", function () {
    agentStop.disabled = true;
    agentStateLine("Asking the turn to stop…");
    // No body: the route takes none, and a page that posted `{}` here is what "pressing stop does
    // not stop" was once made of.
    api(AGENT_CANCEL, { method: "POST" })
      .then(function (answer) {
        agentStateLine((answer && answer.note) || "Asked the turn to stop.", "warn");
      })
      .catch(function (error) {
        agentStateLine("Could not stop the turn: " + (error.message || error), "bad");
      });
  });

  agentClose.addEventListener("click", function () {
    agentBox.hidden = true;
  });

  // The only way to stop deepnest from this page. The build hides itself from the Dock, so the
  // Quit item that would have been the other way is not there, and a browser cannot send the
  // process a signal. It asks first — a stop runs down every app this process started — and it
  // says what happened, because the `202` arrives while the server is still up and a page that
  // simply went quiet would read as a press that did nothing.
  function bindQuit() {
    var button = document.getElementById("quit");
    var note = document.getElementById("quit-note");
    if (!button) {
      return;
    }
    button.addEventListener("click", function () {
      if (button.disabled) {
        return;
      }
      if (!window.confirm("Stop deepnest? Every app it started stops with it.")) {
        return;
      }
      button.disabled = true;
      note.textContent = "Stopping…";
      api(QUIT, { method: "POST" })
        .then(function () {
          note.textContent = "Stopped. This page stops answering; the tab can be closed.";
        })
        .catch(function (error) {
          // The stop did not happen, so the press stays available: a disabled button and a server
          // that is still running is the state where nothing on this page can be done at all.
          button.disabled = false;
          note.textContent = "Could not stop deepnest: " + (error.message || error);
        });
    });
  }

  bindQuit();
  bindOffers();
  refreshUpdates();
})();
