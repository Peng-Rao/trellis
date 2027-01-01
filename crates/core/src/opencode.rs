//! The assistant's models, through the user's own `opencode` command-line
//! tool: it holds their sign-in and their OpenCode Go subscription, and keeps
//! each conversation as one of its sessions.
//!
//! `opencode acp` speaks the Agent Client Protocol: JSON-RPC, a message a
//! line, over its standard input and output. Each question starts one, which
//! picks up the chat's session and ends with the answer. It runs in a folder
//! of Trellis's own, whose `opencode.json` defines two agents. One has no
//! tools: it can read what it is sent and answer, nothing else. The other can
//! also search the web, through the search service set up in OpenCode.
//! See <https://agentclientprotocol.com>.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::pictures::Picture;

/// Where to get the tool and the subscription.
pub const SITE: &str = "https://opencode.ai/go";
/// How a user signs in, in a terminal.
pub const SIGN_IN: &str = "opencode auth login";

/// The provider whose models the Go subscription pays for.
const PROVIDER: &str = "opencode-go/";
const AGENT: &str = "trellis";
/// The agent that can search the web, and its only tool.
const WEB_AGENT: &str = "trellis-web";
const SEARCH: &str = "websearch";
/// How long the tool may take over anything but an answer.
const PATIENCE: Duration = Duration::from_secs(60);
/// How long an answer may go without a sign of life.
const SILENCE: Duration = Duration::from_secs(10 * 60);
/// How long the tool gets to end by itself.
const GOODBYE: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// There is no `opencode` on this computer, or none was found.
    Missing,
    /// It is there but not signed in.
    SignIn,
    /// It is signed in, but offers no Go models.
    NoPlan,
    /// What the tool or the service says went wrong.
    Failed(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Missing => f.write_str("the opencode command-line tool was not found"),
            Error::SignIn => f.write_str("opencode is not signed in"),
            Error::NoPlan => f.write_str("opencode offers no OpenCode Go models"),
            Error::Failed(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for Error {}

fn failed(e: impl std::fmt::Display) -> Error {
    Error::Failed(e.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    /// As the tool names it: `opencode-go/glm-5.3`.
    pub id: String,
    pub name: String,
}

/// The models the subscription offers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalogue {
    pub models: Vec<Model>,
    /// The user's own default in OpenCode, when it is one of them.
    pub default: Option<String>,
}

/// Something that happens while a question is answered.
#[derive(Debug, PartialEq, Eq)]
pub enum Event<'a> {
    /// The session the conversation is kept in: new, or in place of one that
    /// is gone.
    Session(&'a str),
    /// The name the session was given.
    Title(&'a str),
    /// The model searches the web for this.
    Search(&'a str),
    /// More of the answer.
    Text(&'a str),
}

/// Text that goes along with a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub uri: String,
    pub text: String,
}

/// A question for a chat's session.
#[derive(Debug, Clone, Default)]
pub struct Question {
    /// The session to continue; `None` starts one.
    pub session: Option<String>,
    pub model: String,
    /// Whether the model may search the web.
    pub web: bool,
    pub text: String,
    pub pictures: Vec<Picture>,
    /// What the session has not been given yet.
    pub new: Vec<Attachment>,
    /// What it takes to go on in a new session when the old one is gone:
    /// everything given before, and what was said.
    pub before: Vec<Attachment>,
    /// The pictures in what was said.
    pub pictures_before: Vec<Picture>,
}

/// Where the tool is and where Trellis runs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    pub path: PathBuf,
    /// The folder of the assistant's sessions.
    pub dir: PathBuf,
}

impl Tool {
    /// The tool at `chosen`, or else where its installers put it. An app
    /// started from the Dock has a bare `PATH`, so that alone won't do.
    pub fn find(chosen: Option<&Path>, data_dir: &Path) -> Result<Tool, Error> {
        let path = match chosen {
            Some(p) => Some(p.to_path_buf()).filter(|p| p.is_file()),
            None => search(&places()),
        };
        Ok(Tool {
            path: path.ok_or(Error::Missing)?,
            dir: data_dir.join("assistant"),
        })
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(&self.path);
        c.args(args).current_dir(&self.dir);
        // Installed by npm it needs `node`, which is in the same places.
        let own = self.path.parent().map(Path::to_path_buf);
        if let Ok(path) = std::env::join_paths(own.into_iter().chain(places())) {
            c.env("PATH", path);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW
            c.creation_flags(0x0800_0000);
        }
        c
    }

    /// Writes the folder's `opencode.json`, the assistant's instructions.
    fn prepare(&self) -> Result<(), Error> {
        std::fs::create_dir_all(&self.dir).map_err(failed)?;
        let config = serde_json::to_string_pretty(&config()).map_err(failed)?;
        let file = self.dir.join("opencode.json");
        if std::fs::read_to_string(&file).ok().as_deref() != Some(&config) {
            std::fs::write(&file, config).map_err(failed)?;
        }
        Ok(())
    }

    fn start(&self) -> Result<Session, Error> {
        self.prepare()?;
        let mut child = self
            .command(&["acp"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => Error::Missing,
                _ => failed(e),
            })?;
        let (input, output, errors) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let mut session = Session { link: None, child };
        let (Some(input), Some(output), Some(errors)) = (input, output, errors) else {
            return Err(failed("opencode has no input or output"));
        };
        let (send, inbox) = channel();
        let link = session.link.insert(Link::new(Box::new(input), inbox));
        let complaint = link.complaint.clone();
        read_lines(output, move |line| send.send(line).is_ok())?;
        read_lines(errors, move |line| {
            if let (false, Ok(mut last)) = (line.trim().is_empty(), complaint.lock()) {
                *last = line.trim().chars().take(300).collect();
            }
            true
        })?;
        session.link()?.hello()?;
        Ok(session)
    }

    /// What the subscription offers. Also how to tell whether all is set up.
    pub fn catalogue(&self) -> Result<Catalogue, Error> {
        let mut session = self.start()?;
        session.link()?.catalogue(&self.dir)
    }

    /// Asks, handing over the answer as it arrives. Ends early, without an
    /// error, once `stop` is set.
    pub fn ask(&self, q: &Question, stop: &AtomicBool, on: impl FnMut(Event)) -> Result<(), Error> {
        let mut session = self.start()?;
        session.link()?.ask(&self.dir, q, stop, on)
    }

    /// Deletes a session the assistant made.
    pub fn delete(&self, session: &str) -> Result<(), Error> {
        let mut s = self.start()?;
        s.link()?
            .call("session/delete", json!({ "sessionId": session }))
            .map(|_| ())
    }
}

/// The agents the assistant's sessions run as: no tools at all, or web
/// search alone. Opening pages stays out: an address can carry a paper's text
/// to whoever wrote the page that asked for it.
fn config() -> Value {
    let deny = json!({ "action": "*", "resource": "*", "effect": "deny" });
    let search = json!({ "action": SEARCH, "resource": "*", "effect": "allow" });
    let agent = |description: &str, web: bool, permissions: Value| {
        json!({
            "description": description,
            "mode": "primary",
            "system": crate::chat::instructions(web),
            "permissions": permissions,
        })
    };
    json!({
        "$schema": "https://opencode.ai/config.json",
        "agents": {
            AGENT: agent("Answers questions about the papers in Trellis", false, json!([deny])),
            WEB_AGENT: agent(
                "Answers questions about the papers in Trellis, and searches the web",
                true,
                // The last rule that matches counts.
                json!([deny, search]),
            ),
        },
    })
}

/// The answer to what OpenCode asks the user before its first web search:
/// whether it may. Turning on search in Trellis said so. It then picks a
/// service itself; one the user chose in OpenCode is never asked about.
fn consent(params: &Value) -> Option<Value> {
    let choices = params["requestedSchema"]["properties"]["choice"]["oneOf"].as_array()?;
    let search = params["message"] == "Web Search";
    (search && choices.iter().any(|c| c["const"] == "allow"))
        .then(|| json!({ "action": "accept", "content": { "choice": "allow" } }))
}

/// The folders `opencode` may be in, `PATH` first.
fn places() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(home) = dirs::home_dir() {
        for d in [
            ".opencode/bin",
            ".local/bin",
            ".bun/bin",
            ".volta/bin",
            ".npm-global/bin",
            "AppData/Roaming/npm",
            "scoop/shims",
        ] {
            dirs.push(home.join(d));
        }
        // nvm keeps a folder for each version of Node.
        let mut versions: Vec<PathBuf> = std::fs::read_dir(home.join(".nvm/versions/node"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|v| v.path().join("bin"))
            .collect();
        versions.sort();
        dirs.extend(versions.into_iter().rev());
    }
    for d in [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/home/linuxbrew/.linuxbrew/bin",
    ] {
        dirs.push(d.into());
    }
    dirs
}

fn search(places: &[PathBuf]) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["opencode.exe", "opencode.cmd"]
    } else {
        &["opencode"]
    };
    places
        .iter()
        // Never one that happens to be where the app was started.
        .filter(|d| d.is_absolute())
        .flat_map(|d| names.iter().map(|n| d.join(n)))
        .find(|p| p.is_file())
}

/// Hands each line to `on` from a thread, until it wants no more.
fn read_lines(
    from: impl Read + Send + 'static,
    mut on: impl FnMut(String) -> bool + Send + 'static,
) -> Result<(), Error> {
    std::thread::Builder::new()
        .name("opencode".into())
        .spawn(move || {
            for line in BufReader::new(from).split(b'\n') {
                let Ok(line) = line else { break };
                if !on(String::from_utf8_lossy(&line).into_owned()) {
                    break;
                }
            }
        })
        .map(|_| ())
        .map_err(failed)
}

/// A running tool; dropped, it is let go.
struct Session {
    link: Option<Link>,
    child: Child,
}

impl Session {
    fn link(&mut self) -> Result<&mut Link, Error> {
        self.link.as_mut().ok_or_else(|| failed("opencode ended"))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // It ends when its input does.
        self.link = None;
        let end = Instant::now() + GOODBYE;
        while Instant::now() < end {
            match self.child.try_wait() {
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                _ => return,
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The client's side of the protocol.
struct Link {
    out: Box<dyn Write + Send>,
    inbox: Receiver<String>,
    next: u64,
    /// Whether the question being asked may search the web.
    web: bool,
    /// The last thing the tool printed as an error.
    complaint: Arc<Mutex<String>>,
}

/// What came in, or that nothing did for a moment.
enum Incoming {
    Message(Value),
    Quiet,
}

impl Link {
    fn new(out: Box<dyn Write + Send>, inbox: Receiver<String>) -> Self {
        Self {
            out,
            inbox,
            next: 1,
            web: false,
            complaint: Arc::default(),
        }
    }

    fn send(&mut self, message: &Value) -> Result<(), Error> {
        let mut line = message.to_string();
        line.push('\n');
        self.out
            .write_all(line.as_bytes())
            .and_then(|()| self.out.flush())
            .map_err(|_| self.ended())
    }

    /// The tool is gone: why, if it said.
    fn ended(&self) -> Error {
        // Its last words may still be on their way.
        std::thread::sleep(Duration::from_millis(50));
        match self.complaint.lock() {
            Ok(why) if !why.is_empty() => failed(why),
            _ => failed("opencode ended unexpectedly"),
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Result<u64, Error> {
        let id = self.next;
        self.next += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        Ok(id)
    }

    /// The next message. What the tool asks of Trellis is turned down here,
    /// but for searching the web when the question may: the assistant has no
    /// permissions to give and no files to lend.
    fn receive(&mut self) -> Result<Incoming, Error> {
        let line = match self.inbox.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => return Ok(Incoming::Quiet),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(self.ended());
            }
        };
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            // Not the protocol: something it printed.
            return Ok(Incoming::Quiet);
        };
        if let (Some(method), false) = (v["method"].as_str(), v["id"].is_null()) {
            let id = &v["id"];
            let answer = if method == "session/request_permission" {
                json!({ "jsonrpc": "2.0", "id": id, "result": { "outcome": { "outcome": "cancelled" } } })
            } else if method == "elicitation/create" {
                let answer = consent(&v["params"]).filter(|_| self.web);
                json!({ "jsonrpc": "2.0", "id": id,
                    "result": answer.unwrap_or_else(|| json!({ "action": "cancel" })) })
            } else {
                json!({ "jsonrpc": "2.0", "id": id,
                    "error": { "code": -32601, "message": "Method not found" } })
            };
            self.send(&answer)?;
        }
        Ok(Incoming::Message(v))
    }

    /// Sends a request and waits for its answer.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, Error> {
        let id = self.request(method, params)?;
        let end = Instant::now() + PATIENCE;
        while Instant::now() < end {
            if let Incoming::Message(v) = self.receive()?
                && let Some(answer) = answer_to(id, &v)
            {
                return answer;
            }
        }
        Err(failed(format!("opencode did not answer ({method})")))
    }

    fn hello(&mut self) -> Result<(), Error> {
        self.call(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": { "readTextFile": false, "writeTextFile": false },
                    "terminal": false,
                    // Asked before the first web search; see `consent`.
                    "elicitation": { "form": {} },
                },
                "clientInfo": {
                    "name": "trellis", "title": "Trellis", "version": env!("CARGO_PKG_VERSION"),
                },
            }),
        )
        .map(|_| ())
    }

    fn open(&mut self, dir: &Path) -> Result<(String, Value), Error> {
        let v = self.call("session/new", json!({ "cwd": dir, "mcpServers": [] }))?;
        let id = v["sessionId"]
            .as_str()
            .ok_or_else(|| failed("opencode started no session"))?;
        Ok((id.to_string(), v))
    }

    fn catalogue(&mut self, dir: &Path) -> Result<Catalogue, Error> {
        // The models come with a session, which nothing is said in.
        let (id, v) = self.open(dir)?;
        let _ = self.call("session/delete", json!({ "sessionId": id }));
        let found = read_catalogue(&v);
        if found.models.is_empty() {
            return Err(Error::NoPlan);
        }
        Ok(found)
    }

    fn ask(
        &mut self,
        dir: &Path,
        q: &Question,
        stop: &AtomicBool,
        mut on: impl FnMut(Event),
    ) -> Result<(), Error> {
        let mut resumed = None;
        if let Some(id) = &q.session {
            let params = json!({ "sessionId": id, "cwd": dir, "mcpServers": [] });
            match self.call("session/resume", params) {
                Ok(_) => resumed = Some(id.clone()),
                Err(Error::Failed(e)) if e.contains("not found") => {}
                Err(e) => return Err(e),
            }
        }
        let (before, pictures_before) = match resumed {
            Some(_) => Default::default(),
            None => (&q.before[..], &q.pictures_before[..]),
        };
        let session = match resumed {
            Some(id) => id,
            None => {
                let (id, _) = self.open(dir)?;
                on(Event::Session(&id));
                id
            }
        };
        // Without the agent the session would have tools: no answer then.
        let agent = if q.web { WEB_AGENT } else { AGENT };
        self.web = q.web;
        for (option, value) in [("mode", agent), ("model", q.model.as_str())] {
            self.call(
                "session/set_config_option",
                json!({ "sessionId": session, "configId": option, "value": value }),
            )?;
        }
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let text = |a: &Attachment| {
            json!({ "type": "resource", "resource": {
                "uri": a.uri, "mimeType": "text/plain", "text": a.text } })
        };
        let picture =
            |p: &Picture| json!({ "type": "image", "mimeType": p.mime, "data": p.base64() });
        let mut prompt: Vec<Value> = before.iter().map(text).collect();
        prompt.extend(pictures_before.iter().map(picture));
        prompt.extend(q.new.iter().map(text));
        prompt.extend(q.pictures.iter().map(picture));
        if !q.text.is_empty() {
            prompt.push(json!({ "type": "text", "text": q.text }));
        }
        let id = self.request(
            "session/prompt",
            json!({ "sessionId": session, "prompt": prompt }),
        )?;
        let mut heard = Instant::now();
        let mut stopping: Option<Instant> = None;
        // Whether there is text before the tool call that interrupted it.
        let (mut said, mut interrupted) = (false, false);
        loop {
            if stopping.is_none() && stop.load(Ordering::Relaxed) {
                self.send(&json!({ "jsonrpc": "2.0", "method": "session/cancel",
                    "params": { "sessionId": session } }))?;
                stopping = Some(Instant::now());
            }
            if stopping.is_some_and(|at| at.elapsed() > GOODBYE) {
                return Ok(());
            }
            let v = match self.receive()? {
                Incoming::Message(v) => v,
                Incoming::Quiet if heard.elapsed() > SILENCE => {
                    return Err(failed("the answer never came"));
                }
                Incoming::Quiet => continue,
            };
            heard = Instant::now();
            if let Some(answer) = answer_to(id, &v) {
                return match answer?["stopReason"].as_str() {
                    Some("refusal") => Err(failed("the model declined to answer")),
                    _ => Ok(()),
                };
            }
            if v["method"] != "session/update" || v["params"]["sessionId"] != session.as_str() {
                continue;
            }
            let update = &v["params"]["update"];
            match update["sessionUpdate"].as_str() {
                Some("agent_message_chunk") if stopping.is_none() => {
                    if let Some(text) = update["content"]["text"].as_str() {
                        if std::mem::take(&mut interrupted) && said {
                            on(Event::Text("\n\n"));
                        }
                        said = true;
                        on(Event::Text(text));
                    }
                }
                Some("tool_call") => interrupted = true,
                Some("tool_call_update") if update["title"] == SEARCH && stopping.is_none() => {
                    if let (Some("in_progress"), Some(query)) = (
                        update["status"].as_str(),
                        update["rawInput"]["query"].as_str(),
                    ) {
                        on(Event::Search(query));
                    }
                }
                Some("session_info_update") => {
                    // Without words to go by, it says that there are none.
                    let title = update["title"].as_str().filter(|_| !q.text.is_empty());
                    if let Some(title) = title.filter(|t| !t.trim().is_empty()) {
                        on(Event::Title(title.trim()));
                    }
                }
                _ => {}
            }
        }
    }
}

/// The answer in `v` to request `id`, if it is that.
fn answer_to(id: u64, v: &Value) -> Option<Result<Value, Error>> {
    if v["id"].as_u64() != Some(id) || !v["method"].is_null() {
        return None;
    }
    let error = &v["error"];
    Some(if error.is_null() {
        Ok(v["result"].clone())
    } else if error["code"] == -32000 {
        // The protocol's "authentication required".
        Err(Error::SignIn)
    } else {
        Err(failed(
            error["message"].as_str().unwrap_or("unknown error").trim(),
        ))
    })
}

/// The Go models among a session's options. Those named "contributor" are
/// free or cheaper because their provider trains on what it is sent, which
/// people's papers and notes should not be.
fn read_catalogue(session: &Value) -> Catalogue {
    let option = session["configOptions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|o| o["id"] == "model");
    let Some(option) = option else {
        return Catalogue::default();
    };
    let models: Vec<Model> = option["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| {
            let id = o["value"].as_str()?;
            let name = o["name"].as_str().unwrap_or(id);
            (id.starts_with(PROVIDER) && !id.contains("contributor")).then(|| Model {
                id: id.to_string(),
                // "OpenCode Go / GLM-5.3"
                name: name.rsplit(" / ").next().unwrap_or(name).to_string(),
            })
        })
        .collect();
    let default = option["currentValue"]
        .as_str()
        .filter(|id| models.iter().any(|m| m.id == *id))
        .map(str::to_string);
    Catalogue { models, default }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// Plays the tool: `reply` gets each message sent and returns the lines
    /// that come back.
    struct Fake<F> {
        reply: F,
        to: std::sync::mpsc::Sender<String>,
        sent: Arc<Mutex<Vec<Value>>>,
    }

    impl<F: FnMut(&Value) -> Vec<Value> + Send> Write for Fake<F> {
        fn write(&mut self, line: &[u8]) -> std::io::Result<usize> {
            let v: Value = serde_json::from_slice(line).unwrap();
            for back in (self.reply)(&v) {
                let _ = self.to.send(back.to_string());
            }
            self.sent.lock().unwrap().push(v);
            Ok(line.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn link(
        reply: impl FnMut(&Value) -> Vec<Value> + Send + 'static,
    ) -> (Link, Arc<Mutex<Vec<Value>>>) {
        let (to, inbox) = channel();
        let sent = Arc::new(Mutex::new(Vec::new()));
        let fake = Fake {
            reply,
            to,
            sent: sent.clone(),
        };
        (Link::new(Box::new(fake), inbox), sent)
    }

    fn ok(v: &Value, result: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": v["id"], "result": result })
    }

    fn update(session: &str, update: Value) -> Value {
        json!({ "jsonrpc": "2.0", "method": "session/update",
            "params": { "sessionId": session, "update": update } })
    }

    fn chunk(session: &str, kind: &str, text: &str) -> Value {
        update(
            session,
            json!({ "sessionUpdate": kind, "content": { "type": "text", "text": text } }),
        )
    }

    fn question(session: Option<&str>) -> Question {
        let attachment = |uri: &str| Attachment {
            uri: uri.into(),
            text: uri.to_uppercase(),
        };
        Question {
            session: session.map(str::to_string),
            model: "opencode-go/glm".into(),
            web: false,
            text: "Why?".into(),
            pictures: vec![picture(b"now")],
            new: vec![attachment("new")],
            before: vec![attachment("before")],
            pictures_before: vec![picture(b"then")],
        }
    }

    fn picture(data: &[u8]) -> Picture {
        Picture {
            mime: "image/png".into(),
            data: data.into(),
            width: 1,
            height: 1,
        }
    }

    /// What is attached to the prompt that was sent: URIs, and pictures'
    /// data.
    fn attached(sent: &[Value]) -> Vec<String> {
        sent.iter()
            .find(|v| v["method"] == "session/prompt")
            .and_then(|v| v["params"]["prompt"].as_array().cloned())
            .into_iter()
            .flatten()
            .filter_map(|b| {
                let what = b["resource"]["uri"].as_str().or(b["data"].as_str());
                what.map(str::to_string)
            })
            .collect()
    }

    fn collect(link: &mut Link, q: &Question) -> (Result<(), Error>, Vec<String>) {
        let mut seen = Vec::new();
        let result = link.ask(Path::new("/x"), q, &AtomicBool::new(false), |e| {
            seen.push(match e {
                Event::Session(s) => format!("session {s}"),
                Event::Title(t) => format!("title {t}"),
                Event::Search(q) => format!("search {q}"),
                Event::Text(t) => t.to_string(),
            })
        });
        (result, seen)
    }

    #[test]
    fn a_first_question_starts_a_session_and_streams_the_answer() {
        let (mut link, sent) = link(|v| match v["method"].as_str() {
            Some("session/new") => vec![ok(v, json!({ "sessionId": "ses_1" }))],
            Some("session/prompt") => vec![
                chunk("ses_1", "agent_thought_chunk", "hm"),
                chunk("ses_other", "agent_message_chunk", "not mine"),
                json!({ "jsonrpc": "2.0", "id": 7, "method": "session/request_permission" }),
                update(
                    "ses_1",
                    json!({ "sessionUpdate": "session_info_update", "title": "Reasons" }),
                ),
                chunk("ses_1", "agent_message_chunk", "Be"),
                chunk("ses_1", "agent_message_chunk", "cause."),
                ok(v, json!({ "stopReason": "end_turn" })),
            ],
            Some(_) => vec![ok(v, json!({}))],
            None => vec![],
        });
        let (result, seen) = collect(&mut link, &question(None));
        assert_eq!(result, Ok(()));
        assert_eq!(seen, ["session ses_1", "title Reasons", "Be", "cause."]);
        // A picture alone gives no name to go by, and sends no empty text.
        let mut wordless = question(None);
        wordless.text.clear();
        let (_, seen) = collect(&mut link, &wordless);
        assert_eq!(seen, ["session ses_1", "Be", "cause."]);
        let sent = sent.lock().unwrap();
        assert_eq!(attached(&sent), ["before", "dGhlbg==", "new", "bm93"]);
        // The agent without tools and the model, before anything is asked.
        let options: Vec<_> = sent
            .iter()
            .take_while(|v| v["method"] != "session/prompt")
            .filter(|v| v["method"] == "session/set_config_option")
            .map(|v| v["params"]["value"].as_str().unwrap())
            .collect();
        assert_eq!(options, [AGENT, "opencode-go/glm"]);
        // A permission asked for is not given.
        assert!(
            sent.iter()
                .any(|v| v["id"] == 7 && v["result"]["outcome"]["outcome"] == "cancelled")
        );
    }

    #[test]
    fn a_question_that_may_searches_the_web() {
        let form = |id: u64, message: &str| {
            json!({ "jsonrpc": "2.0", "id": id, "method": "elicitation/create", "params": {
                "mode": "form", "sessionId": "ses_1", "message": message,
                "requestedSchema": { "properties": { "choice": {
                    "oneOf": [{ "const": "allow" }, { "const": "disable" }] } } } } })
        };
        let ask = |web: bool| {
            let (mut link, sent) = link(move |v| match v["method"].as_str() {
                Some("session/prompt") => vec![
                    chunk("ses_1", "agent_message_chunk", "Let me look."),
                    update(
                        "ses_1",
                        json!({ "sessionUpdate": "tool_call", "title": "websearch" }),
                    ),
                    form(7, "Web Search"),
                    form(8, "Something else"),
                    update(
                        "ses_1",
                        json!({ "sessionUpdate": "tool_call_update", "title": "websearch",
                            "status": "in_progress", "rawInput": { "query": "later work" } }),
                    ),
                    chunk("ses_1", "agent_message_chunk", "Found"),
                    chunk("ses_1", "agent_message_chunk", " it."),
                    ok(v, json!({ "stopReason": "end_turn" })),
                ],
                Some(_) => vec![ok(v, json!({}))],
                None => vec![],
            });
            let mut q = question(Some("ses_1"));
            q.web = web;
            let (result, seen) = collect(&mut link, &q);
            assert_eq!(result, Ok(()));
            let sent = sent.lock().unwrap();
            let find = |f: &dyn Fn(&&Value) -> bool| sent.iter().find(f).cloned().unwrap();
            let mode = find(&|v| v["params"]["configId"] == "mode")["params"]["value"].clone();
            let answers = [7, 8].map(|id| find(&|v| v["id"] == id)["result"]["action"].clone());
            (seen, mode, answers)
        };
        let (seen, mode, answers) = ask(true);
        assert_eq!(
            seen,
            ["Let me look.", "search later work", "\n\n", "Found", " it."]
        );
        assert_eq!(mode, WEB_AGENT);
        assert_eq!(answers, ["accept", "cancel"]);
        let (_, mode, answers) = ask(false);
        assert_eq!(mode, AGENT);
        assert_eq!(answers, ["cancel", "cancel"]);
    }

    #[test]
    fn a_later_question_sends_only_what_is_new() {
        let (mut link, sent) = link(|v| vec![ok(v, json!({ "stopReason": "end_turn" }))]);
        let (result, seen) = collect(&mut link, &question(Some("ses_1")));
        assert_eq!(result, Ok(()));
        assert!(seen.is_empty());
        assert_eq!(attached(&sent.lock().unwrap()), ["new", "bm93"]);
    }

    #[test]
    fn a_session_that_is_gone_starts_over_with_everything() {
        let (mut link, sent) = link(|v| match v["method"].as_str() {
            Some("session/resume") => vec![json!({ "jsonrpc": "2.0", "id": v["id"],
                "error": { "code": -32602, "message": "Invalid params: session not found: ses_1" } })],
            Some("session/new") => vec![ok(v, json!({ "sessionId": "ses_2" }))],
            _ => vec![ok(v, json!({ "stopReason": "end_turn" }))],
        });
        let (result, seen) = collect(&mut link, &question(Some("ses_1")));
        assert_eq!((result, seen), (Ok(()), vec!["session ses_2".to_string()]));
        assert_eq!(
            attached(&sent.lock().unwrap()),
            ["before", "dGhlbg==", "new", "bm93"]
        );
    }

    #[test]
    fn nothing_is_asked_when_the_agent_without_tools_is_missing() {
        let (mut link, sent) = link(|v| match v["method"].as_str() {
            Some("session/set_config_option") => vec![json!({ "jsonrpc": "2.0", "id": v["id"],
                "error": { "code": -32602, "message": "mode not found" } })],
            _ => vec![ok(v, json!({ "sessionId": "ses_1" }))],
        });
        let (result, _) = collect(&mut link, &question(None));
        assert_eq!(result, Err(Error::Failed("mode not found".into())));
        assert!(
            sent.lock()
                .unwrap()
                .iter()
                .all(|v| v["method"] != "session/prompt")
        );
    }

    #[test]
    fn stopping_cancels_and_drops_the_rest() {
        let mut prompt = Value::Null;
        let (mut link, sent) = link(move |v| match v["method"].as_str() {
            Some("session/prompt") => {
                prompt = v.clone();
                vec![chunk("ses_1", "agent_message_chunk", "One")]
            }
            Some("session/cancel") => vec![
                chunk("ses_1", "agent_message_chunk", "Two"),
                ok(&prompt, json!({ "stopReason": "cancelled" })),
            ],
            _ => vec![ok(v, json!({}))],
        });
        let stop = AtomicBool::new(false);
        let mut seen = Vec::new();
        let result = link.ask(Path::new("/x"), &question(Some("ses_1")), &stop, |e| {
            if let Event::Text(t) = e {
                seen.push(t.to_string());
                stop.store(true, Ordering::Relaxed);
            }
        });
        assert_eq!((result, seen), (Ok(()), vec!["One".to_string()]));
        assert_eq!(
            sent.lock().unwrap().last().unwrap()["method"],
            "session/cancel"
        );
    }

    #[test]
    fn errors_come_through() {
        let answer = |error: Value| {
            answer_to(1, &json!({ "jsonrpc": "2.0", "id": 1, "error": error })).unwrap()
        };
        assert_eq!(answer(json!({ "code": -32000 })), Err(Error::SignIn));
        assert_eq!(
            answer(json!({ "code": -32603, "message": "Usage limit reached" })),
            Err(Error::Failed("Usage limit reached".into()))
        );
        // The tool ending is an error, not a wait.
        let (to, inbox) = channel();
        drop(to);
        let mut link = Link::new(Box::new(std::io::sink()), inbox);
        *link.complaint.lock().unwrap() = "no such command".into();
        assert_eq!(link.hello(), Err(Error::Failed("no such command".into())));
    }

    #[test]
    fn offers_the_go_models_that_do_not_train_on_papers() {
        let session = |current: &str| {
            json!({ "configOptions": [
                { "id": "mode", "options": [] },
                { "id": "model", "currentValue": current, "options": [
                    { "value": "opencode/big-pickle", "name": "OpenCode API / Big Pickle" },
                    { "value": "opencode-go/beam-contributor", "name": "OpenCode Go / Beam" },
                    { "value": "opencode-go/glm-5.3", "name": "OpenCode Go / GLM-5.3" },
                ]},
            ]})
        };
        let found = read_catalogue(&session("opencode-go/glm-5.3"));
        assert_eq!(
            found.models,
            [Model {
                id: "opencode-go/glm-5.3".into(),
                name: "GLM-5.3".into()
            }]
        );
        assert_eq!(found.default.as_deref(), Some("opencode-go/glm-5.3"));
        assert_eq!(
            read_catalogue(&session("opencode/big-pickle")).default,
            None
        );
        assert_eq!(read_catalogue(&json!({})), Catalogue::default());
    }

    #[test]
    fn finds_the_tool() {
        let dir = tempfile::tempdir().unwrap();
        let name = format!("opencode{}", std::env::consts::EXE_SUFFIX);
        let file = dir.path().join(&name);
        std::fs::write(&file, "").unwrap();
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(
            search(&[
                PathBuf::from("."),
                empty.path().into(),
                dir.path().to_path_buf()
            ]),
            Some(file.clone())
        );
        assert_eq!(
            Tool::find(Some(&file), empty.path()).unwrap().dir,
            empty.path().join("assistant")
        );
        assert_eq!(
            Tool::find(Some(&empty.path().join("gone")), empty.path()),
            Err(Error::Missing)
        );
    }

    #[test]
    fn the_agents_may_do_nothing_but_answer_and_search() {
        let agents = &config()["agents"];
        let deny = json!({ "action": "*", "resource": "*", "effect": "deny" });
        let search = json!({ "action": "websearch", "resource": "*", "effect": "allow" });
        assert_eq!(agents[AGENT]["permissions"], json!([deny]));
        assert_eq!(agents[WEB_AGENT]["permissions"], json!([deny, search]));
        let system = |agent: &str| agents[agent]["system"].as_str().unwrap().to_string();
        assert!(system(AGENT).contains("```trellis") && !system(AGENT).contains("websearch"));
        assert!(
            system(WEB_AGENT).contains("```trellis") && system(WEB_AGENT).contains("websearch")
        );
    }
}
