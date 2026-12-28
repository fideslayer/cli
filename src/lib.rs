//! The FidesLayer command line. Hand-written commands live in `commands`.
//! `api` builds the other commands from the registry `openapi.json`.

pub mod account;
pub mod api;
pub mod commands;
pub mod config;
pub mod error;
pub mod http;
pub mod install;
pub mod store;
