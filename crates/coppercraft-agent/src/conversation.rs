//! The conversation as the panel shows it.

use crate::wire::{ToolNews, our_tool};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolState {
    Running,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    id: String,
    /// The tool's name, or the command it runs: `pcb.route`.
    pub name: String,
    ours: bool,
    pub state: ToolState,
    pub input: Value,
    pub output: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    You { text: String, files: Vec<String> },
    Agent(String),
    /// Tools used one after another, shown as one collapsed row.
    Tools(Vec<Tool>),
    /// Something the panel says: stopped, an error.
    Note { text: String, bad: bool },
}

#[derive(Default)]
pub struct Conversation {
    pub items: Vec<Item>,
}

/// Longest tool result kept to show.
const OUTPUT: usize = 4000;

impl Conversation {
    pub fn text(&mut self, text: &str) {
        match self.items.last_mut() {
            Some(Item::Agent(t)) => t.push_str(text),
            _ if text.trim().is_empty() => {}
            _ => self.items.push(Item::Agent(text.trim_start().to_string())),
        }
    }

    pub fn note(&mut self, text: impl Into<String>, bad: bool) {
        self.items.push(Item::Note { text: text.into(), bad });
    }

    pub fn tool(&mut self, news: ToolNews) {
        let known = self.items.iter_mut().rev().filter_map(|i| if let Item::Tools(t) = i { Some(t) } else { None }).flatten().find(|t| t.id == news.id);
        if let Some(t) = known {
            t.update(news);
            return;
        }
        let mut tool = Tool { id: news.id.clone(), name: "tool".into(), ours: false, state: ToolState::Running, input: Value::Null, output: String::new() };
        tool.update(news);
        match self.items.last_mut() {
            Some(Item::Tools(t)) => t.push(tool),
            _ => self.items.push(Item::Tools(vec![tool])),
        }
    }

    /// The turn is over: nothing is still running.
    pub fn settle(&mut self) {
        for t in self.items.iter_mut().filter_map(|i| if let Item::Tools(t) = i { Some(t) } else { None }).flatten() {
            if t.state == ToolState::Running {
                t.state = ToolState::Failed;
            }
        }
    }
}

impl Tool {
    fn update(&mut self, news: ToolNews) {
        if let Some(input) = news.input {
            self.input = input;
        }
        if let Some(title) = news.title {
            self.ours = our_tool(&title).is_some();
            self.name = our_tool(&title).map_or(title.clone(), String::from);
        }
        if self.ours && let Some(id) = self.input["id"].as_str() {
            self.name = id.to_string();
        }
        if let Some(o) = news.output {
            self.output = o.chars().take(OUTPUT).collect();
        }
        match news.status.as_deref() {
            Some("completed") => self.state = ToolState::Done,
            Some("failed") => self.state = ToolState::Failed,
            _ => {}
        }
    }
}

/// `3 tools used, 1 failed`: the collapsed row.
pub fn summary(tools: &[Tool]) -> String {
    let failed = tools.iter().filter(|t| t.state == ToolState::Failed).count();
    match (tools.iter().rfind(|t| t.state == ToolState::Running), tools.len()) {
        (Some(t), _) => format!("Using {}", t.name),
        (None, 1) => format!("Used {}{}", tools[0].name, if failed > 0 { ", which failed" } else { "" }),
        (None, n) => format!("Used {n} tools{}", if failed > 0 { format!(", {failed} failed") } else { String::new() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn news(id: &str, title: Option<&str>, status: &str, input: Value) -> ToolNews {
        ToolNews { id: id.into(), title: title.map(String::from), status: Some(status.into()), input: (!input.is_null()).then_some(input), output: None }
    }

    #[test]
    fn chunks_join_and_tools_in_a_row_share_one_line() {
        let mut c = Conversation::default();
        c.text("\n");
        c.text("Look");
        c.text("ing.");
        c.tool(news("1", Some("mcp__coppercraft-app__call_command"), "pending", Value::Null));
        c.tool(news("1", None, "in_progress", json!({"id": "pcb.drc"})));
        c.tool(news("2", Some("Read /d/a.pdf"), "pending", Value::Null));
        c.tool(news("1", None, "completed", Value::Null));
        c.text("Two.");
        assert_eq!(c.items.len(), 3);
        assert_eq!(c.items[0], Item::Agent("Looking.".into()));
        let Item::Tools(t) = &c.items[1] else { panic!() };
        assert_eq!((&*t[0].name, t[0].state, &*t[1].name), ("pcb.drc", ToolState::Done, "Read /d/a.pdf"));
        assert_eq!(summary(t), "Using Read /d/a.pdf");
        c.settle();
        let Item::Tools(t) = &c.items[1] else { panic!() };
        assert_eq!(summary(t), "Used 2 tools, 1 failed");
    }
}
