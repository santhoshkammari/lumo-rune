//! The browser's agent side: one blocking call per tool command over a live `BrowserHost`.
//!
//! Every command drives the host's poll loop itself until the engine answers, so the same code
//! serves the window (from `poll`) and the headless CLI. Deadlines keep a hung page from
//! holding the frame thread forever.

use std::thread::sleep;
use std::time::{Duration, Instant};

use browser_pane::{BrowserHost, EngineStatus};
use serde_json::{json, Value};

/// The first page of a run waits for the engine's download: a local archive still unpacks and
/// verifies, which takes longer than a start.
const INSTALL_TIMEOUT: Duration = Duration::from_secs(300);
/// How long a missing engine may stay missing before it is a build problem, not a download.
const MISSING_GRACE: Duration = Duration::from_secs(10);
/// A build with nothing to download stays missing, and says how to install it.
const MISSING_ENGINE: &str = concat!(
    "the browser engine is not installed and cannot be downloaded here; ",
    "run scripts/install.sh once",
);
// Agent commands run on the frame thread, so a slow page must not hold the UI past the
// OS's "not responding" threshold. A page that never settles (bot checks, stuck loads) is
// read as-is when the timeout hits instead of freezing the app.
const LOAD_TIMEOUT: Duration = Duration::from_secs(3);
const CDP_TIMEOUT: Duration = Duration::from_secs(4);
const CONTEXT_TIMEOUT: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(10);
const SETTLE: Duration = Duration::from_millis(250);
const MAX_SNAPSHOT_CHARS: usize = 20_000;
/// Brings an element into view before its box is measured, so the page scrolls it to the middle.
const SCROLL_INTO_VIEW: &str = concat!(
    "function(){ this.scrollIntoView({block:'center',inline:'center'}); }",
);

/// The commands a caller can name, for a wrong one's message.
const COMMANDS: &str = concat!(
    "status, tabs, open, navigate, back, forward, reload, stop, close, read, click, type, ",
    "key, screenshot, act, cookies, import",
);

/// Runs one tool command. `cmd` names it, `args` is the tool input.
pub fn run(host: &mut BrowserHost, cmd: &str, args: &Value) -> Result<Value, String> {
    match cmd {
        "status" => Ok(status(host)),
        "tabs" => {
            host.poll();
            Ok(json!({ "tabs": tab_list(host), "current": host.focused_tab_id() }))
        }

        "open" => open(host, args),
        "navigate" => navigate(host, args),
        "back" => history(host, args, true),
        "forward" => history(host, args, false),
        "reload" => reload(host, args),
        "stop" => stop(host, args),
        "close" => close(host, args),

        "read" => read(host, args),
        "click" => click(host, args),
        "type" => type_text(host, args),
        "key" => key(host, args),
        "screenshot" => screenshot(host, args),
        "act" => act(host, args),

        "cookies" => {
            host.poll();
            Ok(json!({ "engine": format!("{:?}", host.status()), "sources": super::cookies::listed() }))
        }
        "import" => {
            let only = match (args["source"].as_str(), args["profile"].as_str()) {
                (Some(source), Some(profile)) => Some((source.to_string(), profile.to_string())),
                _ => None,
            };
            super::cookies::import(host, only)
        }

        other => Err(format!("unknown browser command {other}; commands: {COMMANDS}")),
    }
}

fn status(host: &mut BrowserHost) -> Value {
    host.poll();
    json!({
        "engine": format!("{:?}", host.status()),
        "tabs": tab_list(host),
        "current": host.focused_tab_id(),
    })
}

fn tab_list(host: &BrowserHost) -> Vec<Value> {
    host.tabs()
        .iter()
        .map(|t| {
            json!({
                "tab": t.id,
                "url": t.url,
                "title": t.title,
                "loading": t.loading,
                "can_go_back": t.can_go_back,
                "can_go_forward": t.can_go_forward,
            })
        })
        .collect()
}

fn open(host: &mut BrowserHost, args: &Value) -> Result<Value, String> {
    let url = text_arg(args, "url").ok_or("url is required")?;
    let reuse = args["new_tab"].as_bool() == Some(false);
    let tab = match (reuse, host.focused_tab_id()) {
        (true, Some(id)) => {
            host.navigate(id, &url);
            id
        }
        _ => host.open_tab(&url),
    };
    host.focus_tab(tab);
    wait_loaded(host, tab)?;
    Ok(page_report(host, tab))
}

fn navigate(host: &mut BrowserHost, args: &Value) -> Result<Value, String> {
    let url = text_arg(args, "url").ok_or("url is required")?;
    let tab = current_tab(host, args)?;
    host.navigate(tab, &url);
    wait_loaded(host, tab)?;
    Ok(page_report(host, tab))
}

fn history(host: &mut BrowserHost, args: &Value, back: bool) -> Result<Value, String> {
    let tab = current_tab(host, args)?;
    if back {
        host.back(tab);
    } else {
        host.forward(tab);
    }
    wait_loaded(host, tab)?;
    Ok(page_report(host, tab))
}

fn reload(host: &mut BrowserHost, args: &Value) -> Result<Value, String> {
    let tab = current_tab(host, args)?;
    host.reload(tab);
    wait_loaded(host, tab)?;
    Ok(page_report(host, tab))
}

fn stop(host: &mut BrowserHost, args: &Value) -> Result<Value, String> {
    let tab = current_tab(host, args)?;
    host.stop(tab);
    Ok(json!({ "stopped": tab }))
}

fn close(host: &mut BrowserHost, args: &Value) -> Result<Value, String> {
    let tab = current_tab(host, args)?;
    host.close_tab(tab);
    Ok(json!({ "closed": tab, "tabs": tab_list(host) }))
}

fn page_report(host: &BrowserHost, tab: u64) -> Value {
    match host.tab(tab) {
        Some(t) => json!({
            "tab": t.id,
            "url": t.url,
            "title": t.title,
            "loading": t.loading,
            "error": t.load_error,
        }),
        None => json!({ "tab": tab, "closed": true }),
    }
}

fn current_tab(host: &mut BrowserHost, args: &Value) -> Result<u64, String> {
    if let Some(id) = args["tab"].as_u64() {
        return Ok(id);
    }
    if let Some(id) = host.focused_tab_id() {
        return Ok(id);
    }
    if host.tabs().is_empty() {
        return Ok(host.open_tab("about:blank"));
    }
    let id = host.tabs()[0].id;
    host.focus_tab(id);
    Ok(id)
}

/// The tab a page command works on, loaded: a `url` navigates it, and either way the engine is
/// up and the page has settled before the command's CDP calls run.
fn tab_for(host: &mut BrowserHost, args: &Value) -> Result<(u64, Value), String> {
    let url = text_arg(args, "url");
    if let Some(url) = &url
        && args["tab"].as_u64().is_none()
        && host.tabs().is_empty()
    {
        let tab = host.open_tab(url);
        host.focus_tab(tab);
        wait_loaded(host, tab)?;
        return Ok((tab, page_report(host, tab)));
    }
    let tab = current_tab(host, args)?;
    if let Some(url) = url {
        host.navigate(tab, &url);
        wait_loaded(host, tab)?;
    } else {
        wait_engine(host)?;
        wait_quiet(host, tab);
    }
    Ok((tab, page_report(host, tab)))
}

/// Several commands in one page session: a fresh process per command would lose the page between
/// typing a field and clicking submit, so the whole flow runs over the same live tab.
fn act(host: &mut BrowserHost, args: &Value) -> Result<Value, String> {
    // The top-level `url` opens the page the steps work on; each step may open its own.
    if text_arg(args, "url").is_some() && args["tab"].as_u64().is_none() {
        tab_for(host, args)?;
    }
    let steps = args["steps"].as_array().ok_or("act needs a steps list")?;
    let mut done = Vec::with_capacity(steps.len());
    for (index, step) in steps.iter().enumerate() {
        let cmd = step["cmd"].as_str().ok_or_else(|| format!("step {} has no cmd", index + 1))?;
        let result = run(host, cmd, step).map_err(|e| format!("step {} ({cmd}): {e}", index + 1))?;
        done.push(json!({ "cmd": cmd, "result": result }));
    }
    let page = host.focused_tab_id().map(|id| page_report(host, id));
    Ok(json!({ "steps": done, "page": page }))
}

fn text_arg(args: &Value, key: &str) -> Option<String> {
    let text = args[key].as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    Some(text.to_string())
}

pub(super) fn wait_engine(host: &mut BrowserHost) -> Result<(), String> {
    let start = Instant::now();
    let mut missing: Option<Instant> = None;
    loop {
        host.poll();
        let status = host.status();
        // The wait starts the download a page would: only a build with nothing to download
        // stays missing.
        if status == EngineStatus::NotInstalled {
            if missing.is_none() {
                host.start_install();
            }
            if missing.get_or_insert_with(Instant::now).elapsed() > MISSING_GRACE {
                return Err(MISSING_ENGINE.into());
            }
        }
        match &status {
            EngineStatus::Ready => return Ok(()),
            EngineStatus::Unsupported => {
                return Err("this build has no browser engine for this platform".into());
            }
            EngineStatus::Failed(why) => {
                let text = if status.is_not_published() {
                    "this build has nothing to download the browser engine from".to_string()
                } else {
                    format!("browser engine failed: {why:?}")
                };
                return Err(text);
            }
            // Downloading, verifying, installed, connecting: the install is under way.
            _ => missing = None,
        }
        if start.elapsed() > INSTALL_TIMEOUT {
            return Err(format!("browser engine did not start: {:?}", host.status()));
        }
        sleep(POLL);
    }
}

fn wait_loaded(host: &mut BrowserHost, tab: u64) -> Result<(), String> {
    wait_engine(host)?;
    let start = Instant::now();
    let mut quiet: Option<Instant> = None;
    loop {
        host.poll();
        let Some(t) = host.tab(tab) else {
            return Err(format!("browser tab {tab} was closed"));
        };
        if let Some(why) = &t.load_error {
            return Err(format!("page failed to load: {why}"));
        }
        if t.loading {
            quiet = None;
        } else if quiet.get_or_insert_with(Instant::now).elapsed() > SETTLE {
            break;
        }
        if start.elapsed() > LOAD_TIMEOUT {
            break;
        }
        sleep(POLL);
    }
    host.poll();
    Ok(())
}

/// Waits for a page that is already open to stop loading, without failing on a blank tab.
fn wait_quiet(host: &mut BrowserHost, tab: u64) {
    let start = Instant::now();
    while start.elapsed() < SETTLE && host.tab(tab).is_some_and(|t| t.loading) {
        host.poll();
        sleep(POLL);
    }
}

/// The page's main frame and main-world execution context. The engine refuses typed CDP calls
/// that do not name contexts it verified itself, so every page command pins them first.
struct Page {
    tab: u64,
    frame: Option<String>,
    context: Option<i64>,
}

/// Pins a page's main frame and execution context. Re-run after every navigation: a new document
/// gets a new context and the old one stops answering.
fn attach(host: &mut BrowserHost, tab: u64) -> Result<Page, String> {
    host.set_visible_tabs(&[tab]);
    host.set_agent_driven(tab, true);
    wait_engine_stable(host)?;
    // Contexts from earlier commands in this process are dead weight: forget them first.
    let _ = host.drain_cdp_events().count();
    call(host, tab, "Page.enable", json!({}))?;
    call(host, tab, "Runtime.enable", json!({}))?;
    let tree = call(host, tab, "Page.getFrameTree", json!({}))?;
    let expected = host.tab(tab).map(|t| t.url.clone()).unwrap_or_default();
    let mut page = Page {
        tab,
        frame: tree["frameTree"]["frame"]["id"].as_str().map(str::to_string),
        context: None,
    };
    let start = Instant::now();
    let mut asked_again = false;
    while start.elapsed() < CONTEXT_TIMEOUT {
        host.poll();
        for context in main_contexts(host, page.frame.as_deref()).into_iter().rev() {
            // Enabling Runtime replays every context of the frame, including a document that has
            // just been replaced: only the one that reports this page's address is the live one.
            if page_at(host, tab, context, &expected) {
                page.context = Some(context);
                return Ok(page);
            }
        }
        if !asked_again && start.elapsed() > Duration::from_millis(700) {
            asked_again = true;
            host.send_typed_cdp(tab, "Runtime.enable", json!({}), None)?;
        }
        sleep(POLL);
    }
    Err(format!(
        "the page never produced a main-world execution context (tab shows {expected:?})"
    ))
}

/// The main-world context ids of `frame` that arrived since the last drain, oldest first.
fn main_contexts(host: &mut BrowserHost, frame: Option<&str>) -> Vec<i64> {
    let events: Vec<_> = host.drain_cdp_events().collect();
    let mut found = Vec::new();
    for event in events {
        if event.method != "Runtime.executionContextCreated" {
            continue;
        }
        let context = &event.params["context"];
        let aux = &context["auxData"];
        if aux["isDefault"].as_bool() != Some(true)
            || aux["type"].as_str().unwrap_or("default") != "default"
        {
            continue;
        }
        if let (Some(frame), Some(id)) = (frame, context["id"].as_i64())
            && aux["frameId"].as_str() == Some(frame)
        {
            found.push(id);
        }
    }
    found
}

/// Whether `context` really is the page the tab is showing, rather than a document it replaced.
fn page_at(host: &mut BrowserHost, tab: u64, context: i64, expected: &str) -> bool {
    let answer = call(
        host,
        tab,
        "Runtime.evaluate",
        json!({ "expression": "location.href", "contextId": context, "returnByValue": true }),
    );
    let Ok(answer) = answer else { return false };
    let href = answer["result"]["value"].as_str().unwrap_or_default();
    expected.is_empty() || same_page(href, expected)
}

/// Compares two addresses ignoring a trailing slash and fragments.
fn same_page(a: &str, b: &str) -> bool {
    let clean = |u: &str| {
        let u = u.split('#').next().unwrap_or(u);
        u.trim_end_matches('/').to_string()
    };
    clean(a) == clean(b)
}

/// Runs an expression in the page's main world and returns the CDP result.
fn eval(host: &mut BrowserHost, page: &Page, expression: &str) -> Result<Value, String> {
    let context = page.context.ok_or("the page has no execution context")?;
    call(
        host,
        page.tab,
        "Runtime.evaluate",
        json!({
            "expression": expression,
            "contextId": context,
            "returnByValue": true,
            "userGesture": false,
        }),
    )
}

/// One CDP call, waiting for the engine's reply.
fn call(host: &mut BrowserHost, tab: u64, method: &str, params: Value) -> Result<Value, String> {
    call_in_frame(host, tab, None, method, params)
}

/// As [`call`], naming the frame the call belongs to: the engine checks it before and after.
fn call_in_frame(
    host: &mut BrowserHost,
    tab: u64,
    frame: Option<&str>,
    method: &str,
    params: Value,
) -> Result<Value, String> {
    wait_engine(host)?;
    let request = host.send_typed_cdp_in_frame(tab, method, params, None, frame.map(str::to_string))?;
    let start = Instant::now();
    while start.elapsed() < CDP_TIMEOUT {
        host.poll();
        if let Some(answer) = host.take_cdp_response(request) {
            return answer.map_err(|e| format!("{method} failed: {e}"));
        }
        sleep(POLL);
    }
    Err(format!("{method} timed out"))
}

/// Ready and still ready a moment later: an engine that is shutting down or starting reports
/// Ready for one poll, and a call sent then is dropped.
fn wait_engine_stable(host: &mut BrowserHost) -> Result<(), String> {
    wait_engine(host)?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(400) {
        host.poll();
        if !matches!(host.status(), EngineStatus::Ready) {
            return wait_engine(host);
        }
        sleep(POLL);
    }
    Ok(())
}

fn read(host: &mut BrowserHost, args: &Value) -> Result<Value, String> {
    let (tab, _) = tab_for(host, args)?;
    let page = attach(host, tab)?;
    let limit = args["max_chars"].as_u64().unwrap_or(MAX_SNAPSHOT_CHARS as u64) as usize;
    let report = page_report(host, tab);
    let format = args["format"].as_str().unwrap_or("text");
    if format == "snapshot" {
        let frame = page.frame.clone().ok_or("the page has no main frame")?;
        let tree = call_in_frame(
            host,
            tab,
            Some(&frame),
            "Accessibility.getFullAXTree",
            json!({ "frameId": frame }),
        )?;
        let (body, refs) = snapshot(&tree, limit);
        let truncated = tree.to_string().len() > limit;
        return Ok(json!({
            "page": report,
            "snapshot": body,
            "refs": refs,
            "truncated": truncated,
        }));
    }
    let answer = eval(host, &page, "document.body ? document.body.innerText : ''")?;
    let text = answer["result"]["value"].as_str().unwrap_or_default();
    let (body, cut) = clip(text, limit);
    Ok(json!({ "page": report, "text": body, "truncated": cut }))
}

fn clip(text: &str, limit: usize) -> (String, bool) {
    if text.chars().count() <= limit {
        return (text.to_string(), false);
    }
    let body: String = text.chars().take(limit).collect();
    (body, true)
}

fn snapshot(tree: &Value, limit: usize) -> (String, Vec<Value>) {
    let nodes = tree["nodes"].as_array().cloned().unwrap_or_default();
    let mut lines = Vec::new();
    let mut refs = Vec::new();
    let mut total = 0usize;
    for node in &nodes {
        if node["ignored"].as_bool() == Some(true) {
            continue;
        }
        let role = node["role"]["value"].as_str().unwrap_or_default();
        let name = node["name"]["value"].as_str().unwrap_or_default().trim();
        if name.is_empty() || matches!(role, "generic" | "none" | "RootWebArea" | "InlineTextBox") {
            continue;
        }
        total += name.chars().count() + role.len() + 4;
        if total > limit {
            lines.push("… (truncated)".to_string());
            break;
        }
        let interactive = matches!(
            role,
            "button" | "link" | "textbox" | "searchbox" | "combobox" | "checkbox" | "radio"
                | "switch" | "slider" | "spinbutton" | "menuitem" | "tab" | "option"
        );
        let mut line = format!("{role} \"{name}\"");
        if interactive {
            if let Some(id) = node["backendDOMNodeId"].as_i64() {
                line.push_str(&format!(" [ref={id}]"));
                refs.push(json!({ "ref": id, "role": role, "name": name }));
            }
        }
        lines.push(line);
    }
    (lines.join("\n"), refs)
}

fn click(host: &mut BrowserHost, args: &Value) -> Result<Value, String> {
    let (tab, _) = tab_for(host, args)?;
    let page = attach(host, tab)?;
    let point = point_for(host, &page, args)?;
    let (x, y) = (point[0], point[1]);
    call(host, tab, "Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": x, "y": y }))?;
    call(
        host,
        tab,
        "Input.dispatchMouseEvent",
        json!({ "type": "mousePressed", "x": x, "y": y, "button": "left", "clickCount": 1, "buttons": 1 }),
    )?;
    call(
        host,
        tab,
        "Input.dispatchMouseEvent",
        json!({ "type": "mouseReleased", "x": x, "y": y, "button": "left", "clickCount": 1, "buttons": 0 }),
    )?;
    // A link click usually starts a navigation; wait for it to settle, but not forever.
    sleep(SETTLE);
    host.poll();
    let _ = wait_loaded(host, tab);
    Ok(json!({ "clicked": [x, y], "page": page_report(host, tab) }))
}

/// Where to click: an explicit `x`/`y`, a snapshot `ref`, or a CSS `selector`.
fn point_for(host: &mut BrowserHost, page: &Page, args: &Value) -> Result<[f64; 2], String> {
    if let (Some(x), Some(y)) = (args["x"].as_f64(), args["y"].as_f64()) {
        return Ok([x, y]);
    }
    if let Some(selector) = text_arg(args, "selector") {
        return evaluate_point(host, page, &selector);
    }
    let reference = args["ref"].as_i64().ok_or("click needs a ref, a selector, or x and y")?;
    let tab = page.tab;
    let frame = page.frame.as_deref();
    let node =
        call_in_frame(host, tab, frame, "DOM.resolveNode", json!({ "backendNodeId": reference }))?;
    let object = node["object"]["objectId"]
        .as_str()
        .ok_or("that ref is not in the page")?
        .to_string();
    call_in_frame(
        host,
        tab,
        frame,
        "Runtime.callFunctionOn",
        json!({
            "objectId": object,
            "functionDeclaration": SCROLL_INTO_VIEW,
        }),
    )?;
    let model =
        call_in_frame(host, tab, frame, "DOM.getBoxModel", json!({ "objectId": object }))?;
    let quad = model["model"]["border"]
        .as_array()
        .ok_or("that element has no box to click")?
        .iter()
        .filter_map(Value::as_f64)
        .collect::<Vec<f64>>();
    if quad.len() < 8 {
        return Err("that element has no box to click".into());
    }
    Ok([(quad[0] + quad[4]) / 2.0, (quad[1] + quad[5]) / 2.0])
}

fn evaluate_point(host: &mut BrowserHost, page: &Page, selector: &str) -> Result<[f64; 2], String> {
    let script = POINT_SCRIPT.replace("SELECTOR", &format!("{selector:?}"));
    let answer = eval(host, page, &script)?;
    let point = &answer["result"]["value"];
    match (point[0].as_f64(), point[1].as_f64()) {
        (Some(x), Some(y)) => Ok([x, y]),
        _ => Err(format!("no element matches selector {selector}")),
    }
}

/// Centre of the element a selector names, in page coordinates, after scrolling it into view.
const POINT_SCRIPT: &str = concat!(
    "(() => { const e = document.querySelector(SELECTOR); if (!e) return null; ",
    "e.scrollIntoView({block:'center',inline:'center'}); ",
    "const r = e.getBoundingClientRect(); ",
    "return [r.left + r.width/2, r.top + r.height/2]; })()",
);

fn type_text(host: &mut BrowserHost, args: &Value) -> Result<Value, String> {
    let (tab, _) = tab_for(host, args)?;
    let page = attach(host, tab)?;
    let text = args["text"].as_str().ok_or("text is required")?;
    focus_field(host, &page, args)?;
    call(host, tab, "Input.insertText", json!({ "text": text }))?;
    if args["submit"].as_bool() == Some(true) {
        press(host, tab, "Enter")?;
        wait_loaded(host, tab)?;
    }
    sleep(SETTLE);
    Ok(json!({ "typed": text.chars().count(), "page": page_report(host, tab) }))
}

fn focus_field(host: &mut BrowserHost, page: &Page, args: &Value) -> Result<(), String> {
    if let Some(selector) = text_arg(args, "selector") {
        let script =
            format!("(() => {{ const e = document.querySelector({selector:?}); if (e) e.focus(); }})()");
        eval(host, page, &script)?;
        return Ok(());
    }
    if let Some(reference) = args["ref"].as_i64() {
        let frame = page.frame.clone();
        call_in_frame(
            host,
            page.tab,
            frame.as_deref(),
            "DOM.focus",
            json!({ "backendNodeId": reference }),
        )?;
        return Ok(());
    }
    Ok(())
}

fn key(host: &mut BrowserHost, args: &Value) -> Result<Value, String> {
    let (tab, _) = tab_for(host, args)?;
    let _ = attach(host, tab)?;
    let chord = text_arg(args, "keys").ok_or("keys is required")?;
    press(host, tab, &chord)?;
    sleep(SETTLE);
    host.poll();
    Ok(json!({ "pressed": chord, "page": page_report(host, tab) }))
}

fn press(host: &mut BrowserHost, tab: u64, chord: &str) -> Result<(), String> {
    let mut modifiers = 0u32;
    let mut key = chord;
    while let Some((head, rest)) = key.split_once('+') {
        modifiers |= match head.trim().to_ascii_lowercase().as_str() {
            "alt" | "option" => 1,
            "control" | "ctrl" => 2,
            "meta" | "cmd" | "command" | "super" => 4,
            "shift" => 8,
            _ => return Err(format!("unknown modifier {head}")),
        };
        key = rest;
    }
    let key = key.trim();
    let (name, code, virtual_key, text) = key_parts(key);
    let base = json!({
        "modifiers": modifiers,
        "key": name,
        "code": code,
        "windowsVirtualKeyCode": virtual_key,
    });
    let mut down = base.clone();
    down["type"] = json!("keyDown");
    if let Some(text) = text {
        down["text"] = json!(text);
    }
    call(host, tab, "Input.dispatchKeyEvent", down)?;
    let mut up = base;
    up["type"] = json!("keyUp");
    call(host, tab, "Input.dispatchKeyEvent", up)?;
    Ok(())
}

/// Sends one keystroke to the page without waiting for the engine: a person typing must never
/// stall the frame loop, and the acknowledgements carry nothing the app acts on.
pub fn send_key(host: &mut BrowserHost, tab: u64, key: &str, modifiers: u32) {
    let (name, code, virtual_key, text) = key_parts(key);
    let base = json!({
        "modifiers": modifiers,
        "key": name,
        "code": code,
        "windowsVirtualKeyCode": virtual_key,
    });
    let mut down = base.clone();
    down["type"] = json!("keyDown");
    if let Some(text) = text {
        down["text"] = json!(text);
    }
    let mut up = base;
    up["type"] = json!("keyUp");
    for params in [down, up] {
        if let Ok(request) = host.send_typed_cdp(tab, "Input.dispatchKeyEvent", params, None) {
            let _ = host.take_cdp_response(request);
        }
    }
}

/// Types text into the page's focused field, again without waiting.
pub fn send_text(host: &mut BrowserHost, tab: u64, text: &str) {
    if let Ok(request) = host.send_typed_cdp(tab, "Input.insertText", json!({ "text": text }), None) {
        let _ = host.take_cdp_response(request);
    }
}

/// A key's CDP `key`, `code`, virtual key code, and the text it types.
fn key_parts(key: &str) -> (&str, String, i64, Option<&str>) {
    let named = match key {
        "Enter" => Some(("Enter", "Enter", 13, Some("\r"))),
        "Tab" => Some(("Tab", "Tab", 9, None)),
        "Escape" | "Esc" => Some(("Escape", "Escape", 27, None)),
        "Backspace" => Some(("Backspace", "Backspace", 8, None)),
        "Delete" => Some(("Delete", "Delete", 46, None)),
        "ArrowUp" => Some(("ArrowUp", "ArrowUp", 38, None)),
        "ArrowDown" => Some(("ArrowDown", "ArrowDown", 40, None)),
        "ArrowLeft" => Some(("ArrowLeft", "ArrowLeft", 37, None)),
        "ArrowRight" => Some(("ArrowRight", "ArrowRight", 39, None)),

        "Home" => Some(("Home", "Home", 36, None)),
        "End" => Some(("End", "End", 35, None)),
        "PageUp" => Some(("PageUp", "PageUp", 33, None)),
        "PageDown" => Some(("PageDown", "PageDown", 34, None)),

        "Space" => Some((" ", "Space", 32, Some(" "))),
        _ => None,
    };
    if let Some((name, code, vk, text)) = named {
        return (name, code.to_string(), vk, text);
    }
    let lower = key.to_ascii_lowercase();
    let code = format!("Key{}", lower.to_ascii_uppercase());
    let virtual_key = lower.chars().next().map(|c| c.to_ascii_uppercase() as i64).unwrap_or(0);
    (key, code, virtual_key, Some(key))
}

fn screenshot(host: &mut BrowserHost, args: &Value) -> Result<Value, String> {
    let (tab, _) = tab_for(host, args)?;
    let _ = attach(host, tab)?;
    let answer = call(host, tab, "Page.captureScreenshot", json!({ "format": "png" }))?;
    let data = answer["data"].as_str().ok_or("the engine returned no image")?;
    let bytes = base64_decode(data)?;
    let path = args["path"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or_default();
            format!("/tmp/opencode/lumo-browser-{stamp}.png")
        });
    if let Some(parent) = std::path::Path::new(&path).parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    std::fs::write(&path, &bytes).map_err(|e| format!("cannot write {path}: {e}"))?;
    Ok(json!({ "path": path, "bytes": bytes.len(), "page": page_report(host, tab) }))
}

/// Standard base64 (the engine sends it without line breaks).
fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut chunk = 0u32;
    let mut bits = 0u32;
    for byte in text.bytes() {
        if byte == b'=' || byte.is_ascii_whitespace() {
            continue;
        }
        let value = ALPHABET.iter().position(|&c| c == byte).ok_or("bad base64 from the engine")? as u32;
        chunk = (chunk << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((chunk >> bits) as u8);
        }
    }
    Ok(out)
}
