//! `flyff-editor`: the editor tools (`Documents/Flyff/notes/editor-tools.md`), one local program with three faces on
//! one core.
//!
//! - **The core** (everything but `mcp` and `http`): readers, writers and edit operations per domain. Today the
//!   world's read side ([`world`]) and the editor layer ([`layer`]: where every edit goes); the line patchers and
//!   the other editors (props, GUI, models, sfx, `.res`) join it as modules of their own.
//! - **[`mcp`]**: the MCP server on stdio, for Claude. It only calls the core.
//! - **[`http`]**: the page and its API on 127.0.0.1, for the user. It runs the same tools as the MCP.
//!
//! The front ends never hold rules of their own, so validation, undo and the snapshots cover both.
#![recursion_limit = "256"]
#![allow(clippy::print_stdout, clippy::print_stderr)]

pub mod data;
pub mod http;
pub mod layer;
pub mod mcp;
pub mod world;

pub use world::{
    FolderView, LandObject, ProfileData, ProfilePaths, WorldTools, default_profiles, repo_root,
};
