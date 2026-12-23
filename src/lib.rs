//! The FidesLayer command line. Hand-written commands live in `commands`.
//! Generated command modules (from the registry openapi.json) go beside
//! `commands`, one module per API area, when that generator exists.

pub mod account;
pub mod commands;
pub mod config;
pub mod http;
pub mod install;
pub mod store;
