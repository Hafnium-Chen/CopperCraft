//! Whole conversations with the scripted agent, run as a real child process.

use coppercraft_agent::client::{Client, Setup, State};
use coppercraft_agent::conversation::{Item, ToolState};
use coppercraft_agent::process::Link;
use coppercraft_agent::wire::Bridge;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn start(args: &[&str]) -> Client {
    let mut argv = vec![env!("CARGO_BIN_EXE_coppercraft-fake-agent").to_string()];
    argv.extend(args.iter().map(|a| a.to_string()));
    let cwd = std::env::temp_dir();
    let link = Link::spawn(&argv, &cwd, || {}).unwrap();
    Client::new(link, Setup { cwd, note: "note".into(), bridge: Bridge { program: "x".into(), args: vec![] }, version: "0".into() })
}

fn until(c: &mut Client, what: &str, done: impl Fn(&Client) -> bool) {
    let start = Instant::now();
    while !done(c) {
        assert!(start.elapsed() < Duration::from_secs(20), "no {what}: {:?} {:?}", c.state(), c.conversation.items);
        c.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_reply_streams_in_and_our_tools_run() {
    let mut c = start(&[]);
    // Asked before it has started: sent once it has.
    c.ask("say Hello there\ntool call_command {\"id\":\"pcb.drc\"}\nsay Done".into());
    until(&mut c, "end of the turn", |c| !c.busy());
    let [Item::Agent(a), Item::Tools(t), Item::Agent(b)] = &c.conversation.items[..] else { panic!("{:?}", c.conversation.items) };
    assert_eq!((&**a, &**b, &*t[0].name, t[0].state), ("Hello there", "Done", "pcb.drc", ToolState::Done));
    assert_eq!(c.state(), &State::Ready);
}

#[test]
fn it_reads_attached_files_only() {
    let dir = std::env::temp_dir();
    let (yes, no) = (dir.join(format!("cc-agent-{}-yes.txt", std::process::id())), dir.join("cc-agent-no.txt"));
    std::fs::write(&yes, "x").unwrap();
    let mut c = start(&[]);
    c.allow_read(&yes);
    c.ask(format!("read {}\nread {}", yes.display(), no.display()));
    until(&mut c, "end of the turn", |c| !c.busy());
    let states: Vec<ToolState> = c.conversation.items.iter().filter_map(|i| if let Item::Tools(t) = i { Some(t) } else { None }).flatten().map(|t| t.state).collect();
    assert_eq!(states, [ToolState::Done, ToolState::Failed]);
    std::fs::remove_file(yes).unwrap();
}

#[test]
fn stop_ends_the_turn_and_the_next_request_works() {
    let mut c = start(&[]);
    c.ask("wait".into());
    until(&mut c, "work", |c| c.state() == &State::Working);
    c.stop();
    until(&mut c, "stop", |c| !c.busy());
    assert_eq!(c.conversation.items.last(), Some(&Item::Note { text: "Stopped".into(), bad: false }));
    c.ask("say Again".into());
    until(&mut c, "end of the turn", |c| !c.busy());
    assert_eq!(c.conversation.items.last(), Some(&Item::Agent("Again".into())));
}

#[test]
fn an_agent_that_ignores_stop_is_closed() {
    let mut c = start(&[]);
    c.ask("hang".into());
    until(&mut c, "work", |c| c.state() == &State::Working);
    c.stop();
    until(&mut c, "end", |c| matches!(c.state(), State::Ended(_)));
    assert!(!c.busy());
}

#[test]
fn not_signed_in_and_a_crash_are_told_apart() {
    let mut c = start(&["signed-out"]);
    c.ask("say x".into());
    until(&mut c, "sign in", |c| c.state() == &State::SignIn);
    assert!(!c.busy());
    let mut c = start(&["crash"]);
    until(&mut c, "end", |c| matches!(c.state(), State::Ended(_)));
    assert!(matches!(c.state(), State::Ended(why) if why.contains("Cannot find module")), "{:?}", c.state());
    let mut c = start(&[]);
    c.ask("die".into());
    until(&mut c, "end", |c| matches!(c.state(), State::Ended(_)));
    assert!(Link::spawn(&["/no/such/agent".into()], &PathBuf::from("/"), || {}).is_err());
}

#[test]
#[cfg(unix)]
fn closing_ends_what_the_agent_started() {
    let file = std::env::temp_dir().join(format!("cc-agent-helper-{}", std::process::id()));
    let mut c = start(&["helper", &file.to_string_lossy()]);
    until(&mut c, "ready", |c| c.state() == &State::Ready);
    let helper = std::fs::read_to_string(&file).unwrap();
    let alive = || std::process::Command::new("ps").args(["-o", "stat=", "-p", &helper]).output().is_ok_and(|o| {
        let stat = String::from_utf8_lossy(&o.stdout).trim().to_string();
        !stat.is_empty() && !stat.starts_with('Z')
    });
    assert!(alive());
    c.close(true);
    let start = Instant::now();
    while alive() {
        assert!(start.elapsed() < Duration::from_secs(5), "the helper is still running");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::fs::remove_file(file).unwrap();
}
