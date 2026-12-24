//! Harlo's agent engine: the loop that sends a session's history to a
//! model, runs the tools it calls, and goes on until it answers.
//!
//! The engine is a library, so the daemon (`harlo-server`) and tests run
//! the same code. It owns no storage and no wire format: a turn reads the
//! history it is given, reports what happens through a [`Sink`], asks a
//! [`Gate`] before any tool that needs permission, and stops when its
//! [`CancellationToken`](tokio_util::sync::CancellationToken) is cancelled.
//!
//! Messages have one assistant message per model step, with tool results
//! inside their tool part, so a server can store them as they are.

// Rust guideline compliant 2026-10-09

pub mod agents;
pub mod attachment;
pub mod catalog;
mod chat;
pub mod claude;
pub mod codemode;
mod command;
pub mod commands;
pub mod compaction;
mod config;
pub mod efforts;
mod error;
pub mod generate;
pub mod hidden_desktop;
mod id;
pub mod instructions;
pub mod jobs;
pub mod memory;
mod message;
mod messages;
pub mod question;
mod responses;
mod rules;
pub mod sandbox;
mod script_tools;
pub mod secrets;
pub mod skills;
pub mod snapshot;
pub mod stale;
pub mod subagent;
pub mod todo;
pub mod tools;
mod turn;
mod updates;
pub mod web;

pub use config::{
    CONFIG_FILES, Config, ModelRef, ModelSpec, PROJECT_FOLDER, Price, ProviderSpec, Prune,
    SandboxConfig, VariantSpec, config_folder, copy_from_opencode, merge_config,
    project_config_files, read_config_document,
};
pub use error::Error;
pub use id::{ascending_after, ascending_id, descending_id, from_now, just_before};
pub use message::{
    Assistant, Cache, Created, ErrorInfo, Message, Part, ShellOutput, ShellRun, ShellTime,
    Snapshot, StepTime, Tokens, ToolState, ToolTime,
};
pub use rules::{
    AGENT, CONFIG, Decision, Effect, OUTSIDE, OUTSIDE_SANDBOX, PROJECT, PROJECT_AGENT,
    REMEMBER_USER, Rule, SEARCH_EVERYWHERE, agent_rules, decide, outside_rules, rules_in,
    unattended,
};
pub use turn::{
    Access, Answer, Ask, Event, Gate, Outcome, Sink, Spending, Steering, Turn, now, run,
};
