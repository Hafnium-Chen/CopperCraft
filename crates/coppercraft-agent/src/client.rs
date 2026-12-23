//! One conversation with the agent: starts it, opens a session, sends requests and turns what
//! comes back into a [`Conversation`]. [`Client::poll`] never blocks.

use crate::conversation::Conversation;
use crate::process::{FromAgent, Link};
use crate::wire::{self, Bridge, Incoming};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long the agent gets to stop when told to before it is ended.
const STOP_LIMIT: Duration = Duration::from_secs(8);
/// How long it gets to start. A first start can download what it needs.
const START_LIMIT: Duration = Duration::from_secs(90);

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Starting,
    Ready,
    Working,
    Stopping,
    /// It is not signed in.
    SignIn,
    /// It ended or could not start; why.
    Ended(String),
}

/// What the session is opened with.
pub struct Setup {
    pub cwd: PathBuf,
    pub note: String,
    pub bridge: Bridge,
    pub version: String,
}

pub struct Client {
    link: Link,
    setup: Setup,
    state: State,
    session: Option<String>,
    init: Value,
    next: u64,
    /// The request the session's current turn answers.
    turn: Option<u64>,
    /// Asked before the session was open.
    waiting: Option<String>,
    since: Instant,
    /// Files the person attached: the only ones it may read itself.
    readable: Vec<PathBuf>,
    pub conversation: Conversation,
}

const INIT: u64 = 1;
const SESSION: u64 = 2;

fn real(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

impl Client {
    pub fn new(link: Link, setup: Setup) -> Client {
        link.send(&wire::request(INIT, "initialize", &wire::initialize(&setup.version)));
        Client { link, setup, state: State::Starting, session: None, init: Value::Null, next: SESSION + 1, turn: None, waiting: None, since: Instant::now(), readable: vec![], conversation: Conversation::default() }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// Whether a turn is under way (or will be, once it has started).
    pub fn busy(&self) -> bool {
        self.turn.is_some() || self.waiting.is_some()
    }

    /// Let it read this file with its own reading tool.
    pub fn allow_read(&mut self, file: &Path) {
        self.readable.push(real(file));
    }

    /// Ask it something. Ignored while it is busy or gone.
    pub fn ask(&mut self, prompt: String) {
        if self.busy() || matches!(self.state, State::SignIn | State::Ended(_)) {
            return;
        }
        match &self.session {
            Some(session) => {
                let params = json!({"sessionId": session, "prompt": [{"type": "text", "text": prompt}]});
                self.link.send(&wire::request(self.next, "session/prompt", &params));
                self.turn = Some(self.next);
                self.next += 1;
                self.state = State::Working;
            }
            None => self.waiting = Some(prompt),
        }
    }

    /// Stop the current turn.
    pub fn stop(&mut self) {
        if self.waiting.take().is_some() {
            self.conversation.note("Stopped", false);
        } else if let (Some(session), true) = (&self.session, self.state == State::Working) {
            self.link.send(&json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": session}}));
            (self.state, self.since) = (State::Stopping, Instant::now());
        }
    }

    fn end(&mut self, why: String) {
        if matches!(self.state, State::Ended(_) | State::SignIn) {
            return;
        }
        (self.turn, self.waiting) = (None, None);
        self.conversation.settle();
        self.conversation.note(&why, true);
        self.state = State::Ended(why);
        self.link.close(false);
    }

    fn sign_in(&mut self) {
        (self.turn, self.waiting) = (None, None);
        self.conversation.settle();
        self.state = State::SignIn;
        self.link.close(false);
    }

    /// Take in what the agent has sent. True when anything changed.
    pub fn poll(&mut self) -> bool {
        let mut any = false;
        while let Some(m) = self.link.next() {
            any = true;
            match m {
                FromAgent::Line(line) => {
                    if let Some(m) = wire::parse(&line) {
                        self.take(m);
                    }
                }
                FromAgent::Ended(said) => {
                    let last = said.lines().rfind(|l| !l.trim().is_empty()).map(|l| format!(": {}", l.trim())).unwrap_or_default();
                    self.end(format!("{} stopped{last}", crate::find::NAME));
                }
            }
        }
        match self.state {
            State::Stopping if self.since.elapsed() > STOP_LIMIT => self.end(format!("{} did not stop when asked, so it was closed", crate::find::NAME)),
            State::Starting if self.since.elapsed() > START_LIMIT => self.end(format!("{} did not answer within {} seconds", crate::find::NAME, START_LIMIT.as_secs())),
            _ => return any,
        }
        true
    }

    fn take(&mut self, m: Incoming) {
        match m {
            Incoming::Text(t) => self.conversation.text(&t),
            Incoming::Tool(t) => self.conversation.tool(t),
            Incoming::Thinking => {}
            Incoming::Question(q) => {
                // Our own tools are checked in the window, command by command. Of its own tools
                // only reading an attached file is allowed.
                let yes = self.state == State::Working && (q.ours || q.read.as_ref().is_some_and(|p| self.readable.contains(&real(p))));
                self.link.send(&q.answer(yes));
                if !yes && self.state == State::Working {
                    self.conversation.note(format!("Not allowed: {} (attach a file to let the agent read it)", q.title), false);
                }
            }
            Incoming::Unsupported(id) => self.link.send(&wire::unsupported(&id)),
            Incoming::Reply { result: Err((code, _)), .. } if code == wire::SIGN_IN_FIRST => self.sign_in(),
            Incoming::Reply { id: INIT, result: Ok(init) } => {
                let s = &self.setup;
                self.link.send(&wire::request(SESSION, "session/new", &wire::session_new(&s.cwd, &s.note, &s.bridge, &init)));
                self.init = init;
            }
            Incoming::Reply { id: SESSION, result: Ok(r) } => match r["sessionId"].as_str() {
                Some(id) => {
                    (self.session, self.state) = (Some(id.to_string()), State::Ready);
                    if let Some(prompt) = self.waiting.take() {
                        self.ask(prompt);
                    }
                }
                None => self.end(format!("{} opened no session", crate::find::NAME)),
            },
            Incoming::Reply { id: INIT | SESSION, result: Err((_, e)) } => self.end(format!("{} could not start: {e}", crate::find::NAME)),
            Incoming::Reply { id, result } if self.turn == Some(id) => {
                self.turn = None;
                self.conversation.settle();
                match result {
                    _ if self.state == State::Stopping => self.conversation.note("Stopped", false),
                    Err((_, e)) => self.conversation.note(e, true),
                    Ok(r) => match r["stopReason"].as_str() {
                        Some("max_tokens" | "max_turn_requests") => self.conversation.note("The agent reached its limit for one reply. Ask it to go on.", false),
                        Some("refusal") => self.conversation.note("The agent declined to answer this.", false),
                        _ => {}
                    },
                }
                self.state = State::Ready;
            }
            Incoming::Reply { .. } => {}
        }
    }

    /// End the agent now (`wait`: until it is gone).
    pub fn close(&mut self, wait: bool) {
        self.link.close(wait);
    }
}
