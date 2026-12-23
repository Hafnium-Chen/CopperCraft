//! The connection behind the Agents panel. The person's own agent program (Claude Code through its
//! `claude-agent-acp` adapter) runs as a child process and is spoken to over the Agent Client
//! Protocol: JSON-RPC 2.0, one message a line, on its stdin and stdout. It works on the design
//! through CopperCraft's own MCP tools, and [`gate`] decides which of those run, ask or are refused.
//!
//! No key or token passes through here: the program signs in by itself, with the login it has.

pub mod client;
pub mod conversation;
#[doc(hidden)]
pub mod fake;
pub mod find;
pub mod gate;
pub mod process;
pub mod wire;
