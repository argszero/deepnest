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
  var appsTally = document.getElementById("apps-tally");
  var sheet = document.querySelector("main.sheet");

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
    modelFact.className = "fact" + (configured ? "" : " unset");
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

  // Which objects are open. Outlives one render, because every verb press re-reads the list and a
  // list that collapsed the object being read would undo the press that opened it.
  var openApps = {};

  // The chip, or nothing at all.
  //
  // Null means the listing could not reach a supervisor, and that is deliberately *not* drawn as
  // "stopped": a chip is a claim, and the wrong claim here sends someone to start an app that may
  // be answering requests already.
  function stateBadge(app) {
    if (app.state !== "running" && app.state !== "stopped" && app.state !== "failed") {
      return null;
    }
    var badge = element("span", "badge " + app.state);
    badge.appendChild(element("span", "pip"));
    var text = app.state;
    if (app.state === "running" && app.port) {
      text = "running :" + app.port;
    }
    badge.appendChild(document.createTextNode(text));
    return badge;
  }

  // The one press the collapsed line carries, decided by the state and nothing else. Starting is
  // the only thing a stopped app can do and opening is the only thing a running one is for, so the
  // line never offers a press whose only possible outcome is a refusal.
  function appPrimary(app) {
    if (app.state !== "stopped" && app.state !== "failed") {
      // Running, or a state no supervisor answered: the app may be answering on its own port, and
      // the door is the honest press. Following it when nothing is behind it answers `503` with a
      // page that says to start the app — which is the same next step this line would have offered.
      var open = element("a", "btn primary small", "Open");
      open.href = "/app/" + encodeURIComponent(app.slug) + "/";
      open.target = "_blank";
      open.rel = "noopener";
      return open;
    }
    return button("Start", "btn primary small", function () {
      return appVerb(app.slug, "start");
    });
  }

  // Each verb names the route it calls, so a failure reports which one failed rather than
  // "something went wrong".
  function appVerb(slug, action) {
    say("Requesting " + action + " for " + slug + "…");
    var path = "/api/apps/" + encodeURIComponent(slug) + "/" + action;
    return api(path, { method: "POST" }).then(
      function (answer) {
        var state = answer && answer.state ? answer.state : "ok";
        say(slug + ": " + action + " answered " + state, "good");
        return refreshApps();
      },
      function (error) {
        throw new Error(slug + ": " + (error.message || error));
      }
    );
  }

  // A row, not a card. Three columns on a wide page — what it is, what state it is in, what may be
  // done to it — so the list reads down one edge instead of through five equal-weight buttons
  // repeated per app.
  // An app is an object. Collapsed it is one line — what it is, what state it is in, and the one
  // press that state allows. Expanded in place it is what the app is made of: the agents its
  // manifest declares, what it last said, what may be done to it, and the conversation about it.
  //
  // This replaced a row that carried four equal-weight buttons for every app. Every app offered
  // everything, so the list was a wall of controls and nothing on it said what any app was for.
  function renderApp(app) {
    var failed = app.state === "failed";
    var art = element("article", failed ? "app broken" : "app");
    art.setAttribute("data-slug", app.slug);

    var line = element("div", "app-line");
    var toggle = element("button", "app-toggle");
    toggle.type = "button";
    toggle.appendChild(element("span", "caret", "▸"));
    toggle.appendChild(element("span", "app-name", app.name || app.slug));
    var badge = stateBadge(app);
    line.appendChild(toggle);
    // Its own cell rather than the last thing inside the name's flex: a path long enough to take
    // the line's width used to squeeze the name and the badge to nothing, and the badge then drew
    // under the row that followed.
    if (badge) {
      line.appendChild(badge);
    }

    // One slot on the line and two things that can be in it: where it lives and what built it, or
    // why it failed. A reader looking at a broken app wants the reason beside the name, and making
    // them open the object to find it is the press that told them nothing.
    if (failed && app.reason) {
      line.appendChild(element("div", "app-what bad", app.reason));
    } else {
      var what = app.slug;
      if (app.template) {
        what += " · template " + app.template;
      }
      if (app.path) {
        what += " · " + app.path;
      }
      var whatLine = element("div", "app-what", what);
      // The line is cut to fit; the attribute is what a pointer reads when it wants the rest.
      if (app.path) {
        whatLine.title = what;
      }
      line.appendChild(whatLine);
    }
    line.appendChild(appPrimary(app));
    art.appendChild(line);

    var body = element("div", "app-body");

    // Who works in it. The manifest declares its agents, so this is the app's own statement about
    // the work it needs — the reason there is an app here rather than a script.
    var agents = element("section", "app-sec");
    agents.appendChild(element("h3", "", "Agents"));
    if (app.agents && app.agents.length) {
      var list = element("ul", "agent-list");
      app.agents.forEach(function (agent) {
        var item = element("li");
        item.appendChild(element("span", "an", agent.name));
        item.appendChild(element("span", "ad", agent.duty || ""));
        list.appendChild(item);
      });
      agents.appendChild(list);
      // Where each of them said it works, when that is not somewhere that exists. The turn refuses
      // such a turn with a 409, so this is the same fact arriving while the person who wrote the
      // manifest is still looking at the page — the reason a declared skill directory that is not
      // there is drawn here too rather than only at failure time.
      app.agents.forEach(function (agent) {
        var where = agent.workdir;
        if (!where || where.is_directory) {
          return;
        }
        agents.appendChild(
          element(
            "p",
            "note bad",
            agent.name +
              " works in " +
              (where.path || where.declared) +
              ", which is not a directory. Create it, or fix `workdir` in the app's deepnest.toml."
          )
        );
      });
    } else {
      agents.appendChild(element("p", "note", "None declared in its manifest."));
    }
    body.appendChild(agents);

    // What it carries for its own agent, and what it wrote that the loader would not take. The
    // second list is why the section exists: a refused skill is one the agent silently does not
    // get, so "my app's skill does nothing" has to be answerable on the page where the app is. The
    // user's skills are not here — they are the page's own Skills section, and a copy inside every
    // app would read as one skill per app.
    var own = app.skills;
    var skills = element("section", "app-sec");
    skills.appendChild(element("h3", "", "Its skills"));
    if (own === null) {
      skills.appendChild(element("p", "note", "Cannot say: this process has no deepnest home."));
    } else if (own) {
      // The directories its agents name in the manifest, read after `.agent/skills/`. They belong
      // on this object because they are the other place this app's skills come from — and because
      // the turn that builds the app never reads them, so nothing else on this page would show the
      // agent's own directory at all.
      var declared = own.declared || [];
      function skillItem(skill) {
        var item = element("li");
        item.appendChild(element("span", "an", skill.name));
        item.appendChild(element("span", "ad", skill.description || ""));
        return item;
      }
      function skillList(of) {
        var ul = element("ul", "agent-list");
        of.forEach(function (skill) {
          ul.appendChild(skillItem(skill));
        });
        return ul;
      }
      if (own.loaded && own.loaded.length) {
        skills.appendChild(skillList(own.loaded));
      } else {
        // Where it looked, because the next thing the reader does is put a skill there. Once an
        // agent names a directory of its own, "it uses the user's" is not true, so it is not said.
        skills.appendChild(
          element(
            "p",
            "note",
            "None of its own in " +
              (own.root || "its skills directory") +
              (declared.length ? "." : " — it uses the user's.")
          )
        );
      }
      // Refusals sit beside the loaded ones rather than in place of them: the others still load,
      // and an empty list next to a full one is "your skill has a typo", not "no skills yet".
      (own.skipped || []).forEach(function (entry) {
        skills.appendChild(element("p", "note bad", entry.path + " — " + entry.reason));
      });
      declared.forEach(function (extra) {
        var who = (extra.agents || []).join(", ");
        skills.appendChild(
          element(
            "p",
            "note",
            (who ? who + " also reads " : "Also read: ") + (extra.path || extra.declared)
          )
        );
        if (extra.loaded && extra.loaded.length) {
          skills.appendChild(skillList(extra.loaded));
        }
        (extra.skipped || []).forEach(function (entry) {
          skills.appendChild(element("p", "note bad", entry.path + " — " + entry.reason));
        });
      });
    }
    body.appendChild(skills);

    // What it last said. `null` is an app that has never run — a different fact from a log that
    // exists and is empty, and the page says which of the two it has.
    var last = element("section", "app-sec");
    last.appendChild(element("h3", "", "Last run"));
    if (typeof app.log === "string" && app.log) {
      last.appendChild(element("pre", "log", app.log));
    } else if (app.log === null) {
      last.appendChild(element("p", "note", "Never started, so there is no log."));
    } else {
      last.appendChild(element("p", "note", "The log could not be read."));
    }
    body.appendChild(last);

    // Everything that used to be a button on the row, inside the object and under the name it acts
    // on. The conversation is the last thing in it, because it is where a reader ends up.
    var slot = element("div", "talk-slot");
    slot.setAttribute("data-talk-host", app.slug);

    var controls = element("div", "app-controls");
    controls.appendChild(
      button("Ask the agent", "btn quiet small", function () {
        openApps[app.slug] = true;
        body.hidden = false;
        art.setAttribute("data-open", "yes");
        toggle.setAttribute("aria-expanded", "true");
        talkMount(slot, app.slug, "about " + app.slug);
        return Promise.resolve();
      })
    );
    // A restart is a stop then a start, so it is offered beside the stop it repeats; a build is what
    // makes a stopped app startable, so it sits with the ones that are not running.
    (app.state === "running" ? ["stop", "restart"] : ["build"]).forEach(function (action) {
      controls.appendChild(
        button(action, "btn quiet small", function () {
          return appVerb(app.slug, action);
        })
      );
    });
    // Deleting is not one of the verbs: those are re-runnable and this one is not. It is last, it is
    // the only control that asks first, and the question names what goes with it.
    controls.appendChild(
      button("delete", "btn quiet small danger", function () {
        var yes = window.confirm(
          "Delete " + app.slug + "?\n\n" +
            "This removes the app's whole directory: the database, the files, " +
            "the agent's conversation. There is no undo."
        );
        if (!yes) {
          return Promise.resolve();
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
          delete openApps[app.slug];
          return refreshApps();
        });
      })
    );
    body.appendChild(controls);
    body.appendChild(slot);
    art.appendChild(body);

    // A verb press re-reads the list, and a list that collapsed every object would undo the press
    // the reader made to look at one. What was open stays open.
    body.hidden = !openApps[app.slug];
    art.setAttribute("data-open", openApps[app.slug] ? "yes" : "no");
    toggle.setAttribute("aria-expanded", openApps[app.slug] ? "true" : "false");

    toggle.addEventListener("click", function () {
      var opening = body.hidden;
      body.hidden = !opening;
      art.setAttribute("data-open", opening ? "yes" : "no");
      toggle.setAttribute("aria-expanded", opening ? "true" : "false");
      openApps[app.slug] = opening;
      if (opening) {
        remountTalk();
      } else if (talkTopicName === app.slug) {
        // The object closed around the conversation. The box goes back to the page rather than
        // being destroyed with the row, so reopening finds the transcript still there.
        talkPark();
      }
    });

    return art;
  }

  // The count is stated twice on the page — beside the section's own heading, and in the line of
  // facts at the top — and both are the same number or they are a bug. Written from the listing
  // that was just read, not from the one the server rendered, because a directory can appear
  // between the two.
  function setAppCount(n, apps) {
    appsFact.textContent = n === 1 ? "1 app" : n + " apps";
    appsCount.textContent = String(n);

    // The band's fourth fact, and the only one that is a tally rather than a list: how many of them
    // are up and how many are broken. One failure among nine apps is the number a reader must not
    // have to go looking for, so the tally turns the page's bad colour when there is one.
    var running = 0;
    var failed = 0;
    (apps || []).forEach(function (app) {
      if (app.state === "running") {
        running += 1;
      } else if (app.state === "failed") {
        failed += 1;
      }
    });
    var parts = [];
    if (running) {
      parts.push(running + " running");
    }
    if (failed) {
      parts.push(failed + " failed");
    }
    appsTally.textContent = parts.length ? " · " + parts.join(" · ") : "";
    appsTally.className = "fact" + (failed ? " bad" : "");
  }

  function renderApps(listing) {
    appsBox.textContent = "";
    var apps = (listing && listing.apps) || [];
    setAppCount(apps.length, apps);
    if (!apps.length) {
      appsBox.appendChild(element("p", "note", "No apps yet. Use “+ New app” below."));
    }
    apps.forEach(function (app) {
      appsBox.appendChild(renderApp(app));
    });

    // Directories that are not apps are reported by path and reason: an app that failed to parse
    // must not look like an app that does not exist.
    var skipped = (listing && listing.skipped) || [];
    if (skipped.length) {
      var box = element("div", "app broken");
      box.appendChild(element("h3", "bad", "Not usable as apps"));
      skipped.forEach(function (entry) {
        box.appendChild(element("p", "note", entry.path + " — " + entry.reason));
      });
      appsBox.appendChild(box);
    }

    // The list was rebuilt, so the conversation that lived inside it is put back where it was.
    remountTalk();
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
      // Under the row that was pressed, and in the skills conversation: an install lands in the
      // skills root, so its transcript belongs with the skills rather than with any app.
      talkMountAfter(row, "skills", "installing " + name);
      return talkInstall(name, row);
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

  var talkBox = document.getElementById("talk");
  var talkLog = document.getElementById("talk-log");
  var talkForm = document.getElementById("talk-form");
  var talkText = document.getElementById("talk-text");
  var talkSend = document.getElementById("talk-send");
  var talkStop = document.getElementById("talk-stop");
  var talkState = document.getElementById("talk-state");
  var talkTopic = document.getElementById("talk-topic");
  var talkClose = document.getElementById("talk-close");

  // What the DOM does not hold: which conversation is open, where its box is mounted, and whether a
  // turn is running. The topic is this page's word for "which conversation" — an app's slug for the
  // object that opened it, `skills` for the skills zone — and each has its own transcript on disk.
  var talkTopicName = null;
  var agentRunning = false;
  var talkRead = false;

  // The query that names the topic, or nothing when the page's own conversation is meant. Spelled
  // once, because three routes read it: a topic that reached the turn but not the history would
  // file an answer under one conversation and read it back from another.
  function talkQuery() {
    return talkTopicName ? "?topic=" + encodeURIComponent(talkTopicName) : "";
  }

  // Put the box at a host and say what it is about. Switching topics empties the transcript: two
  // conversations on one screen would be one screen telling two stories.
  function talkMount(host, topic, what) {
    (host || sheet).appendChild(talkBox);
    talkBox.hidden = false;
    if (topic !== talkTopicName) {
      talkTopicName = topic;
      talkRead = false;
      talkLog.textContent = "";
      talkStateLine("");
    }
    talkTopic.textContent = what || "";
    if (!talkRead && !agentRunning) {
      talkRead = true;
      talkHistory();
    }
    talkText.focus();
  }

  // The conversation opens where the press was, not at the bottom of the page: a box that appears
  // eight rows away from the row that opened it is a box the reader has to go looking for.
  function talkMountAfter(row, topic, what) {
    var slot = row.nextElementSibling;
    if (!slot || !slot.classList.contains("talk-slot")) {
      slot = element("div", "talk-slot");
      row.parentNode.insertBefore(slot, row.nextElementSibling);
    }
    slot.setAttribute("data-talk-host", topic);
    talkMount(slot, topic, what);
  }

  // The box back on the page itself, when the object it was inside closed around it. Hiding it
  // would lose the place; destroying it would lose a turn that is still running.
  function talkPark() {
    talkBox.hidden = false;
    sheet.appendChild(talkBox);
  }

  // After any re-render the box is put back where its topic lives: the app list is rebuilt wholesale
  // on every verb press, and a conversation inside a rebuilt list goes with it.
  function remountTalk() {
    if (!talkTopicName) {
      return;
    }
    var host = document.querySelector('[data-talk-host="' + talkTopicName + '"]');
    if (!host && talkTopicName === "skills") {
      var section = document.getElementById("skills-section");
      if (section) {
        host = element("div", "talk-slot");
        host.setAttribute("data-talk-host", "skills");
        section.appendChild(host);
      }
    }
    if (host) {
      host.appendChild(talkBox);
      talkBox.hidden = false;
    } else {
      talkPark();
    }
  }

  // One line of the transcript, and the node a streamed answer is written into: a turn appends to
  // it as the text arrives rather than replacing the line every second.
  function talkRow(kind, text) {
    var row = element("div", "talk-row " + kind);
    var said = element("div", "said", text || "");
    row.appendChild(said);
    talkLog.appendChild(row);
    talkScroll();
    return said;
  }

  function talkScroll() {
    talkLog.scrollTop = talkLog.scrollHeight;
  }

  // One line, replaced rather than appended: two lines about one turn is a log, and the transcript
  // is the log.
  function talkStateLine(text, kind) {
    talkState.textContent = text || "";
    talkState.className = "note talk-state" + (kind ? " " + kind : "");
  }

  // Seconds since the turn began, as the state line says them. A turn is minutes, not milliseconds,
  // and a reader watching it needs one number that keeps moving.
  function talkTook(from) {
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
  function talkAsk(text, onText) {
    // `?stream=1` and the topic, in that order: the route reads the topic from the query and the
    // stream flag from the header it sends back.
    return fetch(AGENT + "?stream=1" + (talkTopicName ? "&topic=" + encodeURIComponent(talkTopicName) : ""), {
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
  function talkTurn(text) {
    if (agentRunning) {
      talkStateLine("A turn is already running — stop it or wait for it.", "warn");
      return Promise.resolve();
    }
    agentRunning = true;
    talkSend.disabled = true;
    talkStop.disabled = false;
    talkRow("me", text);
    var where = talkRow("ai", "");

    var began = Date.now();
    var timer = window.setInterval(function () {
      talkStateLine("Working — " + talkTook(began));
    }, 1000);
    talkStateLine("Working…");

    function settle() {
      window.clearInterval(timer);
      agentRunning = false;
      talkSend.disabled = false;
      talkStop.disabled = true;
    }

    return talkAsk(text, function (piece) {
        where.appendChild(document.createTextNode(piece));
        talkScroll();
      })
      .then(function (reply) {
        settle();
        var outcome = (reply && reply.outcome) || "answered";
        if (outcome === "cancelled") {
          talkStateLine("Stopped after " + talkTook(began) + ".", "warn");
        } else if (outcome === "round_limit") {
          talkStateLine("The round limit ended this turn after " + talkTook(began) + ".", "warn");
        } else {
          talkStateLine("Done in " + talkTook(began) + ".", "good");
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
        talkPageLine(error);
      });
  }

  // A turn that did not run says so where the answer would have been, and says what to do about
  // it. `412` is the one refusal with a fix on this page: there is no model configured, and the
  // form that configures one is above — opening it is the whole of what the press can do here.
  function talkPageLine(error) {
    var text = String((error && error.message) || error);
    talkRow("page", text);
    if (error && error.status === 412) {
      firstRun.hidden = false;
      talkStateLine("No model yet — fill in the form above, then press Install again.", "warn");
      var base = document.getElementById("base-url");
      if (base) {
        base.focus();
      }
      return;
    }
    talkStateLine("That turn did not run: " + text, "bad");
  }

  // What was already said, so a reloaded page is not a blank conversation. The same file the turn
  // appends to, in the same `{turns: […]}` shape an app's transcript has — one parse in this file,
  // whichever conversation it is drawing.
  function talkLedger() {
    return api(AGENT_HISTORY + talkQuery())
      .then(function (body) {
        var turns = (body && body.turns) || [];
        for (var i = 0; i < turns.length; i += 1) {
          var turn = turns[i];
          if (turn.user) {
            talkRow("me", turn.user);
          }
          var said = turn.said || [];
          for (var j = 0; j < said.length; j += 1) {
            talkRow("ai", said[j].text);
          }
          if (turn.reply) {
            talkRow("ai", turn.reply);
          }
          // The count, not the calls: a turn that ran nine commands produced nine lines of output
          // nobody re-reads, and what a reader wants from an old turn is that it did something.
          if (turn.tools) {
            talkRow("page", "used " + turn.tools + (turn.tools === 1 ? " tool" : " tools"));
          }
        }
        if (turns.length) {
          talkStateLine("Read back " + turns.length + (turns.length === 1 ? " turn" : " turns") +
            " from the conversation on disk.");
        }
      })
      .catch(function (error) {
        // An unread transcript is not a fault to shout about: the next turn still works, and a
        // box that said nothing at all would look like one that had lost the conversation.
        talkStateLine("The earlier conversation could not be read: " + (error.message || error), "warn");
      });
  }

  // The press. It says what it wants in the terms the agent is asked to act on — the name, and the
  // catalog's own line about it — and it does not say *how*: whether that is a clone, a published
  // installer or something found by searching is the judgement the press is buying.
  function talkInstall(name, row) {
    talkOpen();
    var description = row.querySelector(".ds");
    var ask = 'Install the skill "' + name + '" so it is available on this machine.';
    if (description && description.textContent.trim()) {
      ask += " The catalog describes it as: " + description.textContent.trim();
    }
    ask +=
      " If the catalog does not say where it comes from, find out, install it under the skills" +
      " root, and check that it loads.";
    talkText.value = "";
    return talkTurn(ask);
  }

  talkForm.addEventListener("submit", function (event) {
    event.preventDefault();
    var text = talkText.value.trim();
    if (!text) {
      return;
    }
    talkText.value = "";
    talkTopic.textContent = "";
    talkTurn(text);
  });

  talkStop.addEventListener("click", function () {
    talkStop.disabled = true;
    talkStateLine("Asking the turn to stop…");
    // No body: the route takes none, and a page that posted `{}` here is what "pressing stop does
    // not stop" was once made of.
    api(AGENT_CANCEL, { method: "POST" })
      .then(function (answer) {
        talkStateLine((answer && answer.note) || "Asked the turn to stop.", "warn");
      })
      .catch(function (error) {
        talkStateLine("Could not stop the turn: " + (error.message || error), "bad");
      });
  });

  talkClose.addEventListener("click", function () {
    talkBox.hidden = true;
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
